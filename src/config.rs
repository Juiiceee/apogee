//! Configuration from environment variables (`KVE_*`).

use std::path::PathBuf;

use crate::ai_settings::AiSettings;
use crate::auth::AuthMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProvider {
    None,
    Anthropic,
    OpenAiCompat,
    ClaudeCli,
}

impl AiProvider {
    pub fn parse(s: &str) -> Option<Self> {
        [Self::None, Self::Anthropic, Self::OpenAiCompat, Self::ClaudeCli]
            .into_iter()
            .find(|p| p.name() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Anthropic => "anthropic",
            Self::OpenAiCompat => "openai_compat",
            Self::ClaudeCli => "claude_cli",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    /// Holds `cave.db` and `photos/`.
    pub data_dir: PathBuf,
    /// Public URL (absolute links), when the app sits behind a proxy.
    pub base_url: Option<String>,
    pub ai_provider: AiProvider,
    /// `KVE_AI_PROVIDER` is set: the AI cannot be changed in the app.
    pub ai_from_env: bool,
    pub ai_api_key: Option<String>,
    pub ai_base_url: Option<String>,
    pub ai_model: Option<String>,
    /// Invalid AI configuration: Kve starts without AI and shows this message.
    pub ai_error: Option<String>,
    pub lang: String,
    pub auth: AuthMode,
    /// Access token for `/api/stats` (homepage widget).
    pub stats_token: Option<String>,
    /// Claude Code CLI for `claude_cli` (`KVE_CLAUDE_BIN`, else `~/.local/bin/claude` or the PATH).
    pub claude_bin: PathBuf,
    /// `KVE_CLAUDE_BIN` is set.
    pub claude_bin_set: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("KVE_PORT invalide : {0}")]
    Port(String),
    #[error("KVE_AUTH invalide : {0} (local, none, proxy)")]
    Auth(String),
    #[error("KVE_LANG invalide : {0} (fr, en)")]
    Lang(String),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_vars(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
    }

    /// `var` returns a variable's value, `None` if unset or empty.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        // Kve was called Apogee until 0.4: the old `APOGEE_*` names still work.
        let var = |k: &str| var(k).or_else(|| var(&k.replacen("KVE_", "APOGEE_", 1)));
        // `PORT` is still accepted for phase 1 installs.
        let port = match var("KVE_PORT").or_else(|| var("PORT")) {
            Some(p) => p.trim().parse().map_err(|_| ConfigError::Port(p))?,
            None => 8096,
        };
        let provider = var("KVE_AI_PROVIDER");
        let (ai_provider, ai_error) = match provider.as_deref().map(str::trim) {
            None => (AiProvider::None, None),
            Some(p) => match AiProvider::parse(p) {
                Some(known) => (known, None),
                None => (AiProvider::None, Some(provider_hint(p))),
            },
        };
        let lang = var("KVE_LANG").map_or_else(|| "fr".into(), |l| l.trim().to_lowercase());
        if !matches!(lang.as_str(), "fr" | "en") {
            return Err(ConfigError::Lang(lang));
        }
        let auth = match var("KVE_AUTH").as_deref().map(str::trim) {
            None | Some("local") => AuthMode::Local,
            Some("none") => AuthMode::None,
            Some("proxy") => AuthMode::Proxy {
                header: var("KVE_AUTH_HEADER").map_or_else(|| "Remote-User".into(), |h| h.trim().to_owned()),
            },
            Some(other) => return Err(ConfigError::Auth(other.into())),
        };
        // `claude` from the PATH, unless it is installed in Claude Code's default location (~/.local/bin).
        let claude_bin = var("KVE_CLAUDE_BIN");
        let claude_bin_set = claude_bin.is_some();
        let claude_bin = claude_bin.map(PathBuf::from).unwrap_or_else(|| {
            var("HOME")
                .map(|h| PathBuf::from(h).join(".local/bin/claude"))
                .filter(|p| p.is_file())
                .unwrap_or_else(|| PathBuf::from("claude"))
        });
        Ok(Self {
            port,
            data_dir: PathBuf::from(var("KVE_DATA_DIR").unwrap_or_else(|| "/data".into())),
            base_url: var("KVE_BASE_URL").map(|u| u.trim_end_matches('/').to_string()),
            ai_provider,
            ai_from_env: provider.is_some(),
            ai_api_key: var("KVE_AI_API_KEY"),
            ai_base_url: var("KVE_AI_BASE_URL"),
            ai_model: var("KVE_AI_MODEL"),
            ai_error,
            lang,
            auth,
            stats_token: var("KVE_STATS_TOKEN"),
            claude_bin,
            claude_bin_set,
        })
    }

    /// The AI described by the variables.
    pub fn ai_settings(&self) -> AiSettings {
        AiSettings {
            provider: self.ai_provider,
            api_key: self.ai_api_key.clone(),
            base_url: self.ai_base_url.clone(),
            model: self.ai_model.clone(),
        }
    }
}

/// Message for an unknown `KVE_AI_PROVIDER` value, often a model or service name.
fn provider_hint(value: &str) -> String {
    let lower = value.to_lowercase();
    let fix = if lower.starts_with("claude") {
        format!("pour l'API Anthropic, mets KVE_AI_PROVIDER=anthropic (et KVE_AI_MODEL={value} si c'est un modèle)")
    } else {
        format!(
            "pour DeepSeek, Ollama, OpenRouter ou toute API compatible OpenAI, mets KVE_AI_PROVIDER=openai_compat \
             avec KVE_AI_BASE_URL et KVE_AI_MODEL (« {value} » va peut-être dans KVE_AI_MODEL)"
        )
    };
    format!(
        "KVE_AI_PROVIDER=« {value} » n'est pas un fournisseur connu (none, anthropic, openai_compat, claude_cli) : {fix}."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
        Config::from_vars(|k| m.get(k).cloned())
    }

    #[test]
    fn old_names_still_work() {
        let c = cfg(&[
            ("APOGEE_PORT", "9001"),
            ("APOGEE_DATA_DIR", "/old"),
            ("KVE_DATA_DIR", "/new"),
        ])
        .unwrap();
        assert_eq!(c.port, 9001);
        assert_eq!(c.data_dir, PathBuf::from("/new"));
    }

    #[test]
    fn defaults() {
        let c = cfg(&[]).unwrap();
        assert_eq!(c.port, 8096);
        assert_eq!(c.data_dir, PathBuf::from("/data"));
        assert_eq!(c.ai_provider, AiProvider::None);
        assert_eq!(c.lang, "fr");
        assert_eq!(c.auth, AuthMode::Local);
        assert!(c.base_url.is_none() && c.ai_api_key.is_none());
    }

    #[test]
    fn port_precedence_and_errors() {
        assert_eq!(cfg(&[("PORT", "9000")]).unwrap().port, 9000);
        assert_eq!(cfg(&[("PORT", "9000"), ("KVE_PORT", "9001")]).unwrap().port, 9001);
        assert!(matches!(cfg(&[("KVE_PORT", "abc")]), Err(ConfigError::Port(_))));
    }

    #[test]
    fn provider_and_lang() {
        assert_eq!(
            cfg(&[("KVE_AI_PROVIDER", "claude_cli")]).unwrap().ai_provider,
            AiProvider::ClaudeCli
        );
        // Unknown value: not fatal, the AI is disabled with an explanation.
        let c = cfg(&[("KVE_AI_PROVIDER", "deepseek-flash")]).unwrap();
        assert_eq!(c.ai_provider, AiProvider::None);
        let e = c.ai_error.unwrap();
        assert!(e.contains("openai_compat") && e.contains("deepseek-flash"), "{e}");
        let e = cfg(&[("KVE_AI_PROVIDER", "claude-opus-5-5")])
            .unwrap()
            .ai_error
            .unwrap();
        assert!(e.contains("KVE_AI_PROVIDER=anthropic"), "{e}");
        assert!(cfg(&[("KVE_AI_PROVIDER", "anthropic")]).unwrap().ai_error.is_none());
        assert_eq!(cfg(&[("KVE_LANG", "EN")]).unwrap().lang, "en");
        assert!(matches!(cfg(&[("KVE_LANG", "de")]), Err(ConfigError::Lang(_))));
        assert_eq!(
            cfg(&[("KVE_AUTH", "proxy")]).unwrap().auth,
            AuthMode::Proxy {
                header: "Remote-User".into()
            }
        );
        assert_eq!(cfg(&[("KVE_AUTH", "none")]).unwrap().auth, AuthMode::None);
        assert!(matches!(cfg(&[("KVE_AUTH", "ldap")]), Err(ConfigError::Auth(_))));
        assert_eq!(
            cfg(&[("KVE_BASE_URL", "https://cave.example/")])
                .unwrap()
                .base_url
                .as_deref(),
            Some("https://cave.example")
        );
    }
}
