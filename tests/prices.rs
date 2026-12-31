//! Shop prices, against a fake shop on a local port.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use http_body_util::BodyExt;
use kve::api::{self, AppState, Options, PriceStep};
use kve::auth::AuthMode;
use kve::prices::PriceError;
use serde_json::{Value, json};
use tower::ServiceExt;

#[derive(Default)]
struct Fake {
    seen: Vec<String>,
    price: &'static str,
    refuse: bool,
}

struct App {
    state: Arc<AppState>,
    shop: Arc<Mutex<Fake>>,
    dir: tempfile::TempDir,
}

async fn app() -> App {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let shop = Arc::new(Mutex::new(Fake {
        price: "47.00",
        ..Fake::default()
    }));
    let (fake, url) = (shop.clone(), base.clone());
    let router = Router::new().fallback(move |uri: Uri| async move { answer(&fake, &url, uri.path()) });
    tokio::spawn(async move { axum::serve(listener, router).await });
    let dir = tempfile::tempdir().expect("tempdir");
    let opts = Options {
        auth: AuthMode::None,
        rates_url: format!("{base}/rates.json"),
        shop_url: base,
        ..Options::default()
    };
    App {
        state: Arc::new(AppState::open(dir.path().to_path_buf(), opts).expect("open")),
        shop,
        dir,
    }
}

fn answer(fake: &Mutex<Fake>, base: &str, path: &str) -> Response {
    let mut f = fake.lock().expect("lock");
    f.seen.push(path.to_owned());
    if f.refuse {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    match path {
        "/sitemap.xml" => format!("<sitemapindex><loc>{base}/1.xml.gz</loc><loc>http://elsewhere.invalid/2.xml</loc></sitemapindex>")
            .into_response(),
        "/rates.json" => r#"{"date": "2026-12-30", "eur": {"eur": 1, "usd": 1.25, "chf": 0.5}}"#.into_response(),
        "/1.xml.gz" => {
            use std::io::Write;
            let xml = format!("<urlset><loc>{base}/chateau-exemple-2015/1</loc><loc>{base}/chateau-exemple-2016/2</loc><loc>{base}/chateau-voisin-la-parcelle-2022/3</loc><loc>{base}/chateau-voisin-la-tres-vieille-parcelle-2022/4</loc><loc>{base}/blog/</loc></urlset>");
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gz.write_all(xml.as_bytes()).expect("gzip");
            gz.finish().expect("gzip").into_response()
        }
        "/chateau-exemple-2015/1" | "/chateau-exemple-2016/2" | "/chateau-voisin-la-parcelle-2022/3"
        | "/chateau-voisin-la-tres-vieille-parcelle-2022/4" => format!(
            r#"<script type="application/ld+json">{{"@type":"Product","name":"Page {path}","offers":{{"price":"{}","priceCurrency":"EUR","availability":"https://schema.org/InStock"}}}}</script>"#,
            f.price
        )
        .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

impl App {
    async fn send(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json");
        let body = if method == "GET" {
            Body::empty()
        } else {
            Body::from(body.to_string())
        };
        let resp = api::router_shared(self.state.clone())
            .oneshot(req.body(body).expect("request"))
            .await
            .expect("response");
        let status = resp.status();
        let bytes = resp.into_body().collect().await.expect("body").to_bytes();
        (status, serde_json::from_slice(&bytes).expect("JSON"))
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, v) = self.send(method, path, body).await;
        assert_eq!(status, StatusCode::OK, "{method} {path}: {v}");
        v
    }

    async fn add(&self, producer: &str, vintage: i64) -> i64 {
        let w = json!({"producer": producer, "vintage": vintage, "color": "red", "quantity": 1});
        self.ok("POST", "/api/wines", w).await["id"].as_i64().expect("id")
    }

    async fn wine(&self, id: i64) -> Value {
        let s = self.ok("GET", "/api/state", Value::Null).await;
        let wines = s["wines"].as_array().expect("wines");
        wines.iter().find(|w| w["id"] == id).cloned().expect("wine")
    }

    async fn step(&self) -> Result<PriceStep, PriceError> {
        api::price_step(&self.state).await
    }

    fn seen(&self) -> Vec<String> {
        std::mem::take(&mut self.shop.lock().expect("lock").seen)
    }
}

const ASKED: PriceStep = PriceStep::Done { asked: true };

#[tokio::test]
async fn whole_cellar_then_new_wines() {
    let a = app().await;
    let x = a.add("Château Exemple", 2015).await;
    let unknown = a.add("Domaine Inconnu", 2015).await;

    // Off by default: nothing leaves the machine.
    assert_eq!(a.step().await.expect("step"), PriceStep::Idle);
    assert!(a.seen().is_empty());
    assert_eq!(a.send("PUT", "/api/prices", json!({})).await.0, StatusCode::BAD_REQUEST);

    a.ok("PUT", "/api/prices", json!({"enabled": true})).await;
    assert_eq!(a.step().await.expect("step"), PriceStep::Done { asked: false });
    assert_eq!(a.step().await.expect("step"), ASKED);
    assert_eq!(a.step().await.expect("step"), PriceStep::Idle);
    assert_eq!(a.seen(), ["/sitemap.xml", "/1.xml.gz", "/chateau-exemple-2015/1"]);
    let w = a.wine(x).await;
    assert_eq!((&w["market_price"], &w["market_in_stock"]), (&json!(47.0), &json!(1)));
    let w = a.wine(unknown).await;
    assert!(w["market_price"].is_null() && w["price_checked_at"].is_string());

    // A wine added later is looked up on its own, without downloading the list again.
    let y = a.add("Château Exemple", 2016).await;
    assert_eq!(a.step().await.expect("step"), ASKED);
    assert_eq!(a.seen(), ["/chateau-exemple-2016/2"]);
    assert_eq!(a.wine(y).await["market_price"], 47.0);

    a.ok("PUT", "/api/prices", json!({"enabled": false})).await;
    a.add("Château Exemple", 2015).await;
    assert_eq!(a.step().await.expect("step"), PriceStep::Idle);
}

#[tokio::test]
async fn editing_the_wine_starts_over() {
    let a = app().await;
    let x = a.add("Château Exemple", 2015).await;
    a.ok("PUT", "/api/prices", json!({"enabled": true})).await;
    a.step().await.expect("step");
    let path = format!("/api/wines/{x}");
    a.ok("PUT", &path, json!({"notes": "Bon", "vintage": 2015})).await;
    assert_eq!(a.wine(x).await["market_price"], 47.0);
    a.ok("PUT", &path, json!({"vintage": 2016})).await;
    assert!(a.wine(x).await["market_price"].is_null());
    a.shop.lock().expect("lock").price = "50.00";
    assert_eq!(a.step().await.expect("step"), ASKED);
    assert_eq!(a.wine(x).await["market_price"], 50.0);
}

#[tokio::test]
async fn a_doubtful_page_is_asked_once() {
    let a = app().await;
    let x = a.add("Château Voisin", 2022).await;
    a.ok("PUT", "/api/prices", json!({"enabled": true})).await;
    a.step().await.expect("step");
    let w = a.wine(x).await;
    assert!(w["market_price"].is_null());
    assert_eq!(w["suggested_name"], "Page /chateau-voisin-la-parcelle-2022/3");
    assert_eq!(w["suggested_price"], 47.0);

    // No: the next closest one.
    let path = format!("/api/wines/{x}/suggestion");
    a.ok("PUT", &path, json!({"url": w["suggested_url"], "ok": false}))
        .await;
    assert!(a.wine(x).await["suggested_url"].is_null());
    assert_eq!(a.step().await.expect("step"), ASKED);
    let w = a.wine(x).await;
    assert_eq!(
        w["suggested_name"],
        "Page /chateau-voisin-la-tres-vieille-parcelle-2022/4"
    );

    // Yes: the price counts, and the question goes away.
    let yes = json!({"url": w["suggested_url"], "ok": true});
    a.ok("PUT", &path, yes.clone()).await;
    let w = a.wine(x).await;
    assert_eq!((&w["market_price"], &w["suggested_url"]), (&json!(47.0), &Value::Null));
    assert_eq!(a.step().await.expect("step"), PriceStep::Idle);
    assert_eq!(a.send("PUT", &path, yes).await.0, StatusCode::NOT_FOUND);

    // A week later, the confirmed page is followed without asking again.
    a.seen();
    rusqlite::Connection::open(a.dir.path().join("cave.db"))
        .and_then(|c| c.execute("UPDATE wines SET price_checked_at = '2020-01-01T00:00:00'", []))
        .expect("age");
    a.shop.lock().expect("lock").price = "52.00";
    assert_eq!(a.step().await.expect("step"), ASKED);
    assert_eq!(a.seen(), ["/chateau-voisin-la-tres-vieille-parcelle-2022/4"]);
    let w = a.wine(x).await;
    assert_eq!((&w["market_price"], &w["suggested_url"]), (&json!(52.0), &Value::Null));

    // Another vintage: the answer no longer holds.
    a.ok("PUT", &format!("/api/wines/{x}"), json!({"vintage": 2015})).await;
    a.step().await.expect("step");
    assert!(a.wine(x).await["market_price"].is_null());
}

#[tokio::test]
async fn refusal_is_reported_and_the_wine_stays_to_do() {
    let a = app().await;
    let x = a.add("Château Exemple", 2015).await;
    a.ok("PUT", "/api/prices", json!({"enabled": true})).await;
    a.shop.lock().expect("lock").refuse = true;
    assert!(matches!(a.step().await, Err(PriceError::Refused(429))));
    assert!(a.wine(x).await["price_checked_at"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_a_wine_wakes_the_watcher() {
    let a = app().await;
    a.ok("PUT", "/api/prices", json!({"enabled": true})).await;
    tokio::spawn(api::watch_prices(a.state.clone()));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let x = a.add("Château Exemple", 2015).await;
    for _ in 0..50 {
        if a.wine(x).await["market_price"] == 47.0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("no price after 5 s");
}

#[tokio::test]
async fn changing_currency_converts_the_prices() {
    let a = app().await;
    a.send("POST", "/api/wines", json!({"name": "A", "price": 40.1})).await;
    a.send("POST", "/api/wines", json!({"name": "B"})).await;
    a.send("PUT", "/api/taste", json!({"budget": 30})).await;
    let state = || async { a.send("GET", "/api/state", json!({})).await.1 };

    assert_eq!(a.send("GET", "/api/rate/CHF", json!({})).await.1, json!({"rate": 0.5}));
    assert_eq!(a.send("GET", "/api/rate/PEN", json!({})).await.1, json!({"rate": null}));
    for bad in [json!(0), json!(-1), json!("2")] {
        let (status, _) = a
            .send("PUT", "/api/settings", json!({"currency": "CHF", "rate": bad}))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    a.send("PUT", "/api/settings", json!({"currency": "CHF", "rate": 0.5}))
        .await;
    let s = state().await;
    let price = |s: &Value, name: &str| {
        let wines = s["wines"].as_array().expect("wines");
        wines.iter().find(|w| w["name"] == name).expect("wine")["price"].clone()
    };
    assert_eq!((price(&s, "A"), price(&s, "B")), (json!(20.05), Value::Null));
    assert_eq!(s["taste"]["prefs"]["budget"], 15.0);

    // The next conversion starts from the euro again, and coming back gives the first amounts.
    assert_eq!((&s["reference"], &s["rate"]), (&json!("EUR"), &json!(0.5)));
    assert_eq!(a.send("GET", "/api/rate/USD", json!({})).await.1, json!({"rate": 1.25}));
    a.send("PUT", "/api/settings", json!({"currency": "USD", "rate": 1.25}))
        .await;
    assert_eq!(price(&state().await, "A"), 50.125);
    a.send("PUT", "/api/settings", json!({"currency": "JPY", "rate": 171.239}))
        .await;
    a.send("PUT", "/api/settings", json!({"currency": "EUR"})).await;
    let s = state().await;
    assert_eq!(
        (price(&s, "A"), &s["taste"]["prefs"]["budget"]),
        (json!(40.1), &json!(30.0))
    );

    // Without a rate the amounts are kept, and the new currency becomes the reference.
    a.send("PUT", "/api/settings", json!({"currency": "CHF"})).await;
    let s = state().await;
    assert_eq!((price(&s, "A"), &s["reference"]), (json!(40.1), &json!("CHF")));
    assert_eq!(a.send("GET", "/api/rate/USD", json!({})).await.1, json!({"rate": 2.5}));
}
