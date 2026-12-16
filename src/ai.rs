//! IA sur action uniquement, via le CLI Claude Code (`claude -p`), comme la version Python.
//! L'exécution passe par le trait `ClaudeRunner` pour pouvoir la simuler dans les tests.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Map, Value};

use crate::db::PairingWine;
use crate::domain;
use crate::error::ApiError;

pub struct AiRequest {
    pub prompt: String,
    pub cwd: PathBuf,
    /// `--allowedTools` (ex. `Read` pour lire la photo).
    pub tools: Option<&'static str>,
}

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("{0}")]
    Failed(String),
    #[error("délai dépassé")]
    Timeout,
}

impl From<AiError> for ApiError {
    fn from(e: AiError) -> Self {
        match e {
            AiError::Failed(msg) => Self::Unavailable(msg),
            AiError::Timeout => Self::Timeout,
        }
    }
}

pub type AiFuture = Pin<Box<dyn Future<Output = Result<String, AiError>> + Send>>;

/// Exécute un prompt et renvoie la sortie texte brute.
pub trait ClaudeRunner: Send + Sync {
    fn run(&self, req: AiRequest) -> AiFuture;
}

pub struct ClaudeCli {
    pub bin: PathBuf,
    pub timeout: Duration,
}

impl ClaudeCli {
    pub fn new(bin: PathBuf) -> Self {
        Self {
            bin,
            timeout: Duration::from_secs(150),
        }
    }
}

impl ClaudeRunner for ClaudeCli {
    fn run(&self, req: AiRequest) -> AiFuture {
        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.args(["-p", &req.prompt, "--model", "sonnet", "--output-format", "text"]);
        if let Some(tools) = req.tools {
            cmd.args(["--allowedTools", tools]);
        }
        cmd.current_dir(&req.cwd).stdin(Stdio::null()).kill_on_drop(true);
        let timeout = self.timeout;
        Box::pin(async move {
            let out = tokio::time::timeout(timeout, cmd.output())
                .await
                .map_err(|_| AiError::Timeout)?
                .map_err(|e| AiError::Failed(format!("CLI Claude introuvable ou inutilisable : {e}")))?;
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                // `(r.stderr or r.stdout or "erreur Claude").strip()[:300]`
                let msg = [stderr.as_ref(), stdout.as_str()]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .unwrap_or("erreur Claude");
                return Err(AiError::Failed(msg.trim().chars().take(300).collect()));
            }
            Ok(stdout)
        })
    }
}

/// Extrait l'objet JSON de la réponse : du premier `{` au dernier `}` (regex `\{.*\}` du Python).
pub fn extract_json(text: &str) -> Result<Map<String, Value>, ApiError> {
    let unreadable = || ApiError::Unavailable("Réponse de Claude illisible.".into());
    let start = text.find('{').ok_or_else(unreadable)?;
    let end = text.rfind('}').filter(|&e| e > start).ok_or_else(unreadable)?;
    match serde_json::from_str::<Value>(&text[start..=end]) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(unreadable()),
        // json.loads lève ValueError → 400 côté Python.
        Err(e) => Err(ApiError::bad(e.to_string())),
    }
}

pub fn label_prompt(photo: &str, year: i64) -> String {
    format!(
        "Lis l'image {photo} (étiquette de vin) avec l'outil Read.
Réponds UNIQUEMENT par un objet JSON, sans texte autour, avec ces clés (null si inconnu) :
name (cuvée), producer (domaine/château), appellation, region (ex: Bordeaux, Bourgogne, Vallée du Rhône),
country, color (un parmi red, white, rose, sparkling, sweet, fortified), vintage (entier), grapes (texte court),
size_ml (entier, 750 par défaut), drink_from, drink_peak, drink_until (années entières : fenêtre de garde
réaliste pour CE vin et CE millésime, selon ta connaissance de l'appellation et du producteur ; nous sommes en {year}),
garde_note (1 phrase en français qui justifie la garde)."
    )
}

/// Seule `color` est contrôlée : hors liste, elle devient `null` (la clé est toujours présente).
pub fn finish_label(mut out: Map<String, Value>) -> Map<String, Value> {
    let valid = out.get("color").and_then(Value::as_str).is_some_and(domain::is_color);
    if !valid {
        out.insert("color".into(), Value::Null);
    }
    out
}

pub fn pairing_prompt(dish: &str, year: i64, wines: &[PairingWine]) -> String {
    let cave = wines.iter().map(|w| w.line.as_str()).collect::<Vec<_>>().join("\n");
    format!(
        "Tu es sommelier. Plat de ce soir : « {dish} ». Nous sommes en {year}.
Voici MA cave (id | couleur | vin | appellation | millésime | cépages | fenêtre de garde) :
{cave}
Choisis 1 à 3 vins UNIQUEMENT dans cette liste, en privilégiant ceux qui sont dans leur fenêtre de garde.
Réponds UNIQUEMENT par un JSON : {{\"picks\": [{{\"wine_id\": <id>, \"why\": \"<1 phrase en français>\"}}],
\"tip\": \"<1 phrase : température de service / carafe, ou ce qui manque dans la cave pour ce plat>\"}}"
    )
}

/// Garde au plus 3 picks dont le `wine_id` est dans la cave (égalité numérique Python : `3 == 3.0`).
pub fn finish_pairing(mut out: Map<String, Value>, ids: &[i64]) -> Map<String, Value> {
    let in_cave = |v: &Value| match v {
        Value::Bool(b) => ids.contains(&i64::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => ids.contains(&i),
            None => n.as_f64().is_some_and(|f| ids.iter().any(|&i| i as f64 == f)),
        },
        _ => false,
    };
    let picks: Vec<Value> = match out.get("picks") {
        Some(Value::Array(a)) => a
            .iter()
            .filter(|p| p.get("wine_id").is_some_and(in_cave))
            .take(3)
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    out.insert("picks".into(), Value::Array(picks));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_first_to_last_brace() {
        let m = extract_json("Voici :\n```json\n{\"a\": {\"b\": 1}}\n```").ok();
        assert_eq!(m.map(Value::Object), Some(json!({"a": {"b": 1}})));
        assert!(matches!(extract_json("rien"), Err(ApiError::Unavailable(_))));
        assert!(matches!(extract_json("{pas du json}"), Err(ApiError::BadRequest(_))));
    }

    #[test]
    fn label_color_is_sanitized() {
        let m = |v: Value| v.as_object().cloned().unwrap_or_default();
        assert_eq!(finish_label(m(json!({"color": "white"})))["color"], json!("white"));
        assert_eq!(finish_label(m(json!({"color": "orange"})))["color"], json!(null));
        assert_eq!(finish_label(m(json!({})))["color"], json!(null));
    }

    #[test]
    fn pairing_keeps_known_ids_max_three() {
        let out = json!({"picks": [{"wine_id": 9}, {"wine_id": 1}, {"wine_id": 2.0}, {"wine_id": "3"}, {"wine_id": 3}, {"wine_id": 1}], "tip": "x"});
        let got = finish_pairing(out.as_object().cloned().unwrap_or_default(), &[1, 2, 3]);
        assert_eq!(
            Value::Object(got),
            json!({"picks": [{"wine_id": 1}, {"wine_id": 2.0}, {"wine_id": 3}], "tip": "x"})
        );
    }
}
