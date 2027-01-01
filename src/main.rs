use std::process::ExitCode;
use std::sync::Arc;

use kve::ai_settings::AiSettings;
use kve::api::{self, AppState, Options};
use kve::config::{AiProvider, Config};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().with_target(false).init();
    let result = match std::env::args().nth(1).as_deref() {
        // Docker healthcheck: the image has neither a shell nor curl.
        Some("healthcheck") => healthcheck(),
        Some(other) => Err(format!("commande inconnue : {other} (seule « healthcheck » existe)").into()),
        None => run().await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = Config::from_env()?;
    // The variables win; without them, what was chosen in the settings (`ai.json`).
    let settings = if cfg.ai_from_env {
        cfg.ai_error.clone().map_or_else(|| Ok(cfg.ai_settings()), Err)
    } else {
        AiSettings::load(&cfg.data_dir).map(|s| {
            s.unwrap_or(AiSettings {
                // An image that ships Claude Code (kve-claude) says where it is: it is the default there.
                provider: if cfg.claude_bin_set {
                    AiProvider::ClaudeCli
                } else {
                    AiProvider::None
                },
                ..AiSettings::NONE
            })
        })
    };
    // A misconfigured AI does not block the app: it starts without AI and explains why in the settings.
    let (ai_settings, ai_error) = match settings {
        Ok(s) => (s, None),
        Err(e) => (AiSettings::NONE, Some(e)),
    };
    let (ai, ai_error) = match ai_settings.build(&cfg.claude_bin, &cfg.data_dir) {
        Ok(ai) => (ai, ai_error),
        Err(e) => (None, Some(e)),
    };
    if let Some(e) = &ai_error {
        tracing::error!("IA désactivée : {e}");
    }
    let secure_cookie = cfg.base_url.as_deref().is_some_and(|u| u.starts_with("https://"));
    let state = Arc::new(AppState::open(
        cfg.data_dir.clone(),
        Options {
            ai,
            ai_error,
            ai_from_env: cfg.ai_from_env,
            ai_settings: ai_settings.clone(),
            claude_bin: cfg.claude_bin.clone(),
            auth: cfg.auth.clone(),
            secure_cookie,
            base_url: cfg.base_url.clone(),
            stats_token: cfg.stats_token.clone(),
            lang: cfg.lang.clone(),
            ..Options::default()
        },
    )?);
    tokio::spawn(daily_backups(Arc::clone(&state)));
    tokio::spawn(api::watch_prices(Arc::clone(&state)));
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", cfg.port)).await?;
    tracing::info!(
        "Kve sur :{} (données : {}, IA : {:?}, auth : {:?})",
        cfg.port,
        cfg.data_dir.display(),
        ai_settings.provider,
        cfg.auth
    );
    axum::serve(listener, api::router_shared(state))
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

/// Waits for Ctrl+C or SIGTERM (`docker stop`): in a container Kve is process 1,
/// and the kernel ignores SIGTERM unless it is handled.
async fn shutdown() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = ctrl_c => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = ctrl_c.await;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = ctrl_c.await;
    tracing::info!("arrêt");
}

/// `GET /healthz` on the local port: succeeds if the server answers 200.
fn healthcheck() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{Read, Write};
    let cfg = Config::from_env()?;
    let timeout = Some(std::time::Duration::from_secs(3));
    let mut conn = std::net::TcpStream::connect(("127.0.0.1", cfg.port))?;
    conn.set_read_timeout(timeout)?;
    conn.set_write_timeout(timeout)?;
    conn.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
    let mut head = [0u8; 16];
    let n = conn.read(&mut head)?;
    let status = String::from_utf8_lossy(&head[..n]);
    match status.split_whitespace().nth(1) {
        Some("200") => Ok(()),
        other => Err(format!("/healthz a répondu {}", other.unwrap_or("rien")).into()),
    }
}

/// Checks every hour that today's backup exists (and makes it otherwise).
async fn daily_backups(state: Arc<AppState>) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
    loop {
        tick.tick().await;
        let st = Arc::clone(&state);
        match tokio::task::spawn_blocking(move || st.backup()).await {
            Ok(Ok(Some(path))) => tracing::info!("sauvegarde créée : {}", path.display()),
            Ok(Ok(None)) => {}
            Ok(Err(e)) => tracing::error!("sauvegarde impossible : {e}"),
            Err(e) => tracing::error!("sauvegarde interrompue : {e}"),
        }
    }
}
