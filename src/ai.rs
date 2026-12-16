//! IA sur action uniquement : scan d'étiquette et accord mets-vin.
//! Le fournisseur (CLI Claude Code, API Anthropic, API compatible OpenAI) est derrière le trait
//! `AiProvider`, ce qui permet aussi de le simuler dans les tests.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use base64::Engine;
use serde_json::{Map, Value, json};

use crate::db::PairingWine;
use crate::domain;
use crate::error::ApiError;

/// Délai maximal d'un appel IA (celui de la version Python).
pub const TIMEOUT: Duration = Duration::from_secs(150);

pub struct AiRequest {
    pub prompt: String,
    /// Photo JPEG jointe (étiquette), pour le scan.
    pub image: Option<PathBuf>,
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

/// Exécute un prompt (avec une image éventuelle) et renvoie la réponse texte brute.
pub trait AiProvider: Send + Sync {
    fn complete(&self, req: AiRequest) -> AiFuture;
}

// ---------- CLI Claude Code ----------

/// `claude -p` sur l'hôte, connecté par l'utilisateur lui-même. Apogee ne manipule aucun identifiant.
pub struct ClaudeCli {
    pub bin: PathBuf,
    /// Répertoire de travail sans image (celui des données, comme le Python).
    pub workdir: PathBuf,
    pub timeout: Duration,
}

impl ClaudeCli {
    pub fn new(bin: PathBuf, workdir: PathBuf) -> Self {
        Self {
            bin,
            workdir,
            timeout: TIMEOUT,
        }
    }
}

impl AiProvider for ClaudeCli {
    fn complete(&self, req: AiRequest) -> AiFuture {
        let mut cmd = tokio::process::Command::new(&self.bin);
        match &req.image {
            // Claude lit lui-même la photo avec l'outil Read, depuis son dossier.
            Some(img) => {
                let name = img
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let prompt = format!(
                    "Lis l'image {name} (étiquette de vin) avec l'outil Read.\n{}",
                    req.prompt
                );
                cmd.args(["-p", &prompt, "--model", "sonnet", "--output-format", "text"]);
                cmd.args(["--allowedTools", "Read"]);
                cmd.current_dir(img.parent().unwrap_or(&self.workdir));
            }
            None => {
                cmd.args(["-p", &req.prompt, "--model", "sonnet", "--output-format", "text"]);
                cmd.current_dir(&self.workdir);
            }
        }
        cmd.stdin(Stdio::null()).kill_on_drop(true);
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
                return Err(AiError::Failed(short(msg)));
            }
            Ok(stdout)
        })
    }
}

fn short(msg: &str) -> String {
    msg.trim().chars().take(300).collect()
}

// ---------- API HTTP (Anthropic, compatible OpenAI) ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpFlavor {
    Anthropic,
    OpenAiCompat,
}

pub const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com";
pub const ANTHROPIC_MODEL: &str = "claude-opus-5-5";

#[derive(Clone)]
pub struct HttpProvider {
    flavor: HttpFlavor,
    client: reqwest::Client,
    /// Sans `/` final.
    base_url: String,
    api_key: Option<String>,
    model: String,
}

impl HttpProvider {
    pub fn new(
        flavor: HttpFlavor,
        base_url: String,
        api_key: Option<String>,
        model: String,
    ) -> Result<Self, reqwest::Error> {
        Ok(Self {
            flavor,
            client: reqwest::Client::builder().timeout(TIMEOUT).build()?,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
            model,
        })
    }

    /// URL et corps JSON de la requête.
    fn build(&self, prompt: &str, image_b64: Option<&str>) -> (String, Value) {
        match self.flavor {
            HttpFlavor::Anthropic => {
                let mut content = Vec::new();
                if let Some(data) = image_b64 {
                    content.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": data}}));
                }
                content.push(json!({"type": "text", "text": prompt}));
                let mut body = json!({
                    "model": self.model,
                    "max_tokens": 16000,
                    "messages": [{"role": "user", "content": content}],
                });
                if self.model == ANTHROPIC_MODEL {
                    // Si le modèle refuse, l'API relance la même requête sur un modèle de repli.
                    body["fallbacks"] = json!("default");
                }
                (format!("{}/v1/messages", self.base_url), body)
            }
            HttpFlavor::OpenAiCompat => {
                let content = match image_b64 {
                    Some(data) => json!([
                        {"type": "text", "text": prompt},
                        {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{data}")}},
                    ]),
                    // Texte seul : une simple chaîne, acceptée par tous les serveurs compatibles.
                    None => json!(prompt),
                };
                let body = json!({"model": self.model, "messages": [{"role": "user", "content": content}]});
                (format!("{}/chat/completions", self.base_url), body)
            }
        }
    }

    fn send(&self, url: String, body: Value) -> reqwest::RequestBuilder {
        let req = self
            .client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string());
        match (self.flavor, &self.api_key) {
            (HttpFlavor::Anthropic, key) => req
                .header("x-api-key", key.as_deref().unwrap_or_default())
                .header("anthropic-version", "2026-10-21")
                .header("anthropic-beta", "server-side-fallback-2026-07-01"),
            (HttpFlavor::OpenAiCompat, Some(key)) => req.bearer_auth(key),
            (HttpFlavor::OpenAiCompat, None) => req,
        }
    }
}

/// Texte de la réponse, ou message d'erreur lisible.
pub fn response_text(flavor: HttpFlavor, status: u16, body: &str) -> Result<String, AiError> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let detail = v
            .pointer("/error/message")
            .and_then(Value::as_str)
            .or_else(|| v.get("error").and_then(Value::as_str))
            .unwrap_or(body);
        return Err(AiError::Failed(short(&format!("Erreur de l'IA ({status}) : {detail}"))));
    }
    let text = match flavor {
        HttpFlavor::Anthropic => {
            if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
                return Err(AiError::Failed("L'IA a refusé de répondre.".into()));
            }
            v.get("content").and_then(Value::as_array).map(|blocks| {
                blocks
                    .iter()
                    .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                    .collect::<String>()
            })
        }
        HttpFlavor::OpenAiCompat => v
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .map(str::to_owned),
    };
    text.filter(|t| !t.trim().is_empty())
        .ok_or_else(|| AiError::Failed("Réponse de l'IA vide.".into()))
}

impl AiProvider for HttpProvider {
    fn complete(&self, req: AiRequest) -> AiFuture {
        let this = self.clone();
        Box::pin(async move {
            let image = match &req.image {
                Some(path) => {
                    let bytes = tokio::fs::read(path)
                        .await
                        .map_err(|e| AiError::Failed(format!("photo illisible : {e}")))?;
                    Some(base64::engine::general_purpose::STANDARD.encode(bytes))
                }
                None => None,
            };
            let (url, body) = this.build(&req.prompt, image.as_deref());
            let net = |e: reqwest::Error| {
                if e.is_timeout() {
                    AiError::Timeout
                } else {
                    AiError::Failed(short(&format!("IA injoignable : {e}")))
                }
            };
            let resp = this.send(url, body).send().await.map_err(net)?;
            let status = resp.status().as_u16();
            let text = resp.text().await.map_err(net)?;
            response_text(this.flavor, status, &text)
        })
    }
}

/// Extrait l'objet JSON de la réponse : du premier `{` au dernier `}` (regex `\{.*\}` du Python).
pub fn extract_json(text: &str) -> Result<Map<String, Value>, ApiError> {
    let unreadable = || ApiError::Unavailable("Réponse de l'IA illisible.".into());
    let start = text.find('{').ok_or_else(unreadable)?;
    let end = text.rfind('}').filter(|&e| e > start).ok_or_else(unreadable)?;
    match serde_json::from_str::<Value>(&text[start..=end]) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(unreadable()),
        // json.loads lève ValueError → 400 côté Python.
        Err(e) => Err(ApiError::bad(e.to_string())),
    }
}

/// Consigne du scan. Le fournisseur y joint l'image (le CLI ajoute « Lis l'image … avec l'outil Read. »).
/// Langue des phrases rédigées par l'IA (`garde_note`, `why`, `tip`).
fn language(lang: &str) -> &'static str {
    if lang == "en" { "en anglais" } else { "en français" }
}

pub fn label_prompt(year: i64, lang: &str) -> String {
    let lang = language(lang);
    format!(
        "Réponds UNIQUEMENT par un objet JSON, sans texte autour, avec ces clés (null si inconnu) :
name (cuvée), producer (domaine/château), appellation, region (ex: Bordeaux, Bourgogne, Vallée du Rhône),
country, color (un parmi red, white, rose, sparkling, sweet, fortified), vintage (entier), grapes (texte court),
size_ml (entier, 750 par défaut), drink_from, drink_peak, drink_until (années entières : fenêtre de garde
réaliste pour CE vin et CE millésime, selon ta connaissance de l'appellation et du producteur ; nous sommes en {year}),
garde_note (1 phrase {lang} qui justifie la garde)."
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

pub fn pairing_prompt(dish: &str, year: i64, wines: &[PairingWine], lang: &str) -> String {
    let lang = language(lang);
    let cave = wines.iter().map(|w| w.line.as_str()).collect::<Vec<_>>().join("\n");
    format!(
        "Tu es sommelier. Plat de ce soir : « {dish} ». Nous sommes en {year}.
Voici MA cave (id | couleur | vin | appellation | millésime | cépages | fenêtre de garde) :
{cave}
Choisis 1 à 3 vins UNIQUEMENT dans cette liste, en privilégiant ceux qui sont dans leur fenêtre de garde.
Réponds UNIQUEMENT par un JSON : {{\"picks\": [{{\"wine_id\": <id>, \"why\": \"<1 phrase {lang}>\"}}],
\"tip\": \"<1 phrase {lang} : température de service / carafe, ou ce qui manque dans la cave pour ce plat>\"}}"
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
    fn prompts_follow_language() {
        assert!(label_prompt(2026, "fr").contains("1 phrase en français"));
        assert!(label_prompt(2026, "en").contains("1 phrase en anglais"));
        let p = pairing_prompt("magret", 2026, &[], "en");
        assert!(p.contains("<1 phrase en anglais>") && p.contains("<1 phrase en anglais : température"));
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

    /// Faux serveur : renvoie `reply` et garde les en-têtes et le corps reçus.
    async fn fake_server(
        reply: Value,
        status: u16,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<(axum::http::HeaderMap, Value)>>>,
    ) {
        use std::sync::{Arc, Mutex};
        let seen: Arc<Mutex<Vec<(axum::http::HeaderMap, Value)>>> = Arc::default();
        let log = seen.clone();
        let app = axum::Router::new().fallback(move |headers: axum::http::HeaderMap, body: String| {
            let log = log.clone();
            let reply = reply.clone();
            async move {
                log.lock()
                    .expect("verrou")
                    .push((headers, serde_json::from_str(&body).unwrap_or(Value::Null)));
                (
                    axum::http::StatusCode::from_u16(status).expect("statut"),
                    reply.to_string(),
                )
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await });
        (format!("http://{addr}"), seen)
    }

    #[tokio::test]
    async fn anthropic_request_and_response() {
        let (url, seen) = fake_server(
            json!({"stop_reason": "end_turn", "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "{\"a\": 1}"}]}),
            200,
        )
        .await;
        let dir = tempfile::tempdir().expect("tempdir");
        let img = dir.path().join("x.jpg");
        std::fs::write(&img, [0xFF, 0xD8, 0xFF]).expect("écriture");
        let p = HttpProvider::new(
            HttpFlavor::Anthropic,
            format!("{url}/"),
            Some("k".into()),
            ANTHROPIC_MODEL.into(),
        )
        .expect("client");
        let out = p
            .complete(AiRequest {
                prompt: "lis".into(),
                image: Some(img),
            })
            .await
            .expect("réponse");
        assert_eq!(out, "{\"a\": 1}");
        let (h, body) = seen.lock().expect("verrou")[0].clone();
        assert_eq!(h["x-api-key"], "k");
        assert_eq!(h["anthropic-version"], "2026-10-21");
        assert_eq!(body["model"], ANTHROPIC_MODEL);
        assert_eq!(body["fallbacks"], "default");
        assert_eq!(body["messages"][0]["content"][0]["source"]["data"], "/9j/");
        assert_eq!(
            body["messages"][0]["content"][1],
            json!({"type": "text", "text": "lis"})
        );
    }

    #[tokio::test]
    async fn openai_compat_request_and_errors() {
        let (url, seen) = fake_server(json!({"choices": [{"message": {"content": "ok"}}]}), 200).await;
        let p = HttpProvider::new(HttpFlavor::OpenAiCompat, url, None, "m".into()).expect("client");
        let out = p
            .complete(AiRequest {
                prompt: "plat".into(),
                image: None,
            })
            .await
            .expect("réponse");
        assert_eq!(out, "ok");
        let (h, body) = seen.lock().expect("verrou")[0].clone();
        assert!(h.get("authorization").is_none());
        assert_eq!(
            body,
            json!({"model": "m", "messages": [{"role": "user", "content": "plat"}]})
        );

        let (url, _) = fake_server(json!({"error": {"message": "bad key"}}), 401).await;
        let p = HttpProvider::new(HttpFlavor::OpenAiCompat, url, Some("k".into()), "m".into()).expect("client");
        let err = p
            .complete(AiRequest {
                prompt: "x".into(),
                image: None,
            })
            .await
            .err();
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Erreur de l'IA (401) : bad key")
        );
    }

    #[test]
    fn response_text_edge_cases() {
        let refusal = r#"{"stop_reason": "refusal", "content": []}"#;
        assert!(response_text(HttpFlavor::Anthropic, 200, refusal).is_err());
        assert!(response_text(HttpFlavor::OpenAiCompat, 200, r#"{"choices": []}"#).is_err());
        assert!(response_text(HttpFlavor::OpenAiCompat, 500, "boom").is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn claude_cli_args_and_cwd() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("claude");
        std::fs::write(
            &bin,
            "#!/bin/sh\npwd\nfor a in \"$@\"; do printf '[%s]\\n' \"$a\"; done\n",
        )
        .expect("script");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let photos = dir.path().join("photos");
        std::fs::create_dir(&photos).expect("mkdir");
        let cli = ClaudeCli::new(bin, dir.path().to_path_buf());
        let real = |p: &std::path::Path| std::fs::canonicalize(p).expect("chemin").display().to_string();

        let out = cli
            .complete(AiRequest {
                prompt: "Consigne".into(),
                image: Some(photos.join("a.jpg")),
            })
            .await
            .expect("sortie");
        let expected = format!(
            "{}\n[-p]\n[Lis l'image a.jpg (étiquette de vin) avec l'outil Read.\nConsigne]\n[--model]\n[sonnet]\n[--output-format]\n[text]\n[--allowedTools]\n[Read]\n",
            real(&photos)
        );
        assert_eq!(out, expected);

        let out = cli
            .complete(AiRequest {
                prompt: "Plat".into(),
                image: None,
            })
            .await
            .expect("sortie");
        let expected = format!(
            "{}\n[-p]\n[Plat]\n[--model]\n[sonnet]\n[--output-format]\n[text]\n",
            real(dir.path())
        );
        assert_eq!(out, expected);
    }
}
