//! Configuration par variables d'environnement (`APOGEE_*`).

use std::path::PathBuf;

use crate::auth::AuthMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProvider {
    None,
    Anthropic,
    OpenAiCompat,
    ClaudeCli,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    /// Contient `cave.db` et `photos/`.
    pub data_dir: PathBuf,
    /// URL publique (liens absolus), si l'appli est derrière un proxy.
    pub base_url: Option<String>,
    pub ai_provider: AiProvider,
    pub ai_api_key: Option<String>,
    pub ai_base_url: Option<String>,
    pub ai_model: Option<String>,
    /// Configuration de l'IA invalide : Apogee démarre sans IA et affiche ce message.
    pub ai_error: Option<String>,
    pub lang: String,
    pub auth: AuthMode,
    /// Jeton d'accès à `/api/stats` (widget homepage).
    pub stats_token: Option<String>,
    /// CLI Claude Code pour `claude_cli` (`APOGEE_CLAUDE_BIN`, sinon `~/.local/bin/claude` ou le PATH).
    pub claude_bin: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("APOGEE_PORT invalide : {0}")]
    Port(String),
    #[error("APOGEE_AUTH invalide : {0} (local, none, proxy)")]
    Auth(String),
    #[error("APOGEE_LANG invalide : {0} (fr, en)")]
    Lang(String),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_vars(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
    }

    /// `var` renvoie la valeur d'une variable, `None` si absente ou vide.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        // `PORT` reste accepté pour les installations de la phase 1.
        let port = match var("APOGEE_PORT").or_else(|| var("PORT")) {
            Some(p) => p.trim().parse().map_err(|_| ConfigError::Port(p))?,
            None => 8096,
        };
        let (ai_provider, ai_error) = match var("APOGEE_AI_PROVIDER").as_deref().map(str::trim) {
            None | Some("none") => (AiProvider::None, None),
            Some("anthropic") => (AiProvider::Anthropic, None),
            Some("openai_compat") => (AiProvider::OpenAiCompat, None),
            Some("claude_cli") => (AiProvider::ClaudeCli, None),
            Some(other) => (AiProvider::None, Some(provider_hint(other))),
        };
        let lang = var("APOGEE_LANG").map_or_else(|| "fr".into(), |l| l.trim().to_lowercase());
        if !matches!(lang.as_str(), "fr" | "en") {
            return Err(ConfigError::Lang(lang));
        }
        let auth = match var("APOGEE_AUTH").as_deref().map(str::trim) {
            None | Some("local") => AuthMode::Local,
            Some("none") => AuthMode::None,
            Some("proxy") => AuthMode::Proxy {
                header: var("APOGEE_AUTH_HEADER").map_or_else(|| "Remote-User".into(), |h| h.trim().to_owned()),
            },
            Some(other) => return Err(ConfigError::Auth(other.into())),
        };
        // `claude` du PATH, sauf s'il est installé à l'endroit par défaut de Claude Code (~/.local/bin).
        let claude_bin = var("APOGEE_CLAUDE_BIN").map(PathBuf::from).unwrap_or_else(|| {
            var("HOME")
                .map(|h| PathBuf::from(h).join(".local/bin/claude"))
                .filter(|p| p.is_file())
                .unwrap_or_else(|| PathBuf::from("claude"))
        });
        Ok(Self {
            port,
            data_dir: PathBuf::from(var("APOGEE_DATA_DIR").unwrap_or_else(|| "/data".into())),
            base_url: var("APOGEE_BASE_URL").map(|u| u.trim_end_matches('/').to_string()),
            ai_provider,
            ai_api_key: var("APOGEE_AI_API_KEY"),
            ai_base_url: var("APOGEE_AI_BASE_URL"),
            ai_model: var("APOGEE_AI_MODEL"),
            ai_error,
            lang,
            auth,
            stats_token: var("APOGEE_STATS_TOKEN"),
            claude_bin,
        })
    }
}

/// Message pour une valeur inconnue de `APOGEE_AI_PROVIDER`, souvent un nom de modèle ou de service.
fn provider_hint(value: &str) -> String {
    let lower = value.to_lowercase();
    let fix = if lower.starts_with("claude") {
        format!(
            "pour l'API Anthropic, mets APOGEE_AI_PROVIDER=anthropic (et APOGEE_AI_MODEL={value} si c'est un modèle)"
        )
    } else {
        format!(
            "pour DeepSeek, Ollama, OpenRouter ou toute API compatible OpenAI, mets APOGEE_AI_PROVIDER=openai_compat \
             avec APOGEE_AI_BASE_URL et APOGEE_AI_MODEL (« {value} » va peut-être dans APOGEE_AI_MODEL)"
        )
    };
    format!(
        "APOGEE_AI_PROVIDER=« {value} » n'est pas un fournisseur connu (none, anthropic, openai_compat, claude_cli) : {fix}."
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
        assert_eq!(cfg(&[("PORT", "9000"), ("APOGEE_PORT", "9001")]).unwrap().port, 9001);
        assert!(matches!(cfg(&[("APOGEE_PORT", "abc")]), Err(ConfigError::Port(_))));
    }

    #[test]
    fn provider_and_lang() {
        assert_eq!(
            cfg(&[("APOGEE_AI_PROVIDER", "claude_cli")]).unwrap().ai_provider,
            AiProvider::ClaudeCli
        );
        // Valeur inconnue : pas d'erreur fatale, l'IA est désactivée avec une explication.
        let c = cfg(&[("APOGEE_AI_PROVIDER", "deepseek-flash")]).unwrap();
        assert_eq!(c.ai_provider, AiProvider::None);
        let e = c.ai_error.unwrap();
        assert!(e.contains("openai_compat") && e.contains("deepseek-flash"), "{e}");
        let e = cfg(&[("APOGEE_AI_PROVIDER", "claude-opus-5-5")])
            .unwrap()
            .ai_error
            .unwrap();
        assert!(e.contains("APOGEE_AI_PROVIDER=anthropic"), "{e}");
        assert!(cfg(&[("APOGEE_AI_PROVIDER", "anthropic")]).unwrap().ai_error.is_none());
        assert_eq!(cfg(&[("APOGEE_LANG", "EN")]).unwrap().lang, "en");
        assert!(matches!(cfg(&[("APOGEE_LANG", "de")]), Err(ConfigError::Lang(_))));
        assert_eq!(
            cfg(&[("APOGEE_AUTH", "proxy")]).unwrap().auth,
            AuthMode::Proxy {
                header: "Remote-User".into()
            }
        );
        assert_eq!(cfg(&[("APOGEE_AUTH", "none")]).unwrap().auth, AuthMode::None);
        assert!(matches!(cfg(&[("APOGEE_AUTH", "ldap")]), Err(ConfigError::Auth(_))));
        assert_eq!(
            cfg(&[("APOGEE_BASE_URL", "https://cave.example/")])
                .unwrap()
                .base_url
                .as_deref(),
            Some("https://cave.example")
        );
    }
}
