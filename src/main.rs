use std::process::ExitCode;
use std::sync::Arc;

use apogee::ai::{self, AiProvider as Ai, ClaudeCli, HttpFlavor, HttpProvider};
use apogee::api::{self, AppState, Options};
use apogee::config::{AiProvider, Config};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().with_target(false).init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = Config::from_env()?;
    let ai = provider(&cfg)?;
    let secure_cookie = cfg.base_url.as_deref().is_some_and(|u| u.starts_with("https://"));
    let state = AppState::open(
        cfg.data_dir.clone(),
        Options {
            ai,
            auth: cfg.auth.clone(),
            secure_cookie,
            stats_token: cfg.stats_token.clone(),
        },
    )?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", cfg.port)).await?;
    tracing::info!(
        "Apogee sur :{} (données : {}, IA : {:?}, auth : {:?})",
        cfg.port,
        cfg.data_dir.display(),
        cfg.ai_provider,
        cfg.auth
    );
    axum::serve(listener, api::router(state)).await?;
    Ok(())
}

fn provider(cfg: &Config) -> Result<Option<Arc<dyn Ai>>, Box<dyn std::error::Error>> {
    let p: Arc<dyn Ai> = match cfg.ai_provider {
        AiProvider::None => return Ok(None),
        AiProvider::ClaudeCli => Arc::new(ClaudeCli::new(cfg.claude_bin.clone(), cfg.data_dir.clone())),
        AiProvider::Anthropic => {
            let key = cfg
                .ai_api_key
                .clone()
                .ok_or("APOGEE_AI_API_KEY est requis pour anthropic")?;
            Arc::new(HttpProvider::new(
                HttpFlavor::Anthropic,
                cfg.ai_base_url.clone().unwrap_or_else(|| ai::ANTHROPIC_BASE_URL.into()),
                Some(key),
                cfg.ai_model.clone().unwrap_or_else(|| ai::ANTHROPIC_MODEL.into()),
            )?)
        }
        AiProvider::OpenAiCompat => Arc::new(HttpProvider::new(
            HttpFlavor::OpenAiCompat,
            cfg.ai_base_url
                .clone()
                .ok_or("APOGEE_AI_BASE_URL est requis pour openai_compat (ex. http://localhost:11434/v1)")?,
            cfg.ai_api_key.clone(),
            cfg.ai_model
                .clone()
                .ok_or("APOGEE_AI_MODEL est requis pour openai_compat")?,
        )?),
    };
    Ok(Some(p))
}
