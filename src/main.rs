use std::process::ExitCode;
use std::sync::Arc;

use kve::ai::{self, AiProvider as Ai, ClaudeCli, HttpFlavor, HttpProvider};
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
    // A misconfigured AI does not block the app: it starts without AI and explains why in the settings.
    let (ai, ai_error) = match cfg.ai_error.clone().map_or_else(|| provider(&cfg), Err) {
        Ok(ai) => (ai, None),
        Err(e) => {
            tracing::error!("IA désactivée : {e}");
            (None, Some(e))
        }
    };
    let secure_cookie = cfg.base_url.as_deref().is_some_and(|u| u.starts_with("https://"));
    let state = Arc::new(AppState::open(
        cfg.data_dir.clone(),
        Options {
            ai,
            ai_error,
            auth: cfg.auth.clone(),
            secure_cookie,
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
        cfg.ai_provider,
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

fn provider(cfg: &Config) -> Result<Option<Arc<dyn Ai>>, String> {
    let p: Arc<dyn Ai> = match cfg.ai_provider {
        AiProvider::None => return Ok(None),
        AiProvider::ClaudeCli => Arc::new(ClaudeCli::new(cfg.claude_bin.clone(), cfg.data_dir.clone())),
        AiProvider::Anthropic => {
            let key = cfg
                .ai_api_key
                .clone()
                .ok_or("KVE_AI_API_KEY manque : l'API Anthropic demande une clé (console.anthropic.com).")?;
            Arc::new(
                HttpProvider::new(
                    HttpFlavor::Anthropic,
                    cfg.ai_base_url.clone().unwrap_or_else(|| ai::ANTHROPIC_BASE_URL.into()),
                    Some(key),
                    cfg.ai_model.clone().unwrap_or_else(|| ai::ANTHROPIC_MODEL.into()),
                )
                .map_err(|e| e.to_string())?,
            )
        }
        AiProvider::OpenAiCompat => Arc::new(
            HttpProvider::new(
                HttpFlavor::OpenAiCompat,
                cfg.ai_base_url.clone().ok_or(
                    "KVE_AI_BASE_URL manque pour openai_compat. Exemples : https://api.deepseek.com (DeepSeek), \
                     http://host.docker.internal:11434/v1 (Ollama sur la même machine).",
                )?,
                cfg.ai_api_key.clone(),
                cfg.ai_model
                    .clone()
                    .ok_or("KVE_AI_MODEL manque pour openai_compat (par ex. deepseek-flash, qwen2.5vl).")?,
            )
            .map_err(|e| e.to_string())?,
        ),
    };
    Ok(Some(p))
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
