//! Serveur HTTP : mêmes routes, mêmes JSON et mêmes codes que la version Python.
//!
//! Le routage est fait à la main (comme `dispatch()` en Python) pour garder le même comportement
//! sur les cas limites : une route inconnue ou une mauvaise méthode donne 404 JSON, jamais 405.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::Connection;
use serde_json::{Map, Value, json};

use crate::ai::{self, AiProvider, AiRequest};
use crate::compat::{get, strip_truncate};
use crate::db;
use crate::error::{ApiError, json_response};
use crate::photos;

/// Taille maximale d'un corps de requête (photo en base64 comprise).
pub const MAX_BODY: usize = 12_000_000;

#[derive(rust_embed::Embed)]
#[folder = "web/"]
struct Assets;

pub struct AppState {
    db: Mutex<Connection>,
    data_dir: PathBuf,
    /// `None` quand l'IA est désactivée (`APOGEE_AI_PROVIDER=none`).
    ai: Option<Arc<dyn AiProvider>>,
    /// Un seul appel IA à la fois.
    ai_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    /// Ouvre (et migre) `data_dir/cave.db`, crée `data_dir/photos/`.
    pub fn open(data_dir: PathBuf, ai: Option<Arc<dyn AiProvider>>) -> Result<Self, Box<dyn std::error::Error>> {
        std::fs::create_dir_all(data_dir.join("photos"))?;
        let conn = db::open(&data_dir.join("cave.db"))?;
        Ok(Self {
            db: Mutex::new(conn),
            data_dir,
            ai,
            ai_lock: tokio::sync::Mutex::new(()),
        })
    }

    fn photos_dir(&self) -> PathBuf {
        self.data_dir.join("photos")
    }
}

pub fn router(state: AppState) -> Router {
    Router::new().fallback(handle).with_state(Arc::new(state))
}

type Shared = Arc<AppState>;

async fn handle(State(st): State<Shared>, req: Request) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let result = match method {
        Method::GET | Method::HEAD => get_route(&st, &path).await,
        Method::POST | Method::PUT | Method::DELETE => match read_body(req, &method).await {
            Ok(body) => api_route(st, &method, &path, body)
                .await
                .map(|v| json_response(StatusCode::OK, &v)),
            Err(e) => Err(e),
        },
        _ => return json_response(StatusCode::NOT_IMPLEMENTED, &json!({"error": "méthode non supportée"})),
    };
    result.unwrap_or_else(IntoResponse::into_response)
}

/// Corps JSON (objet). Vide → `{}`. Ignoré pour DELETE, comme en Python.
async fn read_body(req: Request, method: &Method) -> Result<Map<String, Value>, ApiError> {
    if *method == Method::DELETE {
        return Ok(Map::new());
    }
    let too_big = || ApiError::bad("requête trop grosse");
    let declared = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > MAX_BODY) {
        return Err(too_big());
    }
    let bytes = to_bytes(req.into_body(), MAX_BODY).await.map_err(|_| too_big())?;
    if bytes.is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(ApiError::bad("objet JSON attendu")),
        Err(e) => Err(ApiError::bad(e.to_string())),
    }
}

// ---------- GET ----------

fn file_response(body: Vec<u8>, content_type: String, cache: &'static str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, cache.to_owned()),
        ],
        body,
    )
        .into_response()
}

fn asset(name: &str, content_type: &str) -> Result<Response, ApiError> {
    let file = Assets::get(name).ok_or(ApiError::NotFound)?;
    Ok(file_response(
        file.data.into_owned(),
        content_type.to_owned(),
        "no-cache",
    ))
}

/// Nom de fichier statique servi : `^[\w.-]+\.(css|js|svg|png|webmanifest)$`, renvoie son type MIME.
fn static_type(name: &str) -> Option<&'static str> {
    let (stem, ext) = name.rsplit_once('.')?;
    let valid = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-');
    if stem.is_empty() || !name.chars().all(valid) {
        return None;
    }
    Some(match ext {
        "css" => "text/css",
        "js" => "application/javascript",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webmanifest" => "application/manifest+json",
        _ => return None,
    })
}

async fn get_route(st: &Shared, path: &str) -> Result<Response, ApiError> {
    match path {
        "/api/state" => {
            let mut v = with_tx(st, db::state).await?;
            // Le front masque le scan et « Ce soir » quand l'IA est désactivée.
            v["ai"] = Value::Bool(st.ai.is_some());
            return Ok(json_response(StatusCode::OK, &v));
        }
        "/api/summary" => {
            return with_tx(st, db::summary)
                .await
                .map(|v| json_response(StatusCode::OK, &v));
        }
        "/healthz" => {
            return with_tx(st, |c| Ok(c.query_row("SELECT 1", [], |_| Ok(()))?))
                .await
                .map(|()| json_response(StatusCode::OK, &serde_json::json!({"ok": true})));
        }
        "/" | "/index.html" => return asset("index.html", "text/html; charset=utf-8"),
        _ => {}
    }
    if let Some(name) = path.strip_prefix("/photos/") {
        let file = photos::photo_path(&st.photos_dir(), name).ok_or(ApiError::NotFound)?;
        let body = tokio::fs::read(file).await.map_err(|_| ApiError::NotFound)?;
        return Ok(file_response(body, "image/jpeg".into(), "public, max-age=31536000"));
    }
    let name = path.strip_prefix('/').unwrap_or(path);
    match static_type(name) {
        // ⚠ `; charset=utf-8` ajouté à tous les types, PNG compris, comme le Python.
        Some(t) => asset(name, &format!("{t}; charset=utf-8")),
        None => Err(ApiError::NotFound),
    }
}

// ---------- POST / PUT / DELETE ----------

/// Exécute `f` dans une transaction (commit si Ok, rollback sinon), hors du runtime async.
async fn with_tx<T, F>(st: &Shared, f: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> Result<T, ApiError> + Send + 'static,
{
    let st = Arc::clone(st);
    tokio::task::spawn_blocking(move || {
        let mut conn = st
            .db
            .lock()
            .map_err(|_| ApiError::Internal("verrou de la base empoisonné".into()))?;
        let tx = conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))?
}

/// `\d+` → id. Un nombre trop grand ne correspond à aucune ligne : 404.
fn id(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

async fn api_route(st: Shared, method: &Method, path: &str, body: Map<String, Value>) -> Result<Value, ApiError> {
    let Some(rest) = path.strip_prefix("/api/") else {
        return Err(ApiError::NotFound);
    };
    let seg: Vec<&str> = rest.split('/').collect();
    let m = method.as_str();

    // Routes sans base de données (traitées avant, comme dans le Python).
    match (m, seg.as_slice()) {
        ("POST", ["photo"]) => {
            let raw = photos::decode_upload(&body)?;
            let name = photos::save(&st.photos_dir(), &raw).await?;
            return Ok(json!({"photo": name}));
        }
        ("POST", ["ai", "label"]) => return ai_label(&st, &body).await,
        ("POST", ["ai", "pairing"]) => return ai_pairing(&st, &body).await,
        _ => {}
    }

    let found = with_tx(&st, {
        let method = m.to_owned();
        let seg: Vec<String> = seg.iter().map(|s| (*s).to_owned()).collect();
        move |c| {
            let seg: Vec<&str> = seg.iter().map(String::as_str).collect();
            Ok(match (method.as_str(), seg.as_slice()) {
                ("POST", ["wines"]) => Some(db::insert_wine(c, &body)?),
                ("PUT", ["wines", w]) => match id(w) {
                    Some(w) => Some(db::update_wine(c, w, &body)?),
                    None => None,
                },
                ("DELETE", ["wines", w]) => match id(w) {
                    Some(w) => Some(db::delete_wine(c, w)?),
                    None => None,
                },
                ("POST", ["wines", w, "bottles"]) => match id(w) {
                    Some(w) => {
                        db::add_bottles(c, w, db::quantity(&body)?, db::auto_place(&body))?;
                        Some(json!({"ok": true}))
                    }
                    None => None,
                },
                ("POST", ["bottles", b, "move"]) => match id(b) {
                    Some(b) => db::move_bottle(c, b, &body)?,
                    None => None,
                },
                ("POST", ["bottles", b, "drink"]) => match id(b) {
                    Some(b) => db::drink_bottle(c, b, &body)?,
                    None => None,
                },
                ("DELETE", ["bottles", b]) => match id(b) {
                    Some(b) => Some(db::delete_bottle(c, b)?),
                    None => None,
                },
                ("POST", ["bottles", "autoplace"]) => Some(db::autoplace(c, &body)?),
                ("PUT", ["tastings", t]) => match id(t) {
                    Some(t) => Some(db::update_tasting(c, t, &body)?),
                    None => None,
                },
                ("DELETE", ["tastings", t]) => match id(t) {
                    Some(t) => Some(db::delete_tasting(c, t)?),
                    None => None,
                },
                ("POST", ["zones"]) => Some(db::insert_zone(c, &body)?),
                ("PUT", ["zones", z]) => match id(z) {
                    Some(z) => Some(db::update_zone(c, z, &body)?),
                    None => None,
                },
                ("DELETE", ["zones", z]) => match id(z) {
                    Some(z) => Some(db::delete_zone(c, z)?),
                    None => None,
                },
                _ => None,
            })
        }
    })
    .await?;
    found.ok_or(ApiError::NotFound)
}

// ---------- IA ----------

async fn ai_label(st: &Shared, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let unknown = || ApiError::bad("photo inconnue");
    let photo = match get(body, "photo") {
        Value::String(s) => s.clone(),
        v if !crate::compat::truthy(v) => String::new(),
        _ => return Err(unknown()),
    };
    let path = photos::photo_path(&st.photos_dir(), &photo).ok_or_else(unknown)?;
    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Err(unknown());
    }
    let text = run_ai(
        st,
        AiRequest {
            prompt: ai::label_prompt(db::current_year()),
            image: Some(path),
        },
    )
    .await?;
    Ok(Value::Object(ai::finish_label(ai::extract_json(&text)?)))
}

async fn ai_pairing(st: &Shared, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let dish = match get(body, "dish") {
        Value::String(s) => strip_truncate(s, 200),
        v if !crate::compat::truthy(v) => String::new(),
        _ => return Err(ApiError::bad("plat invalide")),
    };
    if dish.is_empty() {
        return Err(ApiError::bad("plat vide"));
    }
    let wines = with_tx(st, db::pairing_wines).await?;
    if wines.is_empty() {
        return Err(ApiError::bad("la cave est vide"));
    }
    let prompt = ai::pairing_prompt(&dish, db::current_year(), &wines);
    let text = run_ai(st, AiRequest { prompt, image: None }).await?;
    let ids: Vec<i64> = wines.iter().map(|w| w.id).collect();
    Ok(Value::Object(ai::finish_pairing(ai::extract_json(&text)?, &ids)))
}

async fn run_ai(st: &Shared, req: AiRequest) -> Result<String, ApiError> {
    let ai = st
        .ai
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable("L'IA n'est pas configurée.".into()))?;
    let _guard = st
        .ai_lock
        .try_lock()
        .map_err(|_| ApiError::Unavailable("Une demande à l'IA est déjà en cours.".into()))?;
    Ok(ai.complete(req).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_names() {
        assert_eq!(static_type("app.css"), Some("text/css"));
        assert_eq!(static_type("icon-180.png"), Some("image/png"));
        assert_eq!(static_type("manifest.webmanifest"), Some("application/manifest+json"));
        assert_eq!(static_type(".css"), None);
        assert_eq!(static_type("a/b.css"), None);
        assert_eq!(static_type("index.html"), None);
    }

    #[test]
    fn ids() {
        assert_eq!(id("42"), Some(42));
        assert_eq!(id(""), None);
        assert_eq!(id("4a"), None);
        assert_eq!(id("99999999999999999999"), None);
    }
}
