//! AI settings chosen in the app, kept in `ai.json` in the data folder.
//!
//! A file of its own rather than the database: the backups and the JSON export never hold the key.
//! `KVE_AI_PROVIDER` wins over this file (see `main.rs`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::ai::{self, AiProvider as Ai, ClaudeCli, HttpFlavor, HttpProvider};
use crate::compat::get;
use crate::config::AiProvider;
use crate::error::ApiError;

const FILE: &str = "ai.json";

#[derive(Debug, Clone, PartialEq)]
pub struct AiSettings {
    pub provider: AiProvider,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
}

impl AiSettings {
    pub const NONE: Self = Self {
        provider: AiProvider::None,
        api_key: None,
        base_url: None,
        model: None,
    };

    /// `None` when nothing was ever chosen in the app.
    pub fn load(data_dir: &Path) -> Result<Option<Self>, String> {
        let text = match std::fs::read_to_string(data_dir.join(FILE)) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{FILE} illisible : {e}")),
        };
        let v: Map<String, Value> = serde_json::from_str(&text).map_err(|e| format!("{FILE} illisible : {e}"))?;
        let s = Self::from_body(&v, None).map_err(|e| format!("{FILE} : {e}"))?;
        Ok(Some(s))
    }

    /// Settings sent by the form. An empty key keeps the one of `saved`, but only for the same service: a key must
    /// never follow a changed address.
    pub fn from_body(body: &Map<String, Value>, saved: Option<&Self>) -> Result<Self, ApiError> {
        let text = |k: &str| {
            let v = get(body, k).as_str().map(str::trim).filter(|s| !s.is_empty());
            match v {
                Some(s) if s.len() > 500 => Err(ApiError::bad(format!("« {k} » trop long"))),
                v => Ok(v.map(str::to_owned)),
            }
        };
        let provider = get(body, "provider")
            .as_str()
            .and_then(AiProvider::parse)
            .ok_or_else(|| ApiError::bad("fournisseur d'IA inconnu"))?;
        if matches!(provider, AiProvider::None | AiProvider::ClaudeCli) {
            return Ok(Self { provider, ..Self::NONE });
        }
        let mut s = Self {
            provider,
            api_key: text("api_key")?,
            base_url: text("base_url")?.map(|u| u.trim_end_matches('/').to_owned()),
            model: text("model")?,
        };
        if s.base_url
            .as_ref()
            .is_some_and(|u| !u.starts_with("http://") && !u.starts_with("https://"))
        {
            return Err(ApiError::bad("l'adresse doit commencer par http:// ou https://"));
        }
        if s.api_key.is_none()
            && let Some(old) = saved.filter(|o| o.provider == s.provider && o.base_url == s.base_url)
        {
            s.api_key.clone_from(&old.api_key);
        }
        match provider {
            AiProvider::Anthropic if s.api_key.is_none() => Err(ApiError::bad("il manque la clé de l'API")),
            AiProvider::OpenAiCompat if s.base_url.is_none() => Err(ApiError::bad("il manque l'adresse de l'API")),
            AiProvider::OpenAiCompat if s.model.is_none() => Err(ApiError::bad("il manque le nom du modèle")),
            _ => Ok(s),
        }
    }

    /// Written whole then renamed, readable by Kve's user only.
    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        let tmp = data_dir.join(".ai.json.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let v = json!({"provider": self.provider.name(), "api_key": self.api_key,
                       "base_url": self.base_url, "model": self.model});
        let mut file = options.open(&tmp)?;
        file.write_all(v.to_string().as_bytes())?;
        file.sync_all()?;
        std::fs::rename(tmp, data_dir.join(FILE))
    }

    /// For the settings page. Of the key, only the last characters: enough to tell which one it is.
    pub fn public(&self) -> Value {
        let hint = self.api_key.as_ref().map(|k| {
            let n = k.chars().count();
            // A short key would be given away.
            k.chars().skip(if n >= 12 { n - 4 } else { n }).collect::<String>()
        });
        json!({"provider": self.provider.name(), "base_url": self.base_url, "model": self.model, "key_hint": hint})
    }

    pub fn build(&self, claude_bin: &Path, data_dir: &Path) -> Result<Option<Arc<dyn Ai>>, String> {
        let http = |flavor, base_url, model| {
            HttpProvider::new(flavor, base_url, self.api_key.clone(), model).map_err(|e| e.to_string())
        };
        Ok(Some(match self.provider {
            AiProvider::None => return Ok(None),
            AiProvider::ClaudeCli => Arc::new(ClaudeCli::new(claude_bin.to_owned(), data_dir.to_owned())),
            AiProvider::Anthropic => {
                if self.api_key.is_none() {
                    return Err(
                        "KVE_AI_API_KEY manque : l'API Anthropic demande une clé (console.anthropic.com).".into(),
                    );
                }
                Arc::new(http(
                    HttpFlavor::Anthropic,
                    self.base_url.clone().unwrap_or_else(|| ai::ANTHROPIC_BASE_URL.into()),
                    self.model.clone().unwrap_or_else(|| ai::ANTHROPIC_MODEL.into()),
                )?)
            }
            AiProvider::OpenAiCompat => Arc::new(http(
                HttpFlavor::OpenAiCompat,
                self.base_url.clone().ok_or(
                    "KVE_AI_BASE_URL manque pour openai_compat. Exemples : https://api.deepseek.com (DeepSeek), \
                     http://host.docker.internal:11434/v1 (Ollama sur la même machine).",
                )?,
                self.model
                    .clone()
                    .ok_or("KVE_AI_MODEL manque pour openai_compat (par ex. deepseek-flash, qwen2.5vl).")?,
            )?),
        }))
    }
}

/// Whether the Claude Code program is there: a path, or a name to look for in the PATH.
pub fn claude_installed(bin: &Path) -> bool {
    if bin.components().count() > 1 {
        return bin.is_file();
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d: PathBuf| d.join(bin).is_file()))
}
