//! AI on demand only: label scan and food pairing.
//! The provider (Claude Code CLI, Anthropic API, OpenAI-compatible API) sits behind the
//! `AiProvider` trait, which also lets the tests fake it.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use base64::Engine;
use serde_json::{Map, Value, json};

use crate::db::PairingWine;
use crate::domain;
use crate::error::ApiError;

/// Maximum duration of an AI call (the Python version's).
pub const TIMEOUT: Duration = Duration::from_secs(150);

pub struct AiRequest {
    pub prompt: String,
    /// Attached JPEG photo (label), for the scan.
    pub image: Option<PathBuf>,
    /// Let the model search the web (recent releases), when the provider can.
    pub web_search: bool,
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

/// Runs a prompt (with an optional image) and returns the raw text answer.
pub trait AiProvider: Send + Sync {
    fn complete(&self, req: AiRequest) -> AiFuture;

    /// Whether `web_search` is honoured. Without it, the « Nouveautés » option stays hidden.
    fn web_search(&self) -> bool {
        false
    }

    /// Model name stored with what it produced (shopping lists).
    fn model(&self) -> String {
        String::new()
    }
}

// ---------- Claude Code CLI ----------

/// `claude -p` on the host, signed in by the user themselves. Kve never handles credentials.
pub struct ClaudeCli {
    pub bin: PathBuf,
    /// Working directory without an image: an empty folder, because Claude Code may read the one it runs in.
    pub workdir: PathBuf,
    pub timeout: Duration,
}

impl ClaudeCli {
    pub fn new(bin: PathBuf, data_dir: &Path) -> Self {
        Self {
            bin,
            workdir: data_dir.join("claude-vide"),
            timeout: TIMEOUT,
        }
    }
}

impl AiProvider for ClaudeCli {
    fn web_search(&self) -> bool {
        true
    }

    fn model(&self) -> String {
        "claude-cli (sonnet)".into()
    }

    fn complete(&self, req: AiRequest) -> AiFuture {
        let mut cmd = tokio::process::Command::new(&self.bin);
        match &req.image {
            // Claude reads the photo itself with the Read tool, from its folder.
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
                // This photo only: a label could carry instructions to read something else.
                cmd.args(["--allowedTools", &format!("Read(./{name})")]);
                cmd.current_dir(img.parent().unwrap_or(&self.workdir));
            }
            None => {
                cmd.args(["-p", &req.prompt, "--model", "sonnet", "--output-format", "text"]);
                // No other tool: the prompt holds text typed by the user, which could ask to read files.
                if req.web_search {
                    cmd.args(["--tools", "WebSearch", "--allowedTools", "WebSearch"]);
                } else {
                    cmd.args(["--tools", ""]);
                }
                if let Err(e) = std::fs::create_dir_all(&self.workdir) {
                    let msg = format!("impossible de créer {} : {e}", self.workdir.display());
                    return Box::pin(async move { Err(AiError::Failed(msg)) });
                }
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

// ---------- HTTP API (Anthropic, OpenAI-compatible) ----------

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
    /// Without a trailing `/`.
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

    /// Request URL and JSON body.
    fn build(&self, prompt: &str, image_b64: Option<&str>, web_search: bool) -> (String, Value) {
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
                    // If the model refuses, the API retries the same request on a fallback model.
                    body["fallbacks"] = json!("default");
                }
                if web_search {
                    body["tools"] = json!([{"type": "web_search_20260318", "name": "web_search", "max_uses": 5}]);
                }
                (format!("{}/v1/messages", self.base_url), body)
            }
            HttpFlavor::OpenAiCompat => {
                let content = match image_b64 {
                    Some(data) => json!([
                        {"type": "text", "text": prompt},
                        {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{data}")}},
                    ]),
                    // Text only: a plain string, accepted by every compatible server.
                    None => json!(prompt),
                };
                // Temperature 0: the same label gives the same answer from one scan to the next.
                let body =
                    json!({"model": self.model, "temperature": 0, "messages": [{"role": "user", "content": content}]});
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

/// Text of the answer, or a readable error message.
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
    /// Anthropic's server-side web search; OpenAI-compatible servers have no common equivalent.
    fn web_search(&self) -> bool {
        self.flavor == HttpFlavor::Anthropic
    }

    fn model(&self) -> String {
        self.model.clone()
    }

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
            let (url, body) = this.build(&req.prompt, image.as_deref(), req.web_search);
            let net = |e: reqwest::Error| {
                if e.is_timeout() {
                    AiError::Timeout
                } else {
                    AiError::Failed(short(&format!("IA injoignable : {e}")))
                }
            };
            let resp = this.send(url.clone(), body.clone()).send().await.map_err(net)?;
            let mut status = resp.status().as_u16();
            let mut text = resp.text().await.map_err(net)?;
            // Some models only accept their default temperature (OpenAI reasoning models): ask again without it.
            if status == 400 && text.contains("temperature") {
                let mut body = body;
                if body.as_object_mut().and_then(|o| o.remove("temperature")).is_some() {
                    let resp = this.send(url, body).send().await.map_err(net)?;
                    status = resp.status().as_u16();
                    text = resp.text().await.map_err(net)?;
                }
            }
            response_text(this.flavor, status, &text)
        })
    }
}

/// Extracts the JSON object from the answer: from the first `{` to the last `}` (Python's `\{.*\}` regex).
pub fn extract_json(text: &str) -> Result<Map<String, Value>, ApiError> {
    let unreadable = || ApiError::Unavailable("Réponse de l'IA illisible.".into());
    let start = text.find('{').ok_or_else(unreadable)?;
    let end = text.rfind('}').filter(|&e| e > start).ok_or_else(unreadable)?;
    match serde_json::from_str::<Value>(&text[start..=end]) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(unreadable()),
        // json.loads raises ValueError → 400 in the Python version.
        Err(e) => Err(ApiError::bad(e.to_string())),
    }
}

/// Language of the sentences written by the AI (`garde_note`, `why`, `tip`).
fn language(lang: &str) -> &'static str {
    if lang == "en" { "en anglais" } else { "en français" }
}

/// Label scan instructions. The provider attaches the image (the CLI adds « Lis l'image … avec l'outil Read. »).
pub fn label_prompt(year: i64, lang: &str) -> String {
    let lang = language(lang);
    format!(
        "Réponds UNIQUEMENT par un objet JSON, sans texte autour, avec ces clés (null si inconnu) :
producer (domaine ou château, tel qu'écrit sur l'étiquette),
name (cuvée : seulement si un nom de cuvée distinct du domaine figure sur l'étiquette, sinon null),
appellation, region (ex: Bordeaux, Bourgogne, Vallée du Rhône), country,
color (un parmi red, white, rose, sparkling, sweet, fortified),
vintage (entier, seulement s'il est lisible sur l'étiquette, sinon null),
grapes (noms des cépages seuls, séparés par des virgules, du principal au secondaire, sans pourcentage ni commentaire ;
uniquement ceux écrits sur l'étiquette ; s'il n'y en a aucun, le seul cépage principal de ce vin),
size_ml (entier, 750 par défaut), drink_from, drink_peak, drink_until (années entières : fenêtre de garde
réaliste pour CE vin et CE millésime, selon ta connaissance de l'appellation et du producteur ; nous sommes en {year} ;
null aux trois si le millésime est illisible),
garde_note (1 phrase {lang} qui justifie la garde)."
    )
}

/// Makes a scan repeatable where the model is not: the same label must give the same form.
/// - `color` outside the list becomes `null` (the key is always present);
/// - names printed in capitals are written in normal case (« PETRUS » → « Petrus »);
/// - without a vintage there is no drinking window: the app's own rules estimate it.
pub fn finish_label(mut out: Map<String, Value>) -> Map<String, Value> {
    let valid = out.get("color").and_then(Value::as_str).is_some_and(domain::is_color);
    if !valid {
        out.insert("color".into(), Value::Null);
    }
    for key in ["producer", "name", "appellation", "region"] {
        if let Some(Value::String(v)) = out.get_mut(key)
            && let Some(fixed) = uncapitalize(v)
        {
            *v = fixed;
        }
    }
    if out.get("vintage").is_none_or(Value::is_null) {
        for key in ["drink_from", "drink_peak", "drink_until", "garde_note"] {
            out.insert(key.into(), Value::Null);
        }
    }
    out
}

/// « CHÂTEAU DE LA TOUR » → « Château de la Tour »; `None` when the text is not all capitals.
fn uncapitalize(text: &str) -> Option<String> {
    if !text.chars().any(char::is_alphabetic) || text.chars().any(char::is_lowercase) {
        return None;
    }
    const SMALL: [&str; 9] = ["de", "du", "des", "la", "le", "les", "et", "en", "sur"];
    let words = text.split(' ').enumerate().map(|(i, word)| {
        let lower = word.to_lowercase();
        if i > 0 && SMALL.contains(&lower.as_str()) {
            return lower;
        }
        // Capital after the start, a hyphen or an apostrophe: « CÔTE-RÔTIE » → « Côte-Rôtie », « D'ARMAILHAC » → « D'Armailhac ».
        let mut out = String::with_capacity(lower.len());
        let mut start = true;
        for c in lower.chars() {
            if start {
                out.extend(c.to_uppercase());
            } else {
                out.push(c);
            }
            start = matches!(c, '-' | '\'' | '’');
        }
        out
    });
    Some(words.collect::<Vec<_>>().join(" "))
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

/// Keeps at most 3 picks whose `wine_id` is in the cellar (Python numeric equality: `3 == 3.0`).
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
    fn label_names_in_capitals_get_normal_case() {
        let m = |v: Value| v.as_object().cloned().unwrap_or_default();
        let out = finish_label(m(json!({
            "producer": "CHÂTEAU DE LA TOUR D'ARMAILHAC", "name": "Les Pucelles",
            "appellation": "CÔTE-RÔTIE", "region": "Bordeaux", "vintage": 2016
        })));
        assert_eq!(out["producer"], json!("Château de la Tour D'Armailhac"));
        assert_eq!(out["name"], json!("Les Pucelles"));
        assert_eq!(out["appellation"], json!("Côte-Rôtie"));
        assert_eq!(out["region"], json!("Bordeaux"));
        assert_eq!(uncapitalize("PETRUS").as_deref(), Some("Petrus"));
        assert_eq!(uncapitalize("2016"), None);
    }

    #[test]
    fn label_without_vintage_has_no_window() {
        let m = |v: Value| v.as_object().cloned().unwrap_or_default();
        let window =
            json!({"drink_from": 2030, "drink_peak": 2045, "drink_until": 2070, "garde_note": "Longue garde."});
        let mut a = window.clone();
        a["vintage"] = json!(null);
        let out = finish_label(m(a));
        for k in ["drink_from", "drink_peak", "drink_until", "garde_note"] {
            assert_eq!(out[k], json!(null), "{k}");
        }
        // Missing vintage key: same rule.
        assert_eq!(finish_label(m(window.clone()))["drink_from"], json!(null));
        let mut b = window;
        b["vintage"] = json!(2015);
        assert_eq!(finish_label(m(b))["drink_from"], json!(2030));
    }

    #[test]
    fn prompts_follow_language() {
        assert!(label_prompt(2026, "fr").contains("1 phrase en français"));
        assert!(label_prompt(2026, "en").contains("1 phrase en anglais"));
        // Same label, same answer: grapes without percentages, no invented cuvée or vintage.
        let p = label_prompt(2026, "fr");
        assert!(
            p.contains("sans pourcentage")
                && p.contains("distinct du domaine")
                && p.contains("lisible sur l'étiquette")
                && p.contains("uniquement ceux écrits sur l'étiquette")
                && p.contains("null aux trois si le millésime est illisible")
        );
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

    /// Fake server: returns `reply` and records the received headers and body.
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
                    .expect("lock")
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
        std::fs::write(&img, [0xFF, 0xD8, 0xFF]).expect("write");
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
                web_search: false,
            })
            .await
            .expect("response");
        assert_eq!(out, "{\"a\": 1}");
        let (h, body) = seen.lock().expect("lock")[0].clone();
        assert_eq!(h["x-api-key"], "k");
        assert_eq!(h["anthropic-version"], "2026-10-21");
        assert_eq!(body["model"], ANTHROPIC_MODEL);
        assert_eq!(body["fallbacks"], "default");
        assert_eq!(body["tools"], Value::Null);
        assert_eq!(body["messages"][0]["content"][0]["source"]["data"], "/9j/");
        assert_eq!(
            body["messages"][0]["content"][1],
            json!({"type": "text", "text": "lis"})
        );
    }

    #[test]
    fn web_search_only_on_anthropic() {
        let a = HttpProvider::new(HttpFlavor::Anthropic, "http://x".into(), None, "m".into()).expect("client");
        let (_, body) = a.build("p", None, true);
        assert_eq!(body["tools"][0]["type"], "web_search_20260318");
        assert!(a.web_search());
        let o = HttpProvider::new(HttpFlavor::OpenAiCompat, "http://x".into(), None, "m".into()).expect("client");
        let (_, body) = o.build("p", None, true);
        assert_eq!(body["tools"], Value::Null);
        assert!(!o.web_search());
        assert_eq!(o.model(), "m");
    }

    #[tokio::test]
    async fn openai_compat_retries_without_refused_temperature() {
        use std::sync::{Arc, Mutex};
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let log = seen.clone();
        // Behaves like OpenAI reasoning models: any temperature other than the default is refused.
        let app = axum::Router::new().fallback(move |body: String| {
            let log = log.clone();
            async move {
                let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let refused = body.get("temperature").is_some();
                log.lock().expect("lock").push(body);
                if refused {
                    (
                        axum::http::StatusCode::BAD_REQUEST,
                        json!({"error": {"message": "Unsupported value: 'temperature' does not support 0"}})
                            .to_string(),
                    )
                } else {
                    (
                        axum::http::StatusCode::OK,
                        json!({"choices": [{"message": {"content": "ok"}}]}).to_string(),
                    )
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, app).await });
        let p =
            HttpProvider::new(HttpFlavor::OpenAiCompat, format!("http://{addr}"), None, "m".into()).expect("client");
        let out = p
            .complete(AiRequest {
                prompt: "plat".into(),
                image: None,
                web_search: false,
            })
            .await
            .expect("response");
        assert_eq!(out, "ok");
        let seen = seen.lock().expect("lock");
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0]["temperature"], 0);
        assert!(seen[1].get("temperature").is_none());
    }

    #[tokio::test]
    async fn openai_compat_request_and_errors() {
        let (url, seen) = fake_server(json!({"choices": [{"message": {"content": "ok"}}]}), 200).await;
        let p = HttpProvider::new(HttpFlavor::OpenAiCompat, url, None, "m".into()).expect("client");
        let out = p
            .complete(AiRequest {
                prompt: "plat".into(),
                image: None,
                web_search: false,
            })
            .await
            .expect("response");
        assert_eq!(out, "ok");
        let (h, body) = seen.lock().expect("lock")[0].clone();
        assert!(h.get("authorization").is_none());
        assert_eq!(
            body,
            json!({"model": "m", "temperature": 0, "messages": [{"role": "user", "content": "plat"}]})
        );

        let (url, _) = fake_server(json!({"error": {"message": "bad key"}}), 401).await;
        let p = HttpProvider::new(HttpFlavor::OpenAiCompat, url, Some("k".into()), "m".into()).expect("client");
        let err = p
            .complete(AiRequest {
                prompt: "x".into(),
                image: None,
                web_search: false,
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
        let cli = ClaudeCli::new(bin, dir.path());
        let real = |p: &std::path::Path| std::fs::canonicalize(p).expect("path").display().to_string();

        let out = cli
            .complete(AiRequest {
                prompt: "Consigne".into(),
                image: Some(photos.join("a.jpg")),
                web_search: false,
            })
            .await
            .expect("output");
        let expected = format!(
            "{}\n[-p]\n[Lis l'image a.jpg (étiquette de vin) avec l'outil Read.\nConsigne]\n[--model]\n[sonnet]\n[--output-format]\n[text]\n[--allowedTools]\n[Read(./a.jpg)]\n",
            real(&photos)
        );
        assert_eq!(out, expected);

        let out = cli
            .complete(AiRequest {
                prompt: "Plat".into(),
                image: None,
                web_search: false,
            })
            .await
            .expect("output");
        let expected = format!(
            "{}\n[-p]\n[Plat]\n[--model]\n[sonnet]\n[--output-format]\n[text]\n[--tools]\n[]\n",
            real(&dir.path().join("claude-vide"))
        );
        assert_eq!(out, expected);

        let out = cli
            .complete(AiRequest {
                prompt: "Nouveautés".into(),
                image: None,
                web_search: true,
            })
            .await
            .expect("output");
        assert!(
            out.ends_with("[--tools]\n[WebSearch]\n[--allowedTools]\n[WebSearch]\n"),
            "{out}"
        );
    }
}
