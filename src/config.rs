//! Configuration de la phase 1 : la même que le Python (port via `PORT`, données dans `./data`).

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    /// Contient `cave.db` et `photos/`.
    pub data_dir: PathBuf,
    /// CLI Claude Code (`~/.local/bin/claude`).
    pub claude_bin: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("PORT invalide : {0}")]
    Port(String),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let port = match std::env::var("PORT") {
            Ok(p) => p.trim().parse().map_err(|_| ConfigError::Port(p))?,
            Err(_) => 8096,
        };
        let data_dir = std::env::var_os("APOGEE_DATA_DIR").map_or_else(|| PathBuf::from("data"), PathBuf::from);
        let claude_bin = std::env::var_os("HOME").map_or_else(
            || PathBuf::from("claude"),
            |h| PathBuf::from(h).join(".local/bin/claude"),
        );
        Ok(Self {
            port,
            data_dir,
            claude_bin,
        })
    }
}
