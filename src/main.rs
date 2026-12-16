use std::process::ExitCode;
use std::sync::Arc;

use apogee::ai::ClaudeCli;
use apogee::api::{self, AppState};
use apogee::config::Config;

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
    let state = AppState::open(cfg.data_dir.clone(), Arc::new(ClaudeCli::new(cfg.claude_bin.clone())))?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", cfg.port)).await?;
    tracing::info!("Apogee sur :{} (données : {})", cfg.port, cfg.data_dir.display());
    axum::serve(listener, api::router(state)).await?;
    Ok(())
}
