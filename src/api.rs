//! HTTP server: same routes, same JSON and same status codes as the Python version.
//!
//! Routing is done by hand (like Python's `dispatch()`) to keep the same behaviour
//! on edge cases: an unknown route or a wrong method gives a JSON 404, never a 405.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rusqlite::Connection;
use serde_json::{Map, Value, json};

use crate::ai::{self, AiProvider, AiRequest};
use crate::ai_settings::{self, AiSettings};
use crate::auth::{self, AuthMode, Throttle, User};
use crate::compat::{get, strip_truncate};
use crate::db;
use crate::error::{ApiError, json_response};
use crate::photos;
use crate::prices::{self, Match, PriceError, Shop};
use crate::shopping;

/// Maximum request body size (base64 photo included).
pub const MAX_BODY: usize = 12_000_000;
/// Same for the sign-in and account routes, open to anyone: parsed JSON takes many times its size in memory.
const MAX_AUTH_BODY: usize = 16_384;
/// Passwords hashed or checked at once (about 19 MB of memory each); the other requests wait for their turn.
static HASHING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

#[derive(rust_embed::Embed)]
#[folder = "web/"]
struct Assets;

/// Fingerprint of the embedded front end: it changes as soon as a file in `web/` changes.
/// The front end compares it when it comes back to the foreground, to reload after an update.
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

/// Server settings (other than the data folder).
pub struct Options {
    /// `None`: AI disabled.
    pub ai: Option<Arc<dyn AiProvider>>,
    /// Why the AI is disabled although it was requested (shown in the settings).
    pub ai_error: Option<String>,
    /// The AI comes from the variables: read-only in the settings.
    pub ai_from_env: bool,
    /// What `ai` was built from.
    pub ai_settings: AiSettings,
    pub claude_bin: PathBuf,
    pub auth: AuthMode,
    /// `Secure` cookie (app served over HTTPS).
    pub secure_cookie: bool,
    /// Public address: without a login, the only domain name that opens Kve besides the local ones.
    pub base_url: Option<String>,
    /// Token that opens `/api/stats` without a session (homepage widget).
    pub stats_token: Option<String>,
    /// Default UI language (`fr` or `en`).
    pub lang: String,
    /// Where the current prices come from.
    pub shop_url: String,
    /// Where the exchange rates come from.
    pub rates_url: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ai: None,
            ai_error: None,
            ai_from_env: false,
            ai_settings: AiSettings::NONE,
            claude_bin: "claude".into(),
            auth: AuthMode::Local,
            secure_cookie: false,
            base_url: None,
            stats_token: None,
            lang: "fr".into(),
            shop_url: prices::SHOP_URL.into(),
            rates_url: prices::RATES_URL.into(),
        }
    }
}

struct CurrentAi {
    /// `None` when the AI is disabled.
    provider: Option<Arc<dyn AiProvider>>,
    error: Option<String>,
    settings: AiSettings,
}

pub struct AppState {
    db: Mutex<Connection>,
    data_dir: PathBuf,
    /// Replaced when the AI is changed in the settings.
    ai: RwLock<CurrentAi>,
    ai_from_env: bool,
    claude_bin: PathBuf,
    /// One AI call at a time.
    ai_lock: tokio::sync::Mutex<()>,
    auth: AuthMode,
    secure_cookie: bool,
    /// Host name of the public address.
    public_host: Option<String>,
    stats_token: Option<String>,
    lang: String,
    throttle: Throttle,
    /// Same for the current password asked to change it, by account.
    password_throttle: Throttle,
    shop: Shop,
    rates_url: String,
    /// The shop's product pages, and when they were listed.
    products: tokio::sync::Mutex<Option<(std::time::Instant, Vec<String>)>>,
    /// Something changed in the cellar: there may be a new wine to look up.
    changed: tokio::sync::Notify,
}

impl AppState {
    /// Opens (and migrates) `data_dir/cave.db`, creates `data_dir/photos/`.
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
            ai: RwLock::new(CurrentAi {
                provider: opts.ai,
                error: opts.ai_error,
                settings: opts.ai_settings,
            }),
            ai_from_env: opts.ai_from_env,
            claude_bin: opts.claude_bin,
            ai_lock: tokio::sync::Mutex::new(()),
            auth: opts.auth,
            secure_cookie: opts.secure_cookie,
            public_host: opts
                .base_url
                .and_then(|u| Some(u.parse::<Uri>().ok()?.host()?.to_lowercase())),
            stats_token: opts.stats_token,
            lang: opts.lang,
            throttle: Throttle::default(),
            password_throttle: Throttle::default(),
            shop: Shop::new(&opts.shop_url)?,
            rates_url: opts.rates_url,
            products: tokio::sync::Mutex::default(),
            changed: tokio::sync::Notify::new(),
        })
    }

    /// Today's backup if it does not exist yet (blocking call).
    pub fn backup(&self) -> Result<Option<PathBuf>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "verrou de la base empoisonné")?;
        Ok(crate::backup::run(&conn, &self.data_dir, &db::today())?)
    }

    /// Nothing panics while holding this lock; if it happened, the value would still be whole.
    fn current_ai(&self) -> std::sync::RwLockReadGuard<'_, CurrentAi> {
        self.ai.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn ai(&self) -> Option<Arc<dyn AiProvider>> {
        self.current_ai().provider.clone()
    }

    fn photos_dir(&self) -> PathBuf {
        self.data_dir.join("photos")
    }
}

pub fn router(state: AppState) -> Router {
    router_shared(Arc::new(state))
}

/// Like `router`, when the state is also used elsewhere (backups).
pub fn router_shared(state: Arc<AppState>) -> Router {
    Router::new().fallback(handle).with_state(state)
}

type Shared = Arc<AppState>;

/// Content-Security-Policy: everything comes from Kve itself. Inline `style` attributes stay allowed
/// (the front end sets colours with them); inline scripts, plugins and framing do not.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' blob: data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; \
object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// Security headers added to every response.
const SECURITY_HEADERS: [(header::HeaderName, &str); 5] = [
    (header::CONTENT_SECURITY_POLICY, CSP),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::X_FRAME_OPTIONS, "DENY"),
    (header::REFERRER_POLICY, "same-origin"),
    (
        header::HeaderName::from_static("permissions-policy"),
        "geolocation=(), microphone=(), payment=(), usb=()",
    ),
];

async fn handle(st: State<Shared>, req: Request) -> Response {
    let mut resp = route_request(st, req).await;
    let headers = resp.headers_mut();
    for (name, value) in SECURITY_HEADERS {
        headers.insert(name, header::HeaderValue::from_static(value));
    }
    resp
}

async fn route_request(State(st): State<Shared>, req: Request) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    if (path.starts_with("/api/") || path.starts_with("/photos/")) && !known_host(&st, &req) {
        return ApiError::UnknownHost.into_response();
    }
    // Another website can make the browser POST a form or plain text here, but not JSON (nor PUT or DELETE).
    // Checked before any route, the account ones included.
    if method == Method::POST && !is_json(req.headers()) {
        return ApiError::bad("« Content-Type: application/json » attendu").into_response();
    }
    if path == "/api/ai/settings" || path == "/api/ai/settings/test" {
        return ai_settings_route(&st, req)
            .await
            .unwrap_or_else(IntoResponse::into_response);
    }
    if path == "/api/auth" || path.starts_with("/api/auth/") || path == "/api/users" || path.starts_with("/api/users/")
    {
        return auth_route(&st, req).await.unwrap_or_else(IntoResponse::into_response);
    }
    // The front end (static files) stays public to show the sign-in screen; data and photos do not.
    let stats_by_token = path == "/api/stats" && stats_token_ok(&st, &req);
    if !stats_by_token && (path.starts_with("/api/") || path.starts_with("/photos/")) {
        match current_user(&st, req.headers()).await {
            Ok(Some(_)) => {}
            Ok(None) => return ApiError::Unauthorized.into_response(),
            Err(e) => return e.into_response(),
        }
    }
    let result = match method {
        Method::GET | Method::HEAD => {
            let inm = req.headers().get(header::IF_NONE_MATCH).cloned();
            get_route(&st, &path).await.map(|r| not_modified(r, inm.as_ref()))
        }
        Method::POST | Method::PUT | Method::DELETE => match read_body(req, &method, MAX_BODY).await {
            Ok(body) => api_route(st, &method, &path, body)
                .await
                .map(|v| json_response(StatusCode::OK, &v)),
            Err(e) => Err(e),
        },
        _ => return json_response(StatusCode::NOT_IMPLEMENTED, &json!({"error": "méthode non supportée"})),
    };
    result.unwrap_or_else(IntoResponse::into_response)
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim_start().to_ascii_lowercase().starts_with("application/json"))
}

/// JSON body (object). Empty → `{}`. Ignored for DELETE, as in Python.
async fn read_body(req: Request, method: &Method, max: usize) -> Result<Map<String, Value>, ApiError> {
    if *method == Method::DELETE {
        return Ok(Map::new());
    }
    let too_big = || ApiError::bad("requête trop grosse");
    let declared = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > max) {
        return Err(too_big());
    }
    let bytes = to_bytes(req.into_body(), max).await.map_err(|_| too_big())?;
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

/// "no-cache" makes the browser revalidate each time; the ETag (content hash) lets it do so with
/// a 304 instead of downloading the file again.
fn asset(name: &str, content_type: &str) -> Result<Response, ApiError> {
    let file = Assets::get(name).ok_or(ApiError::NotFound)?;
    let etag: String = file
        .metadata
        .sha256_hash()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut resp = file_response(file.data.into_owned(), content_type.to_owned(), "no-cache");
    if let Ok(v) = header::HeaderValue::from_str(&format!("\"{etag}\"")) {
        resp.headers_mut().insert(header::ETAG, v);
    }
    Ok(resp)
}

/// 304 Not Modified when the browser already holds this exact version (`If-None-Match` = our ETag).
fn not_modified(resp: Response, if_none_match: Option<&header::HeaderValue>) -> Response {
    let (Some(inm), Some(etag)) = (if_none_match, resp.headers().get(header::ETAG)) else {
        return resp;
    };
    let matches = inm.to_str().is_ok_and(|v| {
        v.split(',')
            .any(|t| t.trim() == "*" || t.trim().trim_start_matches("W/") == etag)
    });
    if !matches {
        return resp;
    }
    let mut out = StatusCode::NOT_MODIFIED.into_response();
    for k in [header::ETAG, header::CACHE_CONTROL] {
        if let Some(v) = resp.headers().get(&k) {
            out.headers_mut().insert(k, v.clone());
        }
    }
    out
}

/// Served static file name: `^[\w.-]+\.(css|js|svg|png|webmanifest|woff2)$`, returns its MIME type.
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
        "woff2" => "font/woff2",
        _ => return None,
    })
}

async fn get_route(st: &Shared, path: &str) -> Result<Response, ApiError> {
    match path {
        "/api/state" => {
            let mut v = with_tx(st, db::state).await?;
            // The front end hides the scan and « Tonight » when the AI is disabled.
            let ai = st.ai();
            v["ai"] = Value::Bool(ai.is_some());
            v["ai_from_env"] = st.ai_from_env.into();
            v["ai_error"] = st.current_ai().error.clone().map_or(Value::Null, Value::String);
            // « Nouveautés » needs a provider that can search the web.
            v["ai_web"] = Value::Bool(ai.as_ref().is_some_and(|a| a.web_search()));
            // Shown at the bottom of the settings.
            v["version"] = env!("CARGO_PKG_VERSION").into();
            return Ok(json_response(StatusCode::OK, &v));
        }
        "/api/export" => {
            return with_tx(st, db::export).await.map(|v| json_response(StatusCode::OK, &v));
        }
        // Rate from the reference currency to another; `null` if unknown or out of reach: the user types it.
        p if p.starts_with("/api/rate/") => {
            let to = p.trim_start_matches("/api/rate/");
            let (from, _) = with_tx(st, db::reference).await?;
            let rate = st.shop.rate(&st.rates_url, &from, to).await.unwrap_or_else(|e| {
                tracing::warn!("taux de change : {e}");
                None
            });
            return Ok(json_response(StatusCode::OK, &json!({"rate": rate})));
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
        // Fonts are not text, and their file name changes with their content: cached for a year.
        Some(t @ "font/woff2") => {
            let file = Assets::get(name).ok_or(ApiError::NotFound)?;
            Ok(file_response(
                file.data.into_owned(),
                t.to_owned(),
                "public, max-age=31536000, immutable",
            ))
        }
        // ⚠ `; charset=utf-8` added to every other type, PNG included, as in Python.
        Some(t) => asset(name, &format!("{t}; charset=utf-8")),
        None => Err(ApiError::NotFound),
    }
}

// ---------- POST / PUT / DELETE ----------

/// Runs `f` in a transaction (commit if Ok, rollback otherwise), off the async runtime.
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

/// `\d+` → id. A number too large matches no row: 404.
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

    // Routes without a database (handled first, as in Python).
    match (m, seg.as_slice()) {
        ("POST", ["photo"]) => {
            let raw = photos::decode_upload(&body)?;
            let name = photos::save(&st.photos_dir(), &raw).await?;
            return Ok(json!({"photo": name}));
        }
        ("POST", ["ai", "label"]) => return ai_label(&st, &body).await,
        ("POST", ["ai", "pairing"]) => return ai_pairing(&st, &body).await,
        ("POST", ["shopping"]) => return shopping_list(&st, &body).await,
        ("POST", ["shopping", i, "refill"]) => {
            return match id(i) {
                Some(i) => shopping_refill(&st, i, &body).await,
                None => Err(ApiError::NotFound),
            };
        }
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
                ("POST", ["tidy"]) => Some(db::tidy(c, &body)?),
                ("POST", ["places"]) => db::suggest_places(c, &body)?,
                ("PUT", ["settings"]) => Some(db::save_settings(c, &body)?),
                ("PUT", ["prices"]) => Some(db::save_prices_enabled(c, &body)?),
                ("PUT", ["taste"]) => Some(db::save_taste_prefs(c, &body)?),
                ("POST", ["stock"]) => Some(db::insert_stock_rule(c, &body)?),
                ("PUT", ["stock", i]) => match id(i) {
                    Some(i) => db::update_stock_rule(c, i, &body)?,
                    None => None,
                },
                ("DELETE", ["stock", i]) => match id(i) {
                    Some(i) => Some(db::delete_stock_rule(c, i)?),
                    None => None,
                },
                ("PUT", ["shopping", "items", i]) => match id(i) {
                    Some(i) => db::update_shopping_item(c, i, &body)?,
                    None => None,
                },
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
                ("PUT", ["wines", w, "suggestion"]) => match id(w) {
                    Some(w) => db::answer_suggestion(c, w, &body)?,
                    None => None,
                },
                ("DELETE", ["wines", w]) => match id(w) {
                    Some(w) => Some(db::delete_wine(c, w)?),
                    None => None,
                },
                ("POST", ["wines", w, "merge"]) => match id(w) {
                    Some(w) => db::merge_wines(c, w, &body)?,
                    None => None,
                },
                ("POST", ["wines", w, "bottles"]) => match id(w) {
                    Some(w) => {
                        db::add_bottles(c, w, db::quantity(&body)?, &db::places(&body)?, db::auto_place(&body))?;
                        Some(json!({"ok": true}))
                    }
                    None => None,
                },
                ("POST", ["wines", w, "tastings"]) => match id(w) {
                    Some(w) => db::taste_wine(c, w, &body)?,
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
                ("PUT", ["zones", z, "order"]) => match id(z) {
                    Some(z) => db::save_zone_order(c, z, &body)?,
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
    st.changed.notify_one();
    found.ok_or(ApiError::NotFound)
}

// ---------- AI settings ----------

/// `GET`/`PUT /api/ai/settings`, and `POST /api/ai/settings/test` which tries the settings sent without saving them.
/// For the admin; without Kve accounts, for whoever gets in.
async fn ai_settings_route(st: &Shared, req: Request) -> Result<Response, ApiError> {
    let method = req.method().clone();
    let test = req.uri().path().ends_with("/test");
    let me = current_user(st, req.headers()).await?.ok_or(ApiError::Unauthorized)?;
    if st.auth == AuthMode::Local && !me.is_admin {
        return Err(ApiError::Forbidden);
    }
    let ok = |v: Value| Ok(json_response(StatusCode::OK, &v));
    let public = || {
        let mut v = st.current_ai().settings.public();
        v["from_env"] = st.ai_from_env.into();
        v["claude"] = ai_settings::claude_installed(&st.claude_bin).into();
        v
    };
    if method == Method::GET && !test {
        return ok(public());
    }
    if method != (if test { Method::POST } else { Method::PUT }) {
        return Err(ApiError::NotFound);
    }
    if st.ai_from_env {
        return Err(ApiError::bad("l'IA est configurée par le serveur"));
    }
    let body = read_body(req, &method, MAX_AUTH_BODY).await?;
    let settings = AiSettings::from_body(&body, Some(&st.current_ai().settings))?;
    let provider = settings
        .build(&st.claude_bin, &st.data_dir)
        .map_err(ApiError::BadRequest)?;
    if test {
        let ai = provider.ok_or_else(|| ApiError::bad("fournisseur d'IA inconnu"))?;
        let req = AiRequest {
            prompt: "Réponds seulement : OK".into(),
            image: None,
            web_search: false,
        };
        ask_ai(st, ai.as_ref(), req).await?;
        return ok(json!({"ok": true}));
    }
    settings.save(&st.data_dir)?;
    *st.ai.write().unwrap_or_else(std::sync::PoisonError::into_inner) = CurrentAi {
        provider,
        error: None,
        settings,
    };
    ok(public())
}

// ---------- Shop prices ----------

#[derive(Debug, PartialEq)]
pub enum PriceStep {
    /// Nothing to look up for now.
    Idle,
    /// One wine done. `asked`: a page of the shop was opened.
    Done { asked: bool },
}

/// Looks up the price of the next wine that needs it.
pub async fn price_step(st: &Shared) -> Result<PriceStep, PriceError> {
    let failed = |e: ApiError| PriceError::Failed(e.to_string());
    let Some(next) = with_tx(st, db::next_to_price).await.map_err(failed)? else {
        return Ok(PriceStep::Idle);
    };
    let (url, sure) = match next.confirmed {
        Some(url) => (Some(url), true),
        None => {
            let mut products = st.products.lock().await;
            let max_age = std::time::Duration::from_secs(prices::EVERY_DAYS as u64 * 86_400);
            if products.as_ref().is_none_or(|(at, _)| at.elapsed() > max_age) {
                *products = Some((std::time::Instant::now(), st.shop.products().await?));
            }
            let list = products.as_ref().map_or(&[][..], |(_, list)| list);
            match prices::find(&next.wine, list, &next.refused) {
                Some(Match::Sure(u)) => (Some(u.to_owned()), true),
                Some(Match::Maybe(u)) => (Some(u.to_owned()), false),
                None => (None, false),
            }
        }
    };
    let offer = match &url {
        Some(u) => st.shop.offer(u).await?,
        None => None,
    };
    let asked = url.is_some();
    with_tx(st, move |c| {
        db::save_price(c, next.id, &next.wine, url.as_deref().zip(offer.as_ref()), sure)
    })
    .await
    .map_err(failed)?;
    Ok(PriceStep::Done { asked })
}

/// Keeps the prices up to date: as soon as a wine is added, then every week. Does nothing while the option is off.
pub async fn watch_prices(st: Shared) {
    const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);
    loop {
        match price_step(&st).await {
            Ok(PriceStep::Done { asked: true }) => tokio::time::sleep(prices::PAUSE).await,
            Ok(PriceStep::Done { asked: false }) => {}
            Ok(PriceStep::Idle) => {
                let _ = tokio::time::timeout(HOUR, st.changed.notified()).await;
            }
            Err(e) => {
                tracing::warn!("prix du marché : {e}");
                let refused = matches!(e, PriceError::Refused(_));
                tokio::time::sleep(if refused { 24 * HOUR } else { HOUR }).await;
            }
        }
    }
}

// ---------- AI ----------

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
            web_search: false,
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
    let text = run_ai(
        st,
        AiRequest {
            prompt,
            image: None,
            web_search: false,
        },
    )
    .await?;
    let ids: Vec<i64> = wines.iter().map(|w| w.id).collect();
    Ok(Value::Object(ai::finish_pairing(ai::extract_json(&text)?, &ids)))
}

/// `POST /api/shopping`: asks the AI for a list of wines to buy, stores it and returns its id.
async fn shopping_list(st: &Shared, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let mode = get(body, "mode")
        .as_str()
        .and_then(shopping::Mode::parse)
        .ok_or_else(|| ApiError::bad("mode invalide"))?;
    let distance = match get(body, "distance") {
        Value::Null => 2,
        v => crate::compat::py_int(v)?.clamp(1, 3),
    };
    let novelties = crate::compat::truthy(get(body, "novelties"));
    let ai = st
        .ai()
        .ok_or_else(|| ApiError::Unavailable("L'IA n'est pas configurée.".into()))?;
    if novelties && !ai.web_search() {
        return Err(ApiError::bad("les nouveautés demandent une IA avec recherche web"));
    }
    let ask = shopping::Ask {
        mode,
        distance,
        novelties,
        count: shopping::ITEMS,
    };
    let year = db::current_year();
    let ctx = with_tx(st, move |c| db::shopping_context(c, year)).await?;
    let prompt = shopping::prompt(&ask, &ctx, year, lang(st, body));
    let text = run_ai(
        st,
        AiRequest {
            prompt,
            image: None,
            web_search: novelties,
        },
    )
    .await?;
    let items = shopping::finish(&ai::extract_json(&text)?, mode, ask.count, &[])?;
    let model = ai.model();
    let id = with_tx(st, move |c| {
        db::insert_shopping_list(c, &ask, &ctx.profile, &model, &items)
    })
    .await?;
    Ok(json!({"ok": true, "id": id}))
}

/// `POST /api/shopping/:id/refill`: replaces the « not for me » proposals of a list, with the
/// same request. The rejected ones stay (struck out) so the next lists keep avoiding them.
async fn shopping_refill(st: &Shared, id: i64, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let ai = st
        .ai()
        .ok_or_else(|| ApiError::Unavailable("L'IA n'est pas configurée.".into()))?;
    let year = db::current_year();
    let (ask, ctx, taken) = with_tx(st, move |c| {
        let Some(ask) = db::shopping_list_ask(c, id)? else {
            return Ok(None);
        };
        Ok(Some((
            ask,
            db::shopping_context(c, year)?,
            db::shopping_list_keys(c, id)?,
        )))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    if ask.count == 0 {
        return Err(ApiError::bad("la liste est déjà complète"));
    }
    // Without web search now, a list made with novelties is completed without them.
    let ask = shopping::Ask {
        novelties: ask.novelties && ai.web_search(),
        ..ask
    };
    let prompt = shopping::prompt(&ask, &ctx, year, lang(st, body));
    let text = run_ai(
        st,
        AiRequest {
            prompt,
            image: None,
            web_search: ask.novelties,
        },
    )
    .await?;
    // The model may propose again a wine of the list (even a rejected one): it is skipped.
    let items = shopping::finish(&ai::extract_json(&text)?, ask.mode, ask.count, &taken)?;
    let added = items.len();
    with_tx(st, move |c| db::append_shopping_items(c, id, &items)).await?;
    Ok(json!({"ok": true, "added": added}))
}

// ---------- Authentication ----------

fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(auth::token_from_cookie)
        .map(str::to_owned)
}

/// Without a login, nothing but the address tells Kve from a website that makes its own name point here
/// (DNS rebinding): only IP addresses, local names and the public address are accepted.
fn known_host(st: &AppState, req: &Request) -> bool {
    if st.auth != AuthMode::None {
        return true;
    }
    let host = match (req.uri().host(), req.headers().get(header::HOST)) {
        (Some(h), _) => h,
        (None, Some(h)) => h.to_str().unwrap_or_default(),
        // Every browser sends it.
        (None, None) => return true,
    };
    // `[::1]:8096` or `name:8096`
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    let host = host.to_lowercase();
    const LOCAL: [&str; 8] = [
        ".localhost",
        ".local",
        ".lan",
        ".home",
        ".home.arpa",
        ".internal",
        ".localdomain",
        ".ts.net",
    ];
    host.parse::<std::net::IpAddr>().is_ok()
        || (!host.is_empty() && !host.contains('.'))
        || LOCAL.iter().any(|suffix| host.ends_with(suffix))
        || st.public_host.as_deref() == Some(&host)
}

/// The request's user according to the auth mode, `None` if not signed in.
async fn current_user(st: &Shared, headers: &HeaderMap) -> Result<Option<User>, ApiError> {
    match &st.auth {
        AuthMode::None => Ok(Some(User {
            id: None,
            username: String::new(),
            is_admin: false,
            avatar: None,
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
                avatar: None,
            })),
        AuthMode::Local => match session_token(headers) {
            Some(token) => with_tx(st, move |c| auth::session_user(c, &token)).await,
            None => Ok(None),
        },
    }
}

/// `Authorization: Bearer <token>` or `?token=<token>`, compared in constant time.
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

/// Runs `work` away from the async threads, once a `HASHING` slot is free. The slot is held until the work is over,
/// even if the client has gone meanwhile.
async fn hashing<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    let slot = HASHING.acquire().await.map_err(|e| ApiError::Internal(e.to_string()))?;
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        work()
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))
}

async fn hash(password: String) -> Result<String, ApiError> {
    hashing(move || auth::hash_password(&password)).await?
}

/// Dummy hash: an unknown user name costs as much computation as a wrong password.
static DUMMY_HASH: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| auth::hash_password("kve-dummy-password").unwrap_or_default());

async fn verify(password: String, hash: Option<String>) -> Result<bool, ApiError> {
    hashing(move || {
        let ok = auth::verify_password(&password, hash.as_deref().unwrap_or(&DUMMY_HASH));
        ok && hash.is_some()
    })
    .await
}

/// Opens a session and returns the response that sets the cookie.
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
        Method::POST | Method::PUT | Method::DELETE => read_body(req, &method, MAX_AUTH_BODY).await?,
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
            // No account can have a longer name or password: refused before being stored or hashed.
            if username.chars().count() > auth::MAX_USERNAME || password.len() > auth::MAX_PASSWORD {
                return Err(ApiError::bad("nom d'utilisateur ou mot de passe incorrect"));
            }
            st.throttle.attempt(&username)?;
            let name = username.clone();
            let found = with_tx(st, move |c| auth::find_for_login(c, &name)).await?;
            let (user, stored) = match found {
                Some((u, h)) => (Some(u), Some(h)),
                None => (None, None),
            };
            let valid = verify(password, stored).await?;
            if valid {
                st.throttle.forget(&username);
            }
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
            let new = auth::clean_password(get(&body, "new"))?;
            let account = user_id.to_string();
            st.password_throttle.attempt(&account)?;
            let new_hash = hash(new).await?;
            let stored = with_tx(st, move |c| auth::password_hash_of(c, user_id)).await?;
            if !verify(current, stored).await? {
                return Err(ApiError::bad("mot de passe actuel incorrect"));
            }
            st.password_throttle.forget(&account);
            let token = session_token(&headers).unwrap_or_default();
            with_tx(st, move |c| {
                auth::set_password(c, user_id, &new_hash)?;
                auth::delete_other_sessions(c, user_id, &token)
            })
            .await?;
            ok(json!({"ok": true}))
        }
        ("PUT", "/api/auth/avatar") if local => {
            let mut user = me.ok_or(ApiError::Unauthorized)?;
            let user_id = user.id.ok_or(ApiError::Unauthorized)?;
            // A photo already uploaded through POST /api/photo, or null to remove it.
            let avatar = match get(&body, "photo") {
                Value::Null => None,
                Value::String(name) => {
                    let path =
                        photos::photo_path(&st.photos_dir(), name).ok_or_else(|| ApiError::bad("photo inconnue"))?;
                    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
                        return Err(ApiError::bad("photo inconnue"));
                    }
                    Some(name.clone())
                }
                _ => return Err(ApiError::bad("photo inconnue")),
            };
            let name = avatar.clone();
            with_tx(st, move |c| auth::set_avatar(c, user_id, name.as_deref())).await?;
            user.avatar = avatar;
            ok(user.json())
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

/// Language requested by the front end (`lang`), else the server's.
fn lang<'a>(st: &'a AppState, body: &'a Map<String, Value>) -> &'a str {
    match get(body, "lang").as_str() {
        Some(l @ ("fr" | "en")) => l,
        _ => &st.lang,
    }
}

async fn run_ai(st: &Shared, req: AiRequest) -> Result<String, ApiError> {
    let ai = st
        .ai()
        .ok_or_else(|| ApiError::Unavailable("L'IA n'est pas configurée.".into()))?;
    ask_ai(st, ai.as_ref(), req).await
}

async fn ask_ai(st: &Shared, ai: &dyn AiProvider, req: AiRequest) -> Result<String, ApiError> {
    let _guard = st
        .ai_lock
        .try_lock()
        .map_err(|_| ApiError::TooManyRequests("Une demande à l'IA est déjà en cours.".into()))?;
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
