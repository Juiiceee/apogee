use std::process::ExitCode;
use std::sync::Arc;

use apogee::ai::{ClaudeCli, ClaudeRunner};
use apogee::api::{self, AppState};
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
    let ai: Option<Arc<dyn ClaudeRunner>> = match cfg.ai_provider {
        AiProvider::None => None,
        AiProvider::ClaudeCli => Some(Arc::new(ClaudeCli::new(cfg.claude_bin.clone()))),
        AiProvider::Anthropic | AiProvider::OpenAiCompat => {
            return Err("ce fournisseur d'IA n'est pas encore disponible".into());
        }
    };
    let state = AppState::open(cfg.data_dir.clone(), ai)?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", cfg.port)).await?;
    tracing::info!(
        "Apogee sur :{} (données : {}, IA : {:?})",
        cfg.port,
        cfg.data_dir.display(),
        cfg.ai_provider
    );
    axum::serve(listener, api::router(state)).await?;
    Ok(())
}
