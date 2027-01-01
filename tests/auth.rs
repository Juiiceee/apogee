//! Authentication: local accounts, sessions, admin rights, `none` and `proxy` modes.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use kve::api::{self, AppState, Options};
use kve::auth::AuthMode;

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
    app_at(mode, None)
}

fn app_at(mode: AuthMode, base_url: Option<&str>) -> App {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = AppState::open(
        dir.path().to_path_buf(),
        Options {
            auth: mode,
            base_url: base_url.map(str::to_owned),
            ..Options::default()
        },
    )
    .expect("open");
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
            .oneshot(req.body(body).expect("request"))
            .await
            .expect("response");
        let status = resp.status();
        let cookie = resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = resp.into_body().collect().await.expect("body").to_bytes();
        Resp {
            status,
            cookie,
            json: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// Request with session cookie `c` (value `apogee_session=…`).
    async fn as_user(&self, c: &str, method: &str, path: &str, body: Option<Value>) -> Resp {
        self.call(method, path, body, &[("cookie", c)]).await
    }
}

/// `apogee_session=…` extracted from a `Set-Cookie`.
fn session(r: &Resp) -> String {
    r.cookie
        .as_deref()
        .and_then(|c| c.split(';').next())
        .expect("session cookie")
        .to_owned()
}

#[tokio::test]
async fn first_launch_setup_then_login() {
    let a = app(AuthMode::Local);
    // Before any account: only the setup screen is reachable.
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
    assert_eq!(
        r.json["user"],
        json!({"id": 1, "username": "Lou", "is_admin": true, "avatar": null})
    );
    let cookie_header = r.cookie.clone().unwrap_or_default();
    assert!(cookie_header.contains("HttpOnly") && cookie_header.contains("SameSite=Lax"));
    let lou = session(&r);

    // Setup cannot be used a second time.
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

    // Wrong password, unknown name, then sign-in (case-insensitive name).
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

    // Sign-out: that session stops working, the other one still works.
    let r = a.as_user(&second, "POST", "/api/auth/logout", Some(json!({}))).await;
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
    // Even the right password is refused while locked.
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
async fn oversized_login_is_refused_like_a_wrong_password() {
    let a = app(AuthMode::Local);
    a.call(
        "POST",
        "/api/auth/setup",
        Some(json!({"username": "lou", "password": "motdepasse"})),
        &[],
    )
    .await;
    for body in [
        json!({"username": "x".repeat(10_000), "password": "motdepasse"}),
        json!({"username": "lou", "password": "x".repeat(100_000)}),
    ] {
        let r = a.call("POST", "/api/auth/login", Some(body), &[]).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
    // Refused before counting as a failure: the real account is not locked by them.
    let r = a
        .call(
            "POST",
            "/api/auth/login",
            Some(json!({"username": "lou", "password": "motdepasse"})),
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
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
    assert_eq!(
        r.json,
        json!({"id": 2, "username": "Sam", "is_admin": false, "avatar": null})
    );
    let r = a
        .as_user(
            &admin,
            "POST",
            "/api/users",
            Some(json!({"username": "sam", "password": "secret123"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // Sam shares the same cellar but does not manage accounts.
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

    // Sam changes their password: their other sessions are closed.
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

    // Deletion: impossible on oneself; deleted Sam loses their session.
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
    assert_eq!(
        users,
        json!([{"id": 1, "username": "lou", "is_admin": true, "avatar": null}])
    );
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
        router: api::router(AppState::open(dir.path().to_path_buf(), opts).expect("open")),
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
    // The token only opens /api/stats.
    let r = a
        .call("GET", "/api/state", None, &[("authorization", "Bearer jeton-secret")])
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn account_photo_is_set_shown_and_removed() {
    let a = app(AuthMode::Local);
    let lou = session(
        &a.call(
            "POST",
            "/api/auth/setup",
            Some(json!({"username": "lou", "password": "motdepasse"})),
            &[],
        )
        .await,
    );
    let put = |photo: Value| a.as_user(&lou, "PUT", "/api/auth/avatar", Some(json!({ "photo": photo })));

    // Only a photo that was uploaded is accepted.
    let r = put(json!("0123456789abcdef0123456789abcdef.jpg")).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(put(json!("../cave.db")).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(put(json!(3)).await.status, StatusCode::BAD_REQUEST);

    let up = a
        .as_user(&lou, "POST", "/api/photo", Some(json!({"data": "/9j/4AAQ"})))
        .await;
    let photo = up.json["photo"].as_str().expect("photo name").to_owned();
    let r = put(json!(photo)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["avatar"], json!(photo));
    // The session and the members list carry it.
    let me = a.as_user(&lou, "GET", "/api/auth", None).await;
    assert_eq!(me.json["user"]["avatar"], json!(photo));
    let users = a.as_user(&lou, "GET", "/api/users", None).await;
    assert_eq!(users.json[0]["avatar"], json!(photo));

    let r = put(Value::Null).await;
    assert_eq!(r.json["avatar"], Value::Null);
    // Signed out: refused.
    let r = a
        .call("PUT", "/api/auth/avatar", Some(json!({"photo": null})), &[])
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn attempts_sent_together_are_all_counted() {
    let a = app(AuthMode::Local);
    let body = json!({"username": "lou", "password": "motdepasse"});
    a.call("POST", "/api/auth/setup", Some(body), &[]).await;
    let wrong = || {
        a.call(
            "POST",
            "/api/auth/login",
            Some(json!({"username": "lou", "password": "mauvais!"})),
            &[],
        )
    };
    let r = tokio::join!(wrong(), wrong(), wrong(), wrong(), wrong(), wrong(), wrong(), wrong());
    let all = [r.0, r.1, r.2, r.3, r.4, r.5, r.6, r.7];
    let refused = all.iter().filter(|r| r.status == StatusCode::TOO_MANY_REQUESTS).count();
    assert_eq!(refused, 3);
}

#[tokio::test]
async fn sign_in_routes_refuse_large_bodies() {
    let a = app(AuthMode::Local);
    let r = a
        .call("POST", "/api/auth/login", Some(json!({"x": vec![0; 20_000]})), &[])
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.json["error"], "requête trop grosse");
}

#[tokio::test]
async fn changes_need_a_json_content_type() {
    let a = app(AuthMode::None);
    let send = |ct: Option<&'static str>, body: &'static str| {
        let mut req = Request::builder().method("POST").uri("/api/wines");
        if let Some(ct) = ct {
            req = req.header(header::CONTENT_TYPE, ct);
        }
        a.router.clone().oneshot(req.body(Body::from(body)).expect("request"))
    };
    let wine = r#"{"producer": "P"}"#;
    // What a form or a script on another website can send without the browser asking first.
    for ct in [None, Some("text/plain"), Some("application/x-www-form-urlencoded")] {
        assert_eq!(
            send(ct, wine).await.expect("response").status(),
            StatusCode::BAD_REQUEST
        );
    }
    let ok = send(Some("application/json; charset=utf-8"), wine)
        .await
        .expect("response");
    assert_eq!(ok.status(), StatusCode::OK);
}

#[tokio::test]
async fn account_routes_need_a_json_content_type() {
    let a = app(AuthMode::Local);
    for path in [
        "/api/auth/setup",
        "/api/auth/login",
        "/api/auth/logout",
        "/api/auth/password",
        "/api/users",
    ] {
        for ct in [None, Some("text/plain"), Some("application/x-www-form-urlencoded")] {
            let mut req = Request::builder().method("POST").uri(path);
            if let Some(ct) = ct {
                req = req.header(header::CONTENT_TYPE, ct);
            }
            let body = Body::from(r#"{"username": "test", "password": "motdepasse-test"}"#);
            let r = a.router.clone().oneshot(req.body(body).expect("request")).await;
            assert_eq!(r.expect("response").status(), StatusCode::BAD_REQUEST, "{path} {ct:?}");
        }
    }
    // Nothing was created: the first account can still be.
    assert_eq!(a.call("GET", "/api/auth", None, &[]).await.json["setup"], true);
}

#[tokio::test]
async fn only_admins_set_up_the_ai() {
    let a = app(AuthMode::Local);
    let account = json!({"username": "lou", "password": "motdepasse"});
    let lou = session(&a.call("POST", "/api/auth/setup", Some(account), &[]).await);
    let ana = json!({"username": "ana", "password": "motdepasse"});
    a.as_user(&lou, "POST", "/api/users", Some(ana.clone())).await;
    let ana = session(&a.call("POST", "/api/auth/login", Some(ana), &[]).await);
    let none = || Some(json!({"provider": "none"}));
    for (method, path, body) in [
        ("GET", "/api/ai/settings", None),
        ("PUT", "/api/ai/settings", none()),
        ("POST", "/api/ai/settings/test", none()),
    ] {
        let r = a.call(method, path, body.clone(), &[]).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{method} {path}");
        let r = a.as_user(&ana, method, path, body).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    let r = a.as_user(&lou, "PUT", "/api/ai/settings", none()).await;
    assert_eq!(r.status, StatusCode::OK);
}

/// Without a login, a website whose name suddenly points to Kve (DNS rebinding) must not reach the cellar.
#[tokio::test]
async fn without_login_unknown_host_names_are_refused() {
    let a = app_at(AuthMode::None, Some("https://cave.example.org"));
    for (host, expected) in [
        ("192.168.1.20:8096", StatusCode::OK),
        ("[fd7a::1]:8096", StatusCode::OK),
        ("localhost:8096", StatusCode::OK),
        ("nas:8096", StatusCode::OK),
        ("nas.local:8096", StatusCode::OK),
        ("nas.tail1234.ts.net", StatusCode::OK),
        ("CAVE.example.org", StatusCode::OK),
        ("evil.example:8096", StatusCode::FORBIDDEN),
        ("cave.example.org.evil.example", StatusCode::FORBIDDEN),
        ("192.168.1.20.evil.example", StatusCode::FORBIDDEN),
        ("evil.example.", StatusCode::FORBIDDEN),
        ("", StatusCode::FORBIDDEN),
    ] {
        for path in ["/api/state", "/api/auth", "/api/ai/settings"] {
            let r = a.call("GET", path, None, &[("host", host)]).await;
            assert_eq!(r.status, expected, "{host} {path}");
        }
    }
    let photo = "/photos/0123456789abcdef0123456789abcdef.jpg";
    let r = a.call("GET", photo, None, &[("host", "evil.example")]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // With accounts, the session cookie already protects: any name works, as before.
    let a = app(AuthMode::Local);
    let r = a.call("GET", "/api/auth", None, &[("host", "cave.example.org")]).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn password_change_is_throttled() {
    let a = app(AuthMode::Local);
    let account = json!({"username": "lou", "password": "motdepasse"});
    let me = session(&a.call("POST", "/api/auth/setup", Some(account.clone()), &[]).await);
    let change = |current: &str| Some(json!({"current": current, "new": "nouveau-mdp"}));
    for _ in 0..5 {
        let r = a.as_user(&me, "POST", "/api/auth/password", change("mauvais!")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
    // Even the right password is refused while locked.
    let r = a.as_user(&me, "POST", "/api/auth/password", change("motdepasse")).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // Signing in is counted apart: a stolen session cannot lock the owner out.
    let r = a.call("POST", "/api/auth/login", Some(account), &[]).await;
    assert_eq!(r.status, StatusCode::OK);
}
