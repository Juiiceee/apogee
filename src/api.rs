//! Serveur HTTP : mêmes routes, mêmes JSON et mêmes codes que la version Python.
//!
//! Le routage est fait à la main (comme `dispatch()` en Python) pour garder le même comportement
//! sur les cas limites : une route inconnue ou une mauvaise méthode donne 404 JSON, jamais 405.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::Connection;
use serde_json::{Map, Value, json};

use crate::ai::{self, AiProvider, AiRequest};
use crate::auth::{self, AuthMode, Throttle, User};
use crate::compat::{get, strip_truncate};
use crate::db;
use crate::error::{ApiError, json_response};
use crate::photos;

/// Taille maximale d'un corps de requête (photo en base64 comprise).
pub const MAX_BODY: usize = 12_000_000;

#[derive(rust_embed::Embed)]
#[folder = "web/"]
struct Assets;

/// Empreinte du front embarqué : elle change dès qu'un fichier de `web/` change.
/// Le front la compare à son retour au premier plan pour se recharger après une mise à jour.
fn web_version() -> &'static str {
    static VERSION: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        use sha2::{Digest, Sha256};
        let mut names: Vec<_> = Assets::iter().collect();
        names.sort();
        let mut h = Sha256::new();
        for name in names {
            if let Some(f) = Assets::get(&name) {
                h.update(name.as_bytes());
                h.update(f.metadata.sha256_hash());
            }
        }
        h.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect()
    });
    &VERSION
}

/// Réglages du serveur (hors dossier de données).
pub struct Options {
    /// `None` : IA désactivée.
    pub ai: Option<Arc<dyn AiProvider>>,
    /// Pourquoi l'IA est désactivée alors qu'elle était demandée (affiché dans les réglages).
    pub ai_error: Option<String>,
    pub auth: AuthMode,
    /// Cookie `Secure` (appli servie en HTTPS).
    pub secure_cookie: bool,
    /// Jeton qui ouvre `/api/stats` sans session (widget homepage).
    pub stats_token: Option<String>,
    /// Langue par défaut de l'interface (`fr` ou `en`).
    pub lang: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ai: None,
            ai_error: None,
            auth: AuthMode::Local,
            secure_cookie: false,
            stats_token: None,
            lang: "fr".into(),
        }
    }
}

pub struct AppState {
    db: Mutex<Connection>,
    data_dir: PathBuf,
    /// `None` quand l'IA est désactivée (`APOGEE_AI_PROVIDER=none`).
    ai: Option<Arc<dyn AiProvider>>,
    ai_error: Option<String>,
    /// Un seul appel IA à la fois.
    ai_lock: tokio::sync::Mutex<()>,
    auth: AuthMode,
    secure_cookie: bool,
    stats_token: Option<String>,
    lang: String,
    throttle: Throttle,
}

impl AppState {
    /// Ouvre (et migre) `data_dir/cave.db`, crée `data_dir/photos/`.
    pub fn open(data_dir: PathBuf, opts: Options) -> Result<Self, Box<dyn std::error::Error>> {
        let photos = data_dir.join("photos");
        std::fs::create_dir_all(&photos).map_err(|e| {
            format!(
                "impossible de créer {} ({e}) : le dossier de données doit être accessible en écriture \
                 (en Docker, l'image tourne avec l'utilisateur 65532)",
                photos.display()
            )
        })?;
        let conn = db::open(&data_dir.join("cave.db"))?;
        Ok(Self {
            db: Mutex::new(conn),
            data_dir,
            ai: opts.ai,
            ai_error: opts.ai_error,
            ai_lock: tokio::sync::Mutex::new(()),
            auth: opts.auth,
            secure_cookie: opts.secure_cookie,
            stats_token: opts.stats_token,
            lang: opts.lang,
            throttle: Throttle::default(),
        })
    }

    /// Sauvegarde du jour si elle n'existe pas encore (appel bloquant).
    pub fn backup(&self) -> Result<Option<PathBuf>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "verrou de la base empoisonné")?;
        Ok(crate::backup::run(&conn, &self.data_dir, &db::today())?)
    }

    fn photos_dir(&self) -> PathBuf {
        self.data_dir.join("photos")
    }
}

pub fn router(state: AppState) -> Router {
    router_shared(Arc::new(state))
}

/// Comme `router`, quand l'état sert aussi ailleurs (sauvegardes).
pub fn router_shared(state: Arc<AppState>) -> Router {
    Router::new().fallback(handle).with_state(state)
}

type Shared = Arc<AppState>;

async fn handle(State(st): State<Shared>, req: Request) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    if path == "/api/auth" || path.starts_with("/api/auth/") || path == "/api/users" || path.starts_with("/api/users/")
    {
        return auth_route(&st, req).await.unwrap_or_else(IntoResponse::into_response);
    }
    // Le front (fichiers statiques) reste public pour afficher l'écran de connexion ; données et photos non.
    let stats_by_token = path == "/api/stats" && stats_token_ok(&st, &req);
    if !stats_by_token && (path.starts_with("/api/") || path.starts_with("/photos/")) {
        match current_user(&st, req.headers()).await {
            Ok(Some(_)) => {}
            Ok(None) => return ApiError::Unauthorized.into_response(),
            Err(e) => return e.into_response(),
        }
    }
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
            v["ai_error"] = st.ai_error.clone().map_or(Value::Null, Value::String);
            return Ok(json_response(StatusCode::OK, &v));
        }
        "/api/stats" => {
            return with_tx(st, db::stats).await.map(|v| json_response(StatusCode::OK, &v));
        }
        "/healthz" => {
            return with_tx(st, |c| Ok(c.query_row("SELECT 1", [], |_| Ok(()))?))
                .await
                .map(|()| json_response(StatusCode::OK, &json!({"ok": true, "version": web_version()})));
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

    let photos_dir = st.photos_dir();
    let found = with_tx(&st, {
        let method = m.to_owned();
        let seg: Vec<String> = seg.iter().map(|s| (*s).to_owned()).collect();
        move |c| {
            let seg: Vec<&str> = seg.iter().map(String::as_str).collect();
            Ok(match (method.as_str(), seg.as_slice()) {
                ("POST", ["wines"]) => Some(db::insert_wine(c, &body)?),
                ("POST", ["import", "wines"]) => match get(&body, "wines").as_array() {
                    Some(rows) => Some(crate::import::import_wines(c, rows)?),
                    None => return Err(ApiError::bad("liste « wines » attendue")),
                },
                ("POST", ["import", "apogee"]) => Some(crate::import::import_native(c, &body, |name| {
                    photos::photo_path(&photos_dir, name).is_some_and(|p| p.is_file())
                })?),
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
            prompt: ai::label_prompt(db::current_year(), lang(st, body)),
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
    let prompt = ai::pairing_prompt(&dish, db::current_year(), &wines, lang(st, body));
    let text = run_ai(st, AiRequest { prompt, image: None }).await?;
    let ids: Vec<i64> = wines.iter().map(|w| w.id).collect();
    Ok(Value::Object(ai::finish_pairing(ai::extract_json(&text)?, &ids)))
}

// ---------- Authentification ----------

fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(auth::token_from_cookie)
        .map(str::to_owned)
}

/// Utilisateur de la requête selon le mode d'authentification, `None` si non connecté.
async fn current_user(st: &Shared, headers: &HeaderMap) -> Result<Option<User>, ApiError> {
    match &st.auth {
        AuthMode::None => Ok(Some(User {
            id: None,
            username: String::new(),
            is_admin: false,
        })),
        AuthMode::Proxy { header } => Ok(headers
            .get(header.as_str())
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|name| User {
                id: None,
                username: name.to_owned(),
                is_admin: false,
            })),
        AuthMode::Local => match session_token(headers) {
            Some(token) => with_tx(st, move |c| auth::session_user(c, &token)).await,
            None => Ok(None),
        },
    }
}

/// `Authorization: Bearer <jeton>` ou `?token=<jeton>`, comparé en temps constant.
fn stats_token_ok(st: &AppState, req: &Request) -> bool {
    let Some(expected) = st.stats_token.as_deref() else {
        return false;
    };
    let bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let query = req
        .uri()
        .query()
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")));
    let eq = |given: &str| {
        given.len() == expected.len()
            && given
                .bytes()
                .zip(expected.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
    };
    bearer.is_some_and(eq) || query.is_some_and(eq)
}

fn mode_name(mode: &AuthMode) -> &'static str {
    match mode {
        AuthMode::Local => "local",
        AuthMode::None => "none",
        AuthMode::Proxy { .. } => "proxy",
    }
}

fn with_cookie(body: &Value, cookie: String) -> Response {
    let mut resp = json_response(StatusCode::OK, body);
    if let Ok(v) = header::HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, v);
    }
    resp
}

async fn hash(password: String) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || auth::hash_password(&password))
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?
}

/// Empreinte factice : un nom inconnu coûte autant de calcul qu'un mauvais mot de passe.
static DUMMY_HASH: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| auth::hash_password("apogee-dummy-password").unwrap_or_default());

async fn verify(password: String, hash: Option<String>) -> Result<bool, ApiError> {
    tokio::task::spawn_blocking(move || {
        let ok = auth::verify_password(&password, hash.as_deref().unwrap_or(&DUMMY_HASH));
        ok && hash.is_some()
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))
}

/// Ouvre une session et renvoie la réponse qui pose le cookie.
async fn open_session(st: &Shared, user: User) -> Result<Response, ApiError> {
    let token = auth::new_token()?;
    let user_id = user
        .id
        .ok_or_else(|| ApiError::Internal("utilisateur sans id".into()))?;
    let t = token.clone();
    with_tx(st, move |c| auth::create_session(c, user_id, &t)).await?;
    Ok(with_cookie(
        &json!({"user": user.json()}),
        auth::set_cookie(&token, st.secure_cookie),
    ))
}

async fn auth_route(st: &Shared, req: Request) -> Result<Response, ApiError> {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let headers = req.headers().clone();
    let body = match method {
        Method::POST | Method::PUT | Method::DELETE => read_body(req, &method).await?,
        _ => Map::new(),
    };
    let ok = |v: Value| Ok(json_response(StatusCode::OK, &v));
    let local = st.auth == AuthMode::Local;
    let me = current_user(st, &headers).await?;

    match (method.as_str(), path.as_str()) {
        ("GET", "/api/auth") => {
            let setup = local && with_tx(st, auth::user_count).await? == 0;
            ok(json!({"mode": mode_name(&st.auth), "setup": setup, "user": me.map(|u| u.json()), "lang": st.lang}))
        }
        ("POST", "/api/auth/setup") if local => {
            let username = auth::clean_username(get(&body, "username"))?;
            let hashed = hash(auth::clean_password(get(&body, "password"))?).await?;
            let user = with_tx(st, move |c| {
                if auth::user_count(c)? > 0 {
                    return Err(ApiError::bad("le compte administrateur existe déjà"));
                }
                auth::create_user(c, &username, &hashed, true)
            })
            .await?;
            open_session(st, user).await
        }
        ("POST", "/api/auth/login") if local => {
            let username = get(&body, "username").as_str().unwrap_or_default().trim().to_owned();
            let password = get(&body, "password").as_str().unwrap_or_default().to_owned();
            st.throttle.check(&username)?;
            let name = username.clone();
            let found = with_tx(st, move |c| auth::find_for_login(c, &name)).await?;
            let (user, stored) = match found {
                Some((u, h)) => (Some(u), Some(h)),
                None => (None, None),
            };
            let valid = verify(password, stored).await?;
            st.throttle.record(&username, valid);
            match user.filter(|_| valid) {
                Some(user) => open_session(st, user).await,
                None => Err(ApiError::bad("nom d'utilisateur ou mot de passe incorrect")),
            }
        }
        ("POST", "/api/auth/logout") => {
            if let Some(token) = session_token(&headers) {
                with_tx(st, move |c| auth::delete_session(c, &token)).await?;
            }
            Ok(with_cookie(&json!({"ok": true}), auth::clear_cookie(st.secure_cookie)))
        }
        ("POST", "/api/auth/password") if local => {
            let user_id = me.and_then(|u| u.id).ok_or(ApiError::Unauthorized)?;
            let current = get(&body, "current").as_str().unwrap_or_default().to_owned();
            let new_hash = hash(auth::clean_password(get(&body, "new"))?).await?;
            let stored = with_tx(st, move |c| auth::password_hash_of(c, user_id)).await?;
            if !verify(current, stored).await? {
                return Err(ApiError::bad("mot de passe actuel incorrect"));
            }
            let token = session_token(&headers).unwrap_or_default();
            with_tx(st, move |c| {
                auth::set_password(c, user_id, &new_hash)?;
                auth::delete_other_sessions(c, user_id, &token)
            })
            .await?;
            ok(json!({"ok": true}))
        }
        (m, p) if local && (p == "/api/users" || p.starts_with("/api/users/")) => {
            let admin = me.ok_or(ApiError::Unauthorized)?;
            if !admin.is_admin {
                return Err(ApiError::Forbidden);
            }
            match (m, p.strip_prefix("/api/users").unwrap_or_default()) {
                ("GET", "") => ok(with_tx(st, auth::list_users).await?),
                ("POST", "") => {
                    let username = auth::clean_username(get(&body, "username"))?;
                    let hashed = hash(auth::clean_password(get(&body, "password"))?).await?;
                    let is_admin = crate::compat::truthy(get(&body, "is_admin"));
                    let user = with_tx(st, move |c| auth::create_user(c, &username, &hashed, is_admin)).await?;
                    ok(user.json())
                }
                ("DELETE", rest) => {
                    let target = rest.strip_prefix('/').and_then(id).ok_or(ApiError::NotFound)?;
                    if admin.id == Some(target) {
                        return Err(ApiError::bad("impossible de supprimer son propre compte"));
                    }
                    if !with_tx(st, move |c| auth::delete_user(c, target)).await? {
                        return Err(ApiError::NotFound);
                    }
                    ok(json!({"ok": true}))
                }
                _ => Err(ApiError::NotFound),
            }
        }
        _ => Err(ApiError::NotFound),
    }
}

/// Langue demandée par le front (`lang`), sinon celle du serveur.
fn lang<'a>(st: &'a AppState, body: &'a Map<String, Value>) -> &'a str {
    match get(body, "lang").as_str() {
        Some(l @ ("fr" | "en")) => l,
        _ => &st.lang,
    }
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
