//! Authentification : comptes locaux, sessions, droits admin, modes `none` et `proxy`.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use apogee::api::{self, AppState, Options};
use apogee::auth::AuthMode;

struct App {
    router: Router,
    _dir: tempfile::TempDir,
}

struct Resp {
    status: StatusCode,
    cookie: Option<String>,
    json: Value,
}

fn app(mode: AuthMode) -> App {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = AppState::open(
        dir.path().to_path_buf(),
        Options {
            auth: mode,
            ..Options::default()
        },
    )
    .expect("ouverture");
    App {
        router: api::router(state),
        _dir: dir,
    }
}

impl App {
    async fn call(&self, method: &str, path: &str, body: Option<Value>, headers: &[(&str, &str)]) -> Resp {
        let mut req = Request::builder().method(method).uri(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let resp = self
            .router
            .clone()
            .oneshot(req.body(body).expect("requête"))
            .await
            .expect("réponse");
        let status = resp.status();
        let cookie = resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = resp.into_body().collect().await.expect("corps").to_bytes();
        Resp {
            status,
            cookie,
            json: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// Requête avec le cookie de session `c` (valeur `apogee_session=…`).
    async fn as_user(&self, c: &str, method: &str, path: &str, body: Option<Value>) -> Resp {
        self.call(method, path, body, &[("cookie", c)]).await
    }
}

/// `apogee_session=…` extrait d'un `Set-Cookie`.
fn session(r: &Resp) -> String {
    r.cookie
        .as_deref()
        .and_then(|c| c.split(';').next())
        .expect("cookie de session")
        .to_owned()
}

#[tokio::test]
async fn first_launch_setup_then_login() {
    let a = app(AuthMode::Local);
    // Avant tout compte : seul l'écran de création est accessible.
    let r = a.call("GET", "/api/auth", None, &[]).await;
    assert_eq!(
        r.json,
        json!({"mode": "local", "setup": true, "user": null, "lang": "fr"})
    );
    assert_eq!(
        a.call("GET", "/api/state", None, &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(a.call("GET", "/", None, &[]).await.status, StatusCode::OK);
    assert_eq!(a.call("GET", "/healthz", None, &[]).await.status, StatusCode::OK);

    let r = a
        .call(
            "POST",
            "/api/auth/setup",
            Some(json!({"username": "Lou", "password": "court"})),
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = a
        .call(
            "POST",
            "/api/auth/setup",
            Some(json!({"username": " Lou ", "password": "motdepasse"})),
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["user"], json!({"id": 1, "username": "Lou", "is_admin": true}));
    let cookie_header = r.cookie.clone().unwrap_or_default();
    assert!(cookie_header.contains("HttpOnly") && cookie_header.contains("SameSite=Lax"));
    let lou = session(&r);

    // Le setup ne peut plus servir une deuxième fois.
    let r = a
        .call(
            "POST",
            "/api/auth/setup",
            Some(json!({"username": "Pirate", "password": "motdepasse"})),
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    assert_eq!(a.as_user(&lou, "GET", "/api/state", None).await.status, StatusCode::OK);
    let r = a.as_user(&lou, "GET", "/api/auth", None).await;
    assert_eq!(r.json["setup"], json!(false));
    assert_eq!(r.json["user"]["username"], json!("Lou"));

    // Mauvais mot de passe, nom inconnu, puis connexion (nom insensible à la casse).
    let bad = a
        .call(
            "POST",
            "/api/auth/login",
            Some(json!({"username": "lou", "password": "mauvais!"})),
            &[],
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let unknown = a
        .call(
            "POST",
            "/api/auth/login",
            Some(json!({"username": "x", "password": "motdepasse"})),
            &[],
        )
        .await;
    assert_eq!(unknown.json, bad.json);
    let r = a
        .call(
            "POST",
            "/api/auth/login",
            Some(json!({"username": "LOU", "password": "motdepasse"})),
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let second = session(&r);

    // Déconnexion : la session ne marche plus, l'autre si.
    let r = a.as_user(&second, "POST", "/api/auth/logout", None).await;
    assert!(r.cookie.unwrap_or_default().contains("Max-Age=0"));
    assert_eq!(
        a.as_user(&second, "GET", "/api/state", None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(a.as_user(&lou, "GET", "/api/state", None).await.status, StatusCode::OK);
    assert_eq!(
        a.as_user("apogee_session=faux", "GET", "/api/state", None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn login_is_throttled() {
    let a = app(AuthMode::Local);
    a.call(
        "POST",
        "/api/auth/setup",
        Some(json!({"username": "lou", "password": "motdepasse"})),
        &[],
    )
    .await;
    for _ in 0..5 {
        let r = a
            .call(
                "POST",
                "/api/auth/login",
                Some(json!({"username": "lou", "password": "mauvais!"})),
                &[],
            )
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
    // Même le bon mot de passe est refusé pendant le blocage.
    let r = a
        .call(
            "POST",
            "/api/auth/login",
            Some(json!({"username": "lou", "password": "motdepasse"})),
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn admin_manages_household_users() {
    let a = app(AuthMode::Local);
    let admin = session(
        &a.call(
            "POST",
            "/api/auth/setup",
            Some(json!({"username": "lou", "password": "motdepasse"})),
            &[],
        )
        .await,
    );
    let r = a
        .as_user(
            &admin,
            "POST",
            "/api/users",
            Some(json!({"username": "Sam", "password": "secret123"})),
        )
        .await;
    assert_eq!(r.json, json!({"id": 2, "username": "Sam", "is_admin": false}));
    let r = a
        .as_user(
            &admin,
            "POST",
            "/api/users",
            Some(json!({"username": "sam", "password": "secret123"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // Sam partage la même cave mais ne gère pas les comptes.
    let sam = session(
        &a.call(
            "POST",
            "/api/auth/login",
            Some(json!({"username": "sam", "password": "secret123"})),
            &[],
        )
        .await,
    );
    a.as_user(
        &sam,
        "POST",
        "/api/wines",
        Some(json!({"name": "Cuvée", "color": "red"})),
    )
    .await;
    let wines = a.as_user(&admin, "GET", "/api/state", None).await.json["wines"].clone();
    assert_eq!(wines.as_array().map(Vec::len), Some(1));
    assert_eq!(
        a.as_user(&sam, "GET", "/api/users", None).await.status,
        StatusCode::FORBIDDEN
    );

    // Changement de mot de passe de Sam : ses autres sessions sont fermées.
    let other = session(
        &a.call(
            "POST",
            "/api/auth/login",
            Some(json!({"username": "sam", "password": "secret123"})),
            &[],
        )
        .await,
    );
    let r = a
        .as_user(
            &sam,
            "POST",
            "/api/auth/password",
            Some(json!({"current": "faux", "new": "nouveau123"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = a
        .as_user(
            &sam,
            "POST",
            "/api/auth/password",
            Some(json!({"current": "secret123", "new": "nouveau123"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(a.as_user(&sam, "GET", "/api/state", None).await.status, StatusCode::OK);
    assert_eq!(
        a.as_user(&other, "GET", "/api/state", None).await.status,
        StatusCode::UNAUTHORIZED
    );

    // Suppression : impossible sur soi-même ; Sam supprimé perd sa session.
    assert_eq!(
        a.as_user(&admin, "DELETE", "/api/users/1", None).await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        a.as_user(&admin, "DELETE", "/api/users/2", None).await.status,
        StatusCode::OK
    );
    assert_eq!(
        a.as_user(&sam, "GET", "/api/state", None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let users = a.as_user(&admin, "GET", "/api/users", None).await.json;
    assert_eq!(users, json!([{"id": 1, "username": "lou", "is_admin": true}]));
}

#[tokio::test]
async fn photos_require_login() {
    let a = app(AuthMode::Local);
    let r = a
        .call("GET", "/photos/0123456789abcdef0123456789abcdef.jpg", None, &[])
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mode_none_and_proxy() {
    let a = app(AuthMode::None);
    assert_eq!(a.call("GET", "/api/state", None, &[]).await.status, StatusCode::OK);
    let r = a.call("GET", "/api/auth", None, &[]).await;
    assert_eq!(r.json["mode"], json!("none"));
    assert_eq!(r.json["setup"], json!(false));
    assert_eq!(
        a.call("POST", "/api/auth/login", Some(json!({})), &[]).await.status,
        StatusCode::NOT_FOUND
    );

    let p = app(AuthMode::Proxy {
        header: "Remote-User".into(),
    });
    assert_eq!(
        p.call("GET", "/api/state", None, &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    let r = p.call("GET", "/api/state", None, &[("remote-user", "lou")]).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = p.call("GET", "/api/auth", None, &[("remote-user", "lou")]).await;
    assert_eq!(r.json["user"]["username"], json!("lou"));
}

#[tokio::test]
async fn stats_token_for_widget() {
    let dir = tempfile::tempdir().expect("tempdir");
    let opts = Options {
        stats_token: Some("jeton-secret".into()),
        ..Options::default()
    };
    let a = App {
        router: api::router(AppState::open(dir.path().to_path_buf(), opts).expect("ouverture")),
        _dir: dir,
    };
    assert_eq!(
        a.call("GET", "/api/stats", None, &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    let r = a
        .call("GET", "/api/stats", None, &[("authorization", "Bearer jeton-secret")])
        .await;
    assert_eq!((r.status, r.json["bottles"].clone()), (StatusCode::OK, json!(0)));
    assert_eq!(
        a.call("GET", "/api/stats?token=jeton-secret", None, &[]).await.status,
        StatusCode::OK
    );
    assert_eq!(
        a.call("GET", "/api/stats?token=faux", None, &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Le jeton n'ouvre que /api/stats.
    let r = a
        .call("GET", "/api/state", None, &[("authorization", "Bearer jeton-secret")])
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}
