//! API integration tests, on a temporary database with a fake AI.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use kve::ai::{AiError, AiFuture, AiProvider, AiRequest};
use kve::api::{self, AppState, Options};
use kve::auth::AuthMode;
use kve::import::{MAX_ENTRIES, MAX_ROWS, MAX_ZONES};
use serde_json::{Value, json};
use tower::ServiceExt;

/// Fake AI: returns a fixed answer and records the prompts received.
struct FakeClaude {
    reply: Mutex<Result<String, String>>,
    prompts: Mutex<Vec<(String, Option<std::path::PathBuf>)>>,
}

impl AiProvider for FakeClaude {
    fn complete(&self, req: AiRequest) -> AiFuture {
        self.prompts.lock().expect("lock").push((req.prompt, req.image));
        let reply = self.reply.lock().expect("lock").clone();
        Box::pin(async move { reply.map_err(AiError::Failed) })
    }
}

/// An OpenAI-compatible API that records the `Authorization` headers and answers « OK ».
async fn fake_api() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let router = Router::new().fallback(move |headers: axum::http::HeaderMap| async move {
        let auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
        log.lock().expect("lock").push(auth.unwrap_or_default().to_owned());
        axum::Json(json!({"choices": [{"message": {"content": "OK"}, "finish_reason": "stop"}]}))
    });
    tokio::spawn(async move { axum::serve(listener, router).await });
    (base, seen)
}

struct App {
    router: Router,
    claude: Arc<FakeClaude>,
    dir: tempfile::TempDir,
}

fn app() -> App {
    let dir = tempfile::tempdir().expect("tempdir");
    let claude = Arc::new(FakeClaude {
        reply: Mutex::new(Ok(String::new())),
        prompts: Mutex::default(),
    });
    let state = AppState::open(
        dir.path().to_path_buf(),
        Options {
            ai: Some(claude.clone()),
            auth: AuthMode::None,
            ..Options::default()
        },
    )
    .expect("open");
    App {
        router: api::router(state),
        claude,
        dir,
    }
}

struct Resp {
    status: StatusCode,
    content_type: String,
    cache: String,
    body: Vec<u8>,
}

impl Resp {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("JSON response")
    }
}

impl App {
    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> Resp {
        let mut req = Request::builder().method(method).uri(path);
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
        let h = |k| {
            resp.headers()
                .get(k)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        let (content_type, cache) = (h(header::CONTENT_TYPE), h(header::CACHE_CONTROL));
        let status = resp.status();
        let body = resp.into_body().collect().await.expect("body").to_bytes().to_vec();
        Resp {
            status,
            content_type,
            cache,
            body,
        }
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let r = self.send(method, path, Some(body)).await;
        assert_eq!(
            r.status,
            StatusCode::OK,
            "{method} {path} → {}",
            String::from_utf8_lossy(&r.body)
        );
        r.json()
    }

    async fn state(&self) -> Value {
        self.send("GET", "/api/state", None).await.json()
    }

    fn reply(&self, text: &str) {
        *self.claude.reply.lock().expect("lock") = Ok(text.to_owned());
    }
}

fn year() -> i64 {
    kve::db::current_year()
}

#[tokio::test]
async fn fresh_db_has_default_zone_and_empty_cellar() {
    let a = app();
    let s = a.state().await;
    assert_eq!(
        s["zones"],
        json!([{"id": 1, "name": "Casier", "kind": "grid", "rows": 4, "cols": 6, "sort": 0, "sort_by": null}])
    );
    assert_eq!(s["wines"], json!([]));
    assert_eq!(s["ai"], json!(true));
    assert_eq!(s["year"], json!(year()));
    assert_eq!(s["version"], json!(env!("CARGO_PKG_VERSION")));
    let r = a.send("GET", "/api/stats", None).await;
    assert_eq!(r.content_type, "application/json; charset=utf-8");
    assert_eq!(r.cache, "no-store");
    assert_eq!(r.json()["bottles"], json!(0));
}

#[tokio::test]
async fn create_wine_normalizes_fields_and_autoplaces() {
    let a = app();
    let r = a
        .ok(
            "POST",
            "/api/wines",
            json!({
                "producer": "  Domaine A ", "name": "", "color": "orange", "vintage": "2019.7", "price": "12,5",
                "size_ml": "750", "drink_from": "2024", "drink_until": 2030, "photo": "pas-une-photo.jpg",
                "unknown": "ignoré", "quantity": "3"
            }),
        )
        .await;
    assert_eq!(r, json!({"id": 1}));
    let s = a.state().await;
    let w = &s["wines"][0];
    assert_eq!(w["producer"], "Domaine A");
    assert_eq!(w["name"], Value::Null);
    assert_eq!(w["color"], "red");
    assert_eq!(w["vintage"], 2019);
    assert_eq!(w["price"], 12.5);
    assert_eq!(w["photo"], Value::Null);
    assert_eq!(w["garde_source"], "auto");
    assert_eq!(w["in_cellar"], 3);
    assert_eq!(w["drunk"], 0);
    assert_eq!(w["avg_rating"], Value::Null);
    let places: Vec<(i64, i64)> = s["bottles"]
        .as_array()
        .expect("bouteilles")
        .iter()
        .map(|b| (b["row"].as_i64().unwrap_or(-1), b["col"].as_i64().unwrap_or(-1)))
        .collect();
    assert_eq!(places, vec![(0, 0), (0, 1), (0, 2)]);
}

#[tokio::test]
async fn bad_input_gives_400_json() {
    let a = app();
    let r = a.send("POST", "/api/wines", Some(json!({"vintage": "abc"}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.json()["error"].is_string());
    // Nothing was written (rollback).
    assert_eq!(a.state().await["wines"], json!([]));
    let r = a.send("POST", "/api/zones", Some(json!({"rows": 2, "cols": 2}))).await;
    assert_eq!(
        (r.status, r.json()),
        (StatusCode::BAD_REQUEST, json!({"error": "'name'"}))
    );
    let r = a.send("POST", "/api/wines/99/bottles", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn unknown_routes_are_404_json() {
    let a = app();
    for (m, p) in [
        ("GET", "/nope"),
        ("GET", "/api/wines"),
        ("PUT", "/api/zones"),
        ("POST", "/api/wines/1"),
        ("GET", "/x.html"),
    ] {
        let r = a.send(m, p, (m == "POST").then(|| json!({}))).await;
        assert_eq!(
            (r.status, r.json()),
            (StatusCode::NOT_FOUND, json!({"error": "introuvable"})),
            "{m} {p}"
        );
    }
    let r = a.send("POST", "/api/bottles/5/drink", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn move_swaps_and_unplaces() {
    let a = app();
    a.ok("POST", "/api/wines", json!({"producer": "A", "quantity": 2}))
        .await;
    // Bottles 1 → A1, 2 → A2. Moving 1 to A2: swap.
    a.ok("POST", "/api/bottles/1/move", json!({"zone_id": 1, "row": 0, "col": 1}))
        .await;
    let b = a.state().await["bottles"].clone();
    assert_eq!((b[0]["col"].clone(), b[1]["col"].clone()), (json!(1), json!(0)));
    // Outside the grid → 400.
    let r = a
        .send(
            "POST",
            "/api/bottles/1/move",
            Some(json!({"zone_id": 1, "row": 4, "col": 0})),
        )
        .await;
    assert_eq!(
        (r.status, r.json()),
        (StatusCode::BAD_REQUEST, json!({"error": "emplacement invalide"}))
    );
    // zone_id null → « to place ».
    a.ok("POST", "/api/bottles/1/move", json!({"zone_id": null})).await;
    assert_eq!(a.state().await["bottles"][0]["zone_id"], Value::Null);
    // A bottle to place moved onto an occupied slot: the other one goes « to place ».
    a.ok("POST", "/api/bottles/1/move", json!({"zone_id": 1, "row": 0, "col": 0}))
        .await;
    let b = a.state().await["bottles"].clone();
    assert_eq!(b[0]["row"], 0);
    assert_eq!(b[1]["zone_id"], Value::Null);
}

#[tokio::test]
async fn drink_and_gift_record_tastings() {
    let a = app();
    a.ok("POST", "/api/wines", json!({"producer": "A", "quantity": 2}))
        .await;
    a.ok(
        "POST",
        "/api/bottles/1/drink",
        json!({"rating": "15.5", "notes": "bon", "food": "", "occasion": "x", "date": "2026-01-02", "gifted": false}),
    )
    .await;
    a.ok("POST", "/api/bottles/2/drink", json!({"gifted": true})).await;
    let s = a.state().await;
    assert_eq!(s["bottles"], json!([]));
    assert_eq!(s["wines"][0]["drunk"], 2);
    assert_eq!(s["wines"][0]["avg_rating"], 15.5);
    let t = &s["tastings"];
    assert_eq!(t.as_array().map(Vec::len), Some(1));
    assert_eq!(t[0]["bottle_id"], 1);
    assert_eq!(t[0]["date"], "2026-01-02");
    assert_eq!(t[0]["food"], "");
    // Already drunk → 404.
    let r = a.send("POST", "/api/bottles/1/drink", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn wine_drunk_on_the_spot_never_enters_the_cellar() {
    let a = app();
    let w = a
        .ok(
            "POST",
            "/api/wines",
            json!({"producer": "A", "quantity": 3, "tasting": {"rating": "16.5", "notes": "bon", "date": "2026-01-02"}}),
        )
        .await;
    let s = a.state().await;
    assert_eq!(s["bottles"], json!([]));
    assert_eq!(
        (&s["wines"][0]["in_cellar"], &s["wines"][0]["drunk"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(s["tastings"][0]["rating"], 16.5);
    assert_eq!(s["tastings"][0]["date"], "2026-01-02");

    // Known wine: the note goes on its page, the bottles in the cellar stay.
    let path = format!("/api/wines/{}", w["id"]);
    a.ok("POST", &format!("{path}/bottles"), json!({"quantity": 2})).await;
    a.ok("POST", &format!("{path}/tastings"), json!({"rating": 14})).await;
    let s = a.state().await;
    assert_eq!(s["wines"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        (&s["wines"][0]["in_cellar"], &s["wines"][0]["drunk"]),
        (&json!(2), &json!(2))
    );
    assert_eq!(s["tastings"].as_array().map(Vec::len), Some(2));

    let r = a.send("POST", "/api/wines/999/tastings", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // An invalid rating leaves nothing behind.
    let r = a
        .send(
            "POST",
            "/api/wines",
            Some(json!({"producer": "B", "tasting": {"rating": "x"}})),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.state().await["wines"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn bottles_go_to_the_chosen_slots() {
    let a = app();
    let at = |zone: i64, row: i64, col: i64| json!({"zone_id": zone, "row": row, "col": col});
    let slots = |s: &Value| -> Vec<Value> {
        let bottles = s["bottles"].as_array().expect("bottles");
        bottles
            .iter()
            .map(|b| json!([b["zone_id"], b["row"], b["col"]]))
            .collect()
    };
    // Chosen first, the rest in the free slots left (the first one is taken by hand).
    a.ok(
        "POST",
        "/api/wines",
        json!({"producer": "A", "quantity": 3, "places": [at(1, 1, 2), at(1, 0, 0)]}),
    )
    .await;
    let s = a.state().await;
    assert_eq!(slots(&s), [json!([1, 1, 2]), json!([1, 0, 0]), json!([1, 0, 1])]);
    // Without automatic placing, the rest stays to be placed.
    a.ok(
        "POST",
        "/api/wines/1/bottles",
        json!({"quantity": 2, "places": [at(1, 1, 0)], "auto_place": false}),
    )
    .await;
    let s = a.state().await;
    assert_eq!(slots(&s)[3..], [json!([1, 1, 0]), json!([null, null, null])]);
    // Taken, outside the zone, twice the same, or malformed: nothing is saved.
    for places in [
        json!([at(1, 0, 0)]),
        json!([at(1, 99, 0)]),
        json!([at(1, 1, 1), at(1, 1, 1)]),
        json!([{"zone_id": 1}]),
        json!("A1"),
    ] {
        let body = json!({"producer": "B", "quantity": 2, "places": places});
        let r = a.send("POST", "/api/wines", Some(body)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(a.state().await["wines"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn suggested_places_are_the_ones_used() {
    let a = app();
    let red = json!({"producer": "R", "color": "red", "appellation": "Bandol", "quantity": 2});
    let white = json!({"producer": "W", "color": "white", "quantity": 2, "vintage": ""});
    a.ok("POST", "/api/wines", red).await;
    let hint = a.ok("POST", "/api/places", white.clone()).await;
    assert_eq!(hint["why"], json!(null));
    // Asking saves nothing.
    assert_eq!(a.state().await["wines"].as_array().map(Vec::len), Some(1));
    let id = a.ok("POST", "/api/wines", white).await["id"].clone();
    let s = a.state().await;
    let bottles = s["bottles"].as_array().expect("bottles");
    let got: Vec<Value> = bottles
        .iter()
        .filter(|b| b["wine_id"] == id)
        .map(|b| json!({"zone_id": b["zone_id"], "row": b["row"], "col": b["col"]}))
        .collect();
    assert_eq!(hint["places"], json!(got));
    // The whites are not in the row of the reds.
    assert!(got.iter().all(|p| p["row"] != 0));

    let same = a.ok("POST", "/api/places", json!({"wine_id": 1})).await;
    assert_eq!(
        same,
        json!({"places": [{"zone_id": 1, "row": 0, "col": 2}], "why": "wine"})
    );
    let bandol = json!({"color": "red", "appellation": "bandol"});
    assert_eq!(a.ok("POST", "/api/places", bandol).await["why"], "appellation");
    let r = a.send("POST", "/api/places", Some(json!({"wine_id": 99}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn places_for_several_wines_do_not_overlap() {
    let a = app();
    a.ok("POST", "/api/wines", json!({"producer": "A", "color": "red"}))
        .await;
    let b2 = json!({"zone_id": 1, "row": 1, "col": 1});
    let wines = json!([
        {"producer": "B", "color": "red", "quantity": 3},
        {"producer": "C", "color": "white", "quantity": 2, "places": [b2]},
        {"wine_id": 1, "quantity": 2},
    ]);
    let r = a.ok("POST", "/api/places", json!({"wines": wines})).await;
    let got: Vec<&Value> = r["wines"]
        .as_array()
        .expect("wines")
        .iter()
        .flat_map(|w| w["places"].as_array().expect("places"))
        .collect();
    // Three, one (the other is chosen), two; all different, none on a slot taken or chosen.
    assert_eq!(got.len(), 6);
    let taken = json!({"zone_id": 1, "row": 0, "col": 0});
    for (i, p) in got.iter().enumerate() {
        assert!(**p != b2 && **p != taken && !got[..i].contains(p), "{p}");
    }
    // The same slot chosen for two wines is refused.
    let twice = json!({"wines": [{"color": "red", "places": [b2]}, {"color": "red", "places": [b2]}]});
    let r = a.send("POST", "/api/places", Some(twice)).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        a.ok("POST", "/api/places", json!({"wines": []})).await,
        json!({"wines": []})
    );
}

#[tokio::test]
async fn merging_keeps_bottles_tastings_and_notes() {
    let a = app();
    let wine = |extra: Value| {
        let mut w = json!({"producer": "Petrus", "color": "red", "vintage": 2010});
        for (k, v) in extra.as_object().expect("object") {
            w[k] = v.clone();
        }
        w
    };
    a.ok(
        "POST",
        "/api/wines",
        wine(json!({"quantity": 2, "notes": "a", "price": 10})),
    )
    .await;
    let dup = json!({"quantity": 2, "notes": "b", "price": 20, "appellation": "Pomerol", "drink_from": 2020, "drink_until": 2040});
    a.ok("POST", "/api/wines", wine(dup)).await;
    a.ok("POST", "/api/bottles/3/drink", json!({"rating": 18})).await;
    a.ok("POST", "/api/stock", json!({"wine_id": 2, "min_qty": 3})).await;
    let before = a.state().await;
    let slots = |s: &Value| -> Vec<Value> {
        let bottles = s["bottles"].as_array().expect("bottles");
        bottles
            .iter()
            .map(|b| json!([b["id"], b["zone_id"], b["row"], b["col"]]))
            .collect()
    };
    a.ok("POST", "/api/wines/1/merge", json!({"from": 2})).await;
    let s = a.state().await;
    assert_eq!(slots(&s), slots(&before));
    assert_eq!(s["wines"].as_array().map(Vec::len), Some(1));
    let w = &s["wines"][0];
    assert_eq!(
        (&w["id"], &w["in_cellar"], &w["drunk"]),
        (&json!(1), &json!(3), &json!(1))
    );
    assert_eq!((&w["notes"], &w["price"]), (&json!("a\nb"), &json!(10.0)));
    assert_eq!((&w["appellation"], &w["drink_from"]), (&json!("Pomerol"), &json!(2020)));
    assert_eq!(s["tastings"][0]["wine_id"], 1);
    assert_eq!(
        (&s["stock"][0]["wine_id"], &s["stock"][0]["have"]),
        (&json!(1), &json!(3))
    );

    // Another year, colour or size is another wine; nothing changes.
    for other in [
        json!({"vintage": 2011}),
        json!({"vintage": ""}),
        json!({"color": "white"}),
        json!({"size_ml": 1500}),
    ] {
        let id = a.ok("POST", "/api/wines", wine(other)).await["id"].clone();
        let r = a.send("POST", "/api/wines/1/merge", Some(json!({"from": id}))).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
    let r = a.send("POST", "/api/wines/1/merge", Some(json!({"from": 1}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = a.send("POST", "/api/wines/1/merge", Some(json!({"from": 99}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(a.state().await["wines"].as_array().map(Vec::len), Some(5));
}

#[tokio::test]
async fn zones_resize_delete_and_autoplace() {
    let a = app();
    a.ok("POST", "/api/wines", json!({"producer": "A", "quantity": 8}))
        .await;
    // 4×6 → 1×2: 6 bottles go « to place ».
    a.ok(
        "PUT",
        "/api/zones/1",
        json!({"name": "  ", "rows": "1", "cols": 2, "kind": "shelves"}),
    )
    .await;
    let s = a.state().await;
    assert_eq!(s["zones"][0]["name"], "Zone");
    assert_eq!(s["zones"][0]["kind"], "shelves");
    let loose = s["bottles"]
        .as_array()
        .map(|b| b.iter().filter(|x| x["zone_id"].is_null()).count());
    assert_eq!(loose, Some(6));
    // ⚠ sort of 0 → 99; dimensions clamped to 1..30.
    a.ok(
        "POST",
        "/api/zones",
        json!({"name": "Cave", "kind": "shelves", "rows": 50, "cols": 0, "sort": 0}),
    )
    .await;
    let z = &a.state().await["zones"][1];
    assert_eq!(
        (z["rows"].clone(), z["cols"].clone(), z["sort"].clone()),
        (json!(30), json!(1), json!(99))
    );
    a.ok("POST", "/api/bottles/autoplace", json!({})).await;
    let s = a.state().await;
    let loose = s["bottles"]
        .as_array()
        .map(|b| b.iter().filter(|x| x["zone_id"].is_null()).count());
    assert_eq!(loose, Some(0));
    a.ok("DELETE", "/api/zones/2", json!({})).await;
    let s = a.state().await;
    assert_eq!(s["zones"].as_array().map(Vec::len), Some(1));
    let loose = s["bottles"]
        .as_array()
        .map(|b| b.iter().filter(|x| x["zone_id"].is_null()).count());
    assert_eq!(loose, Some(6));
}

#[tokio::test]
async fn update_and_delete_wine_cascades() {
    let a = app();
    a.ok("POST", "/api/wines", json!({"producer": "A", "notes": "x"})).await;
    a.ok("PUT", "/api/wines/1", json!({"notes": "", "garde_source": "manual"}))
        .await;
    let w = a.state().await["wines"][0].clone();
    assert_eq!(
        (w["notes"].clone(), w["producer"].clone(), w["garde_source"].clone()),
        (Value::Null, json!("A"), json!("manual"))
    );
    a.ok("POST", "/api/bottles/1/drink", json!({"rating": 12})).await;
    a.ok("DELETE", "/api/wines/1", json!({})).await;
    let s = a.state().await;
    assert_eq!((s["wines"].clone(), s["tastings"].clone()), (json!([]), json!([])));
}

#[tokio::test]
async fn tasting_put_overwrites_all_columns() {
    let a = app();
    a.ok("POST", "/api/wines", json!({"producer": "A"})).await;
    a.ok(
        "POST",
        "/api/bottles/1/drink",
        json!({"rating": 12, "notes": "n", "date": "2026-01-01"}),
    )
    .await;
    a.ok("PUT", "/api/tastings/1", json!({"date": "2026-02-02", "rating": 14}))
        .await;
    let t = a.state().await["tastings"][0].clone();
    assert_eq!((t["rating"].clone(), t["notes"].clone()), (json!(14.0), Value::Null));
    let r = a.send("PUT", "/api/tastings/1", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST); // date NOT NULL
}

#[tokio::test]
async fn stats_counts() {
    let a = app();
    let y = year();
    a.ok("POST", "/api/wines", json!({"producer": "P", "name": "N", "vintage": 2020, "drink_from": y - 3, "drink_until": y, "price": 10, "quantity": 2})).await;
    a.ok(
        "POST",
        "/api/wines",
        json!({"producer": "Q", "color": "white", "drink_from": y + 3, "drink_until": y + 9, "price": 5.25}),
    )
    .await;
    let s = a.send("GET", "/api/stats", None).await.json();
    assert_eq!(
        s,
        json!({
            "bottles": 3, "wines": 2, "ready": 2, "drink_soon": 2, "drink_soon_names": ["P N 2020"], "value": 25,
            "maturity": {"wait": 1, "ready": 0, "peak": 0, "soon": 2, "past": 0, "unknown": 0},
            "by_color": {"red": 2, "white": 1, "rose": 0, "sparkling": 0, "sweet": 0, "fortified": 0},
        })
    );
}

#[tokio::test]
async fn photo_upload_and_serving() {
    let a = app();
    let r = a
        .send(
            "POST",
            "/api/photo",
            Some(json!({"data": "data:image/png;base64,iVBORw0KGgo="})),
        )
        .await;
    assert_eq!(
        (r.status, r.json()),
        (StatusCode::BAD_REQUEST, json!({"error": "JPEG attendu"}))
    );
    let photo = a
        .ok("POST", "/api/photo", json!({"data": "data:image/jpeg;base64,/9j/4AAQ"}))
        .await["photo"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(kve::photos::is_photo_name(&photo));
    let r = a.send("GET", &format!("/photos/{photo}"), None).await;
    assert_eq!(
        (r.status, r.content_type.as_str(), r.cache.as_str()),
        (StatusCode::OK, "image/jpeg", "public, max-age=31536000")
    );
    assert_eq!(r.body, vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]);
    assert!(a.dir.path().join("photos").join(&photo).exists());
    // The wine can reference the photo.
    a.ok("POST", "/api/wines", json!({"producer": "A", "photo": photo}))
        .await;
    assert_eq!(a.state().await["wines"][0]["photo"], json!(photo));
    let r = a
        .send("GET", "/photos/00000000000000000000000000000000.jpg", None)
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn body_limit() {
    let a = app();
    let req = Request::builder()
        .method("POST")
        .uri("/api/photo")
        .header(header::CONTENT_LENGTH, "12000001")
        .body(Body::empty())
        .expect("request");
    let r = a.router.clone().oneshot(req).await.expect("response");
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn security_headers_on_every_response() {
    let a = app();
    for (m, p) in [
        ("GET", "/"),
        ("GET", "/app.js"),
        ("GET", "/api/state"),
        ("GET", "/nope"),
        ("POST", "/api/nope"),
    ] {
        let req = axum::http::Request::builder()
            .method(m)
            .uri(p)
            .body(axum::body::Body::empty())
            .expect("request");
        let r = a.router.clone().oneshot(req).await.expect("response");
        let h = r.headers();
        let csp = h
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(
            csp.contains("default-src 'self'") && csp.contains("frame-ancestors 'none'"),
            "{m} {p}: {csp}"
        );
        assert!(
            !csp.contains("unsafe-eval") && !csp.contains("script-src 'self' 'unsafe-inline'"),
            "{csp}"
        );
        assert_eq!(
            h.get("x-content-type-options").map(|v| v.as_bytes()),
            Some(&b"nosniff"[..]),
            "{m} {p}"
        );
        assert_eq!(
            h.get("x-frame-options").map(|v| v.as_bytes()),
            Some(&b"DENY"[..]),
            "{m} {p}"
        );
        assert!(
            h.contains_key("referrer-policy") && h.contains_key("permissions-policy"),
            "{m} {p}"
        );
    }
}

#[tokio::test]
async fn static_front_is_embedded() {
    let a = app();
    let r = a.send("GET", "/", None).await;
    assert_eq!(
        (r.status, r.content_type.as_str(), r.cache.as_str()),
        (StatusCode::OK, "text/html; charset=utf-8", "no-cache")
    );
    assert!(String::from_utf8_lossy(&r.body).contains("<script src=\"app.js\">"));
    for (p, t) in [
        ("/app.js", "application/javascript; charset=utf-8"),
        ("/app.css", "text/css; charset=utf-8"),
        ("/icon-180.png", "image/png; charset=utf-8"),
        ("/manifest.webmanifest", "application/manifest+json; charset=utf-8"),
    ] {
        let r = a.send("GET", p, None).await;
        assert_eq!((r.status, r.content_type.as_str()), (StatusCode::OK, t), "{p}");
    }
    assert_eq!(a.send("GET", "/missing.js", None).await.status, StatusCode::NOT_FOUND);

    // The font is embedded: no request leaves for Google.
    let r = a.send("GET", "/geist.woff2", None).await;
    assert_eq!(
        (r.status, r.content_type.as_str(), r.cache.as_str()),
        (StatusCode::OK, "font/woff2", "public, max-age=31536000, immutable")
    );
    assert!(r.body.starts_with(b"wOF2"));
    let index = String::from_utf8_lossy(&a.send("GET", "/", None).await.body).into_owned();
    assert!(!index.contains("googleapis") && !index.contains("gstatic"));
}

#[tokio::test]
async fn static_files_revalidate_with_etag() {
    let a = app();
    let get = |inm: Option<String>| {
        let mut req = Request::builder().uri("/app.js");
        if let Some(v) = inm {
            req = req.header(header::IF_NONE_MATCH, v);
        }
        a.router.clone().oneshot(req.body(Body::empty()).expect("request"))
    };
    let first = get(None).await.expect("response");
    assert_eq!(first.status(), StatusCode::OK);
    let etag = first
        .headers()
        .get(header::ETAG)
        .expect("etag")
        .to_str()
        .expect("ascii")
        .to_owned();
    assert!(etag.starts_with('"') && etag.len() > 10, "{etag}");
    // Same version: 304, empty body, the ETag and cache policy repeated.
    let again = get(Some(etag.clone())).await.expect("response");
    assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        again.headers().get(header::ETAG).and_then(|v| v.to_str().ok()),
        Some(etag.as_str())
    );
    assert_eq!(
        again.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
        Some("no-cache")
    );
    assert!(again.into_body().collect().await.expect("body").to_bytes().is_empty());
    // Another version: the file again.
    assert_eq!(
        get(Some("\"stale\"".into())).await.expect("response").status(),
        StatusCode::OK
    );
    // API responses carry no ETag and are never answered with 304.
    let state = a
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/state")
                .header(header::IF_NONE_MATCH, "*")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(state.status(), StatusCode::OK);
}

#[tokio::test]
async fn ai_label_uses_photo_and_sanitizes_color() {
    let a = app();
    let r = a
        .send(
            "POST",
            "/api/ai/label",
            Some(json!({"photo": "0123456789abcdef0123456789abcdef.jpg"})),
        )
        .await;
    assert_eq!(
        (r.status, r.json()),
        (StatusCode::BAD_REQUEST, json!({"error": "photo inconnue"}))
    );
    let photo = a.ok("POST", "/api/photo", json!({"data": "/9j/4AAQ"})).await["photo"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    a.reply("Voilà :\n{\"producer\": \"Dom\", \"color\": \"orange\", \"vintage\": 2019}\nfin");
    let out = a.ok("POST", "/api/ai/label", json!({"photo": photo})).await;
    assert_eq!(out, json!({"producer": "Dom", "color": null, "vintage": 2019}));
    let prompts = a.claude.prompts.lock().expect("lock").clone();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].0.starts_with("Réponds UNIQUEMENT par un objet JSON"));
    assert!(prompts[0].0.contains(&format!("nous sommes en {}", year())));
    assert_eq!(prompts[0].1, Some(a.dir.path().join("photos").join(&photo)));
    // CLI error → 503; answer without JSON → 503.
    *a.claude.reply.lock().expect("lock") = Err("quota".into());
    let r = a.send("POST", "/api/ai/label", Some(json!({"photo": photo}))).await;
    assert_eq!(
        (r.status, r.json()),
        (StatusCode::SERVICE_UNAVAILABLE, json!({"error": "quota"}))
    );
    a.reply("désolé");
    let r = a.send("POST", "/api/ai/label", Some(json!({"photo": photo}))).await;
    assert_eq!(
        (r.status, r.json()),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error": "Réponse de l'IA illisible."})
        )
    );
}

/// An AI that takes its time.
struct SlowAi;

impl AiProvider for SlowAi {
    fn complete(&self, _: AiRequest) -> AiFuture {
        Box::pin(async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            Err(AiError::Failed("panne".into()))
        })
    }
}

#[tokio::test]
async fn busy_ai_is_told_apart_from_a_broken_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let opts = Options {
        ai: Some(Arc::new(SlowAi)),
        auth: AuthMode::None,
        ..Options::default()
    };
    let state = AppState::open(dir.path().to_path_buf(), opts).expect("open");
    let a = App {
        router: api::router(state),
        ..app()
    };
    a.ok("POST", "/api/wines", json!({"producer": "P"})).await;
    let ask = || a.send("POST", "/api/ai/pairing", Some(json!({"dish": "magret"})));
    let (first, second) = tokio::join!(ask(), ask());
    let mut got = [first.status, second.status];
    got.sort();
    assert_eq!(got, [StatusCode::TOO_MANY_REQUESTS, StatusCode::SERVICE_UNAVAILABLE]);
}

#[tokio::test]
async fn ai_pairing_filters_picks() {
    let a = app();
    let r = a.send("POST", "/api/ai/pairing", Some(json!({"dish": "magret"}))).await;
    assert_eq!(
        (r.status, r.json()),
        (StatusCode::BAD_REQUEST, json!({"error": "la cave est vide"}))
    );
    let r = a.send("POST", "/api/ai/pairing", Some(json!({"dish": "   "}))).await;
    assert_eq!(
        (r.status, r.json()),
        (StatusCode::BAD_REQUEST, json!({"error": "plat vide"}))
    );
    a.ok("POST", "/api/wines", json!({"producer": "Dom", "name": "Cuv", "appellation": "Cahors", "vintage": 2018, "grapes": "Malbec", "drink_from": 2022, "drink_until": 2030})).await;
    a.ok(
        "POST",
        "/api/wines",
        json!({"producer": "Autre", "region": "Loire", "color": "white"}),
    )
    .await;
    a.reply("{\"picks\": [{\"wine_id\": 7, \"why\": \"x\"}, {\"wine_id\": 1, \"why\": \"y\"}], \"tip\": \"chambré\"}");
    let out = a.ok("POST", "/api/ai/pairing", json!({"dish": "  magret  "})).await;
    assert_eq!(out, json!({"picks": [{"wine_id": 1, "why": "y"}], "tip": "chambré"}));
    let prompts = a.claude.prompts.lock().expect("lock").clone();
    let p = &prompts[0].0;
    assert!(p.starts_with("Tu es sommelier. Plat de ce soir : « magret »."));
    assert!(p.contains("\n1 | red | Dom Cuv | Cahors | 2018 | Malbec | garde 2022-2030\n"));
    assert!(p.contains("\n2 | white | Autre  | Loire | NM |  | garde None-None\n"));
    assert!(p.contains("Réponds UNIQUEMENT par un JSON : {\"picks\": [{\"wine_id\": <id>,"));
    assert_eq!(prompts[0].1, None);
}

#[tokio::test]
async fn healthz() {
    let a = app();
    let r = a.send("GET", "/healthz", None).await;
    assert_eq!(r.status, StatusCode::OK);
    let v = r.json();
    assert_eq!(v["ok"], json!(true));
    assert_eq!(v["version"].as_str().map(str::len), Some(12));
    assert_eq!(a.send("GET", "/healthz", None).await.json()["version"], v["version"]);
}

#[tokio::test]
async fn ai_disabled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let a = App {
        router: api::router(
            AppState::open(
                dir.path().to_path_buf(),
                Options {
                    auth: AuthMode::None,
                    ai_error: Some("KVE_AI_MODEL manque".into()),
                    ..Options::default()
                },
            )
            .expect("open"),
        ),
        claude: Arc::new(FakeClaude {
            reply: Mutex::new(Ok(String::new())),
            prompts: Mutex::default(),
        }),
        dir,
    };
    a.ok("POST", "/api/wines", json!({"name": "Test", "color": "red"}))
        .await;
    let r = a.send("POST", "/api/ai/pairing", Some(json!({"dish": "magret"}))).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r.json(), json!({"error": "L'IA n'est pas configurée."}));
    // The app still starts and says why the AI is missing.
    let st = a.send("GET", "/api/state", None).await.json();
    assert_eq!(st["ai"], json!(false));
    assert_eq!(st["ai_error"], json!("KVE_AI_MODEL manque"));
}

#[tokio::test]
async fn import_spreadsheet_rows() {
    let a = app();
    let r = a
        .ok(
            "POST",
            "/api/import/wines",
            json!({"wines": [
                {"producer": "Dom A", "name": "Cuvée", "vintage": "2019", "color": "white", "price": "12,50", "quantity": 3},
                {"producer": "Dom B", "quantity": 0},
                {"producer": "Dom C"},
            ]}),
        )
        .await;
    assert_eq!(r, json!({"wines": 3, "bottles": 4}));
    let s = a.state().await;
    assert_eq!(s["wines"].as_array().map(Vec::len), Some(3));
    assert_eq!(s["bottles"].as_array().map(Vec::len), Some(4));
    let a_wine = s["wines"]
        .as_array()
        .and_then(|w| w.iter().find(|w| w["producer"] == "Dom A"))
        .cloned();
    assert_eq!(
        a_wine.map(|w| (w["vintage"].clone(), w["price"].clone())),
        Some((json!(2019), json!(12.5)))
    );

    // An invalid row cancels everything, with its number.
    let r = a
        .send(
            "POST",
            "/api/import/wines",
            Some(json!({"wines": [{"producer": "OK"}, {"producer": "KO", "vintage": "abc"}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.json()["error"].as_str().unwrap_or_default().starts_with("ligne 2 : "));
    assert_eq!(a.state().await["wines"].as_array().map(Vec::len), Some(3));
}

#[tokio::test]
async fn import_native_export_roundtrip() {
    let src = app();
    src.ok(
        "POST",
        "/api/zones",
        json!({"name": "Frigo", "kind": "shelves", "rows": 2, "cols": 3}),
    )
    .await;
    src.ok(
        "POST",
        "/api/wines",
        json!({"producer": "P", "name": "N", "vintage": 2018, "quantity": 2}),
    )
    .await;
    src.ok(
        "POST",
        "/api/wines",
        json!({"producer": "Q", "quantity": 1, "auto_place": false}),
    )
    .await;
    src.ok("POST", "/api/bottles/1/drink", json!({"rating": 15, "notes": "souple"}))
        .await;
    let export = src.state().await;

    let dst = app();
    let r = dst.ok("POST", "/api/import/apogee", export.clone()).await;
    assert_eq!(r, json!({"wines": 2, "bottles": 2, "tastings": 1}));
    let s = dst.state().await;
    // « Casier » exists on both sides: reused; « Frigo » created.
    let zones: Vec<&str> = s["zones"]
        .as_array()
        .map(|z| z.iter().filter_map(|z| z["name"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(zones, ["Casier", "Frigo"]);
    let places = |st: &Value| {
        let mut p: Vec<(Value, Value, Value)> = st["bottles"]
            .as_array()
            .map(|b| {
                b.iter()
                    .map(|b| (b["zone_id"].clone(), b["row"].clone(), b["col"].clone()))
                    .collect()
            })
            .unwrap_or_default();
        p.sort_by_key(|x| format!("{x:?}"));
        p
    };
    assert_eq!(places(&s), places(&export));
    assert_eq!(s["tastings"][0]["notes"], json!("souple"));

    // Importing again: the slots are taken, the new bottles are « to place ».
    dst.ok("POST", "/api/import/apogee", export).await;
    let s = dst.state().await;
    let unplaced = s["bottles"]
        .as_array()
        .map(|b| b.iter().filter(|b| b["zone_id"].is_null()).count());
    assert_eq!(unplaced, Some(3));
    let r = dst.send("POST", "/api/import/apogee", Some(json!({"foo": 1}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn full_export_keeps_gone_bottles_rules_and_slots() {
    let src = app();
    // The default zone made larger, and two zones with the same name.
    src.ok(
        "PUT",
        "/api/zones/1",
        json!({"name": "Casier", "kind": "grid", "rows": 9, "cols": 9}),
    )
    .await;
    for _ in 0..2 {
        src.ok(
            "POST",
            "/api/zones",
            json!({"name": "Mur", "kind": "grid", "rows": 1, "cols": 1}),
        )
        .await;
    }
    let place = |z: i64, r: i64, c: i64| json!({"zone_id": z, "row": r, "col": c});
    src.ok(
        "POST",
        "/api/wines",
        json!({"producer": "P", "quantity": 5, "places": [place(1, 8, 8), place(2, 0, 0), place(3, 0, 0)]}),
    )
    .await;
    src.ok("POST", "/api/bottles/4/drink", json!({"rating": 15})).await;
    src.ok("POST", "/api/bottles/5/drink", json!({"gifted": true})).await;
    src.ok("POST", "/api/stock", json!({"wine_id": 1, "min_qty": 2})).await;
    src.ok("POST", "/api/stock", json!({"color": "red", "min_qty": 6}))
        .await;
    let export = src.ok("GET", "/api/export", Value::Null).await;

    let dst = app();
    dst.ok("POST", "/api/wines", json!({"producer": "Local"})).await;
    dst.ok("DELETE", "/api/bottles/1", Value::Null).await;
    dst.ok("POST", "/api/import/apogee", export.clone()).await;
    let s = dst.state().await;
    let len = |v: &Value| v.as_array().map(Vec::len);
    assert_eq!(len(&s["zones"]), Some(3));
    assert_eq!(s["zones"][0]["rows"], 9);
    let unplaced = s["bottles"]
        .as_array()
        .map(|b| b.iter().filter(|b| b["zone_id"].is_null()).count());
    assert_eq!((len(&s["bottles"]), unplaced), (Some(3), Some(0)));
    let wine = s["wines"]
        .as_array()
        .and_then(|w| w.iter().find(|w| w["producer"] == "P"))
        .cloned()
        .unwrap_or_default();
    assert_eq!(wine["drunk"], 2);
    assert_eq!(len(&s["stock"]), Some(2));
    assert_eq!(s["stock"][0]["wine_id"], wine["id"]);
    // Exported again: the same gone bottles, and the tasting still linked to its own.
    let again = dst.ok("GET", "/api/export", Value::Null).await;
    assert_eq!(again["gone_bottles"][0]["status"], "drunk");
    assert_eq!(again["gone_bottles"][1]["status"], "gifted");
    assert_eq!(
        again["gone_bottles"][0]["removed_at"],
        export["gone_bottles"][0]["removed_at"]
    );
    assert_eq!(again["tastings"][0]["bottle_id"], again["gone_bottles"][0]["id"]);

    // Imported again: the rule about reds is not doubled.
    dst.ok("POST", "/api/import/apogee", export).await;
    let styles = dst.state().await["stock"]
        .as_array()
        .map(|r| r.iter().filter(|r| r["wine_id"].is_null()).count());
    assert_eq!(styles, Some(1));
}

#[tokio::test]
async fn taste_profile_in_state_and_prefs_roundtrip() {
    let a = app();
    let s = a.state().await;
    assert_eq!(s["taste"]["source"], "empty");

    a.ok(
        "POST",
        "/api/wines",
        json!({"producer": "A", "appellation": "Pauillac", "region": "Bordeaux", "price": 40, "quantity": 4}),
    )
    .await;
    for b in 1..=3 {
        a.ok(
            "POST",
            &format!("/api/bottles/{b}/drink"),
            json!({"rating": 17, "date": "2026-01-02"}),
        )
        .await;
    }
    let s = a.state().await;
    assert_eq!(s["taste"]["source"], "journal");
    assert_eq!(s["taste"]["appellations"], json!(["Pauillac"]));
    assert_eq!(s["taste"]["favorites"][0]["label"], "A");

    a.ok(
        "PUT",
        "/api/taste",
        json!({"likes": "Syrah, Jura", "avoids": ["Muscadet"], "colors": ["red", "white"], "budget": "60", "style": "adventurous"}),
    )
    .await;
    let p = &a.state().await["taste"]["prefs"];
    assert_eq!(p["likes"], json!(["Syrah", "Jura"]));
    assert_eq!(p["avoids"], json!(["Muscadet"]));
    assert_eq!(p["colors"], json!(["red", "white"]));
    assert_eq!(p["budget"], 60.0);
    assert_eq!(p["style"], "adventurous");

    // A missing key clears it.
    a.ok("PUT", "/api/taste", json!({"budget": 30})).await;
    let p = &a.state().await["taste"]["prefs"];
    assert_eq!(p["likes"], json!([]));
    assert_eq!(p["style"], Value::Null);

    for bad in [
        json!({"colors": ["blue"]}),
        json!({"style": "wild"}),
        json!({"budget": -1}),
        json!({"likes": 3}),
    ] {
        let r = a.send("PUT", "/api/taste", Some(bad)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn shopping_list_is_generated_and_kept() {
    let a = app();
    a.ok(
        "POST",
        "/api/wines",
        json!({"producer": "Château Batailley", "appellation": "Pauillac", "color": "red", "vintage": 2011, "quantity": 2}),
    )
    .await;
    let s = a.state().await;
    assert_eq!(s["shopping"], json!([]));
    assert_eq!(s["ai_web"], false);

    let items: Vec<Value> = (0..8)
        .map(|i| json!({"appellation": format!("Saint-Julien {i}"), "producers": ["Léoville"], "color": "red", "kind": "safe",
                        "price": "40–60 €", "why": "Proche de ton Batailley.", "drink_from": 2027, "drink_until": 2040}))
        .collect();
    *a.claude.reply.lock().expect("lock") = Ok(format!("Voici : {}", json!({"items": items})));
    let r = a.ok("POST", "/api/shopping", json!({"mode": "taste"})).await;
    assert_eq!(r["ok"], true);
    let prompt = a
        .claude
        .prompts
        .lock()
        .expect("lock")
        .last()
        .map(|p| p.0.clone())
        .unwrap_or_default();
    assert!(prompt.contains("SELON MES GOÛTS"));
    assert!(prompt.contains("Château Batailley · Pauillac · 2011 (red, 2 btl)"));
    assert!(prompt.contains("aucun vin de couleur « white »"));

    let lists = a.state().await["shopping"].clone();
    assert_eq!(lists.as_array().map(Vec::len), Some(1));
    assert_eq!(lists[0]["mode"], "taste");
    assert_eq!(lists[0]["novelties"], false);
    assert_eq!(lists[0]["items"].as_array().map(Vec::len), Some(6));
    assert_eq!(lists[0]["items"][0]["status"], "todo");
    assert_eq!(lists[0]["items"][0]["producers"], "Léoville");

    // The next prompt does not propose the same wines again.
    a.ok("POST", "/api/shopping", json!({"mode": "discovery", "distance": 3}))
        .await;
    let prompt = a
        .claude
        .prompts
        .lock()
        .expect("lock")
        .last()
        .map(|p| p.0.clone())
        .unwrap_or_default();
    assert!(prompt.contains("DÉCOUVERTE") && prompt.contains("totalement"));
    assert!(prompt.contains("- Saint-Julien 0 · Léoville"));
    assert_eq!(a.state().await["shopping"][0]["distance"], 3);

    // Bad mode, novelties without web search, unusable answer.
    let r = a.send("POST", "/api/shopping", Some(json!({"mode": "random"}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = a
        .send(
            "POST",
            "/api/shopping",
            Some(json!({"mode": "taste", "novelties": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    *a.claude.reply.lock().expect("lock") = Ok("{\"items\": []}".into());
    let r = a.send("POST", "/api/shopping", Some(json!({"mode": "taste"}))).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(a.state().await["shopping"].as_array().map(Vec::len), Some(2));
}

#[tokio::test]
async fn shopping_items_statuses() {
    let a = app();
    a.reply(
        &json!({"items": [{"appellation": "Bandol", "color": "red"}, {"appellation": "Muscadet", "color": "white"}]})
            .to_string(),
    );
    a.ok("POST", "/api/shopping", json!({"mode": "taste"})).await;
    let items = a.state().await["shopping"][0]["items"].clone();
    let (bandol, muscadet) = (
        items[0]["id"].as_i64().unwrap_or(0),
        items[1]["id"].as_i64().unwrap_or(0),
    );

    // « Not for me »: kept, and the next prompt avoids it.
    a.ok(
        "PUT",
        &format!("/api/shopping/items/{muscadet}"),
        json!({"status": "no"}),
    )
    .await;
    a.ok("POST", "/api/shopping", json!({"mode": "taste"})).await;
    let prompt = a
        .claude
        .prompts
        .lock()
        .expect("lock")
        .last()
        .map(|p| p.0.clone())
        .unwrap_or_default();
    let rejected = prompt
        .split("Écartés")
        .nth(1)
        .and_then(|r| r.split("Règles").next())
        .unwrap_or_default();
    assert!(rejected.contains("- Muscadet"));
    assert!(!rejected.contains("Bandol"));

    // Bought: linked to the wine added to the cellar.
    let w = a
        .ok("POST", "/api/wines", json!({"appellation": "Bandol", "quantity": 1}))
        .await;
    a.ok(
        "PUT",
        &format!("/api/shopping/items/{bandol}"),
        json!({"status": "bought", "wine_id": w["id"]}),
    )
    .await;
    let lists = a.state().await["shopping"].clone();
    let first = &lists[1]["items"];
    assert_eq!(first[0]["status"], "bought");
    assert_eq!(first[0]["wine_id"], w["id"]);
    assert_eq!(first[1]["status"], "no");

    // Back to « to buy » unlinks the wine; deleting the wine unlinks it too.
    a.ok(
        "PUT",
        &format!("/api/shopping/items/{bandol}"),
        json!({"status": "todo", "wine_id": w["id"]}),
    )
    .await;
    assert_eq!(a.state().await["shopping"][1]["items"][0]["wine_id"], Value::Null);
    a.ok(
        "PUT",
        &format!("/api/shopping/items/{bandol}"),
        json!({"status": "bought", "wine_id": w["id"]}),
    )
    .await;
    a.ok("DELETE", &format!("/api/wines/{}", w["id"]), json!({})).await;
    assert_eq!(a.state().await["shopping"][1]["items"][0]["wine_id"], Value::Null);

    for (path, body, code) in [
        (
            format!("/api/shopping/items/{bandol}"),
            json!({"status": "maybe"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            format!("/api/shopping/items/{bandol}"),
            json!({"status": "bought", "wine_id": 999}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/api/shopping/items/999".to_string(),
            json!({"status": "no"}),
            StatusCode::NOT_FOUND,
        ),
    ] {
        assert_eq!(a.send("PUT", &path, Some(body)).await.status, code);
    }
}

#[tokio::test]
async fn native_import_restores_shopping_lists_and_prefs() {
    let src = app();
    src.reply(&json!({"items": [{"appellation": "Bandol", "color": "red"}, {"appellation": "Muscadet"}, {"name": "Cuvée X"}]}).to_string());
    src.ok("POST", "/api/shopping", json!({"mode": "discovery", "distance": 1}))
        .await;
    let items = src.state().await["shopping"][0]["items"].clone();
    let w = src
        .ok("POST", "/api/wines", json!({"appellation": "Bandol", "quantity": 1}))
        .await;
    src.ok(
        "PUT",
        &format!("/api/shopping/items/{}", items[0]["id"]),
        json!({"status": "bought", "wine_id": w["id"]}),
    )
    .await;
    src.ok(
        "PUT",
        &format!("/api/shopping/items/{}", items[1]["id"]),
        json!({"status": "no"}),
    )
    .await;
    src.ok("PUT", "/api/taste", json!({"likes": "Jura", "budget": 50}))
        .await;
    let export = src.state().await;

    let dst = app();
    // Something already there: the imported wine gets a new id.
    dst.ok("POST", "/api/wines", json!({"producer": "Local", "quantity": 1}))
        .await;
    dst.ok("POST", "/api/import/apogee", export).await;
    let s = dst.state().await;
    let l = &s["shopping"][0];
    assert_eq!(l["mode"], "discovery");
    assert_eq!(l["distance"], 1);
    let it = &l["items"];
    assert_eq!(it.as_array().map(Vec::len), Some(3));
    assert_eq!(it[0]["status"], "bought");
    let bandol = s["wines"]
        .as_array()
        .and_then(|ws| ws.iter().find(|w| w["appellation"] == "Bandol"))
        .cloned();
    assert_eq!(it[0]["wine_id"], bandol.map_or(Value::Null, |b| b["id"].clone()));
    assert_ne!(it[0]["wine_id"], w["id"]);
    assert_eq!(it[1]["status"], "no");
    assert_eq!(it[2]["name"], "Cuvée X");
    assert_eq!(s["taste"]["prefs"]["likes"], json!(["Jura"]));
    assert_eq!(s["taste"]["prefs"]["budget"], 50.0);
}

#[tokio::test]
async fn stock_rules_count_and_crud() {
    let a = app();
    let y = year();
    let chablis = a
        .ok(
            "POST",
            "/api/wines",
            json!({"appellation": "Chablis", "color": "white", "quantity": 1, "drink_from": y - 1, "drink_until": y + 4}),
        )
        .await;
    a.ok(
        "POST",
        "/api/wines",
        json!({"appellation": "Gigondas", "color": "red", "quantity": 3, "drink_from": y + 3, "drink_until": y + 12}),
    )
    .await;

    let r1 = a
        .ok("POST", "/api/stock", json!({"appellation": "chablis", "min_qty": 2}))
        .await;
    a.ok(
        "POST",
        "/api/stock",
        json!({"color": "red", "ready_only": true, "min_qty": 2}),
    )
    .await;
    a.ok("POST", "/api/stock", json!({"wine_id": chablis["id"], "min_qty": 1}))
        .await;
    // Same wine again: the quantity is updated, no second rule.
    a.ok("POST", "/api/stock", json!({"wine_id": chablis["id"], "min_qty": 3}))
        .await;

    let s = a.state().await["stock"].clone();
    assert_eq!(s.as_array().map(Vec::len), Some(3));
    assert_eq!((s[0]["have"].clone(), s[0]["min_qty"].clone()), (json!(1), json!(2)));
    // The Gigondas is not ready yet.
    assert_eq!(s[1]["have"], 0);
    assert_eq!((s[2]["have"].clone(), s[2]["min_qty"].clone()), (json!(1), json!(3)));

    a.ok(
        "PUT",
        &format!("/api/stock/{}", r1["id"]),
        json!({"appellation": "Chablis", "min_qty": 1}),
    )
    .await;
    assert_eq!(a.state().await["stock"][0]["min_qty"], 1);
    a.ok("DELETE", &format!("/api/stock/{}", r1["id"]), json!({})).await;
    assert_eq!(a.state().await["stock"].as_array().map(Vec::len), Some(2));

    // Deleting the wine deletes its rule.
    a.ok("DELETE", &format!("/api/wines/{}", chablis["id"]), json!({}))
        .await;
    assert_eq!(a.state().await["stock"].as_array().map(Vec::len), Some(1));

    for (m, path, body, code) in [
        ("POST", "/api/stock", json!({"min_qty": 2}), StatusCode::BAD_REQUEST),
        (
            "POST",
            "/api/stock",
            json!({"wine_id": 999, "min_qty": 2}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "PUT",
            "/api/stock/999",
            json!({"color": "red", "min_qty": 2}),
            StatusCode::NOT_FOUND,
        ),
    ] {
        assert_eq!(a.send(m, path, Some(body)).await.status, code);
    }
}

#[tokio::test]
async fn shopping_list_refill_replaces_rejected() {
    let a = app();
    let six: Vec<Value> = (1..=6).map(|i| json!({"appellation": format!("A{i}")})).collect();
    a.reply(&json!({"items": six}).to_string());
    a.ok("POST", "/api/shopping", json!({"mode": "taste"})).await;
    let list = a.state().await["shopping"][0].clone();
    // Complete list: nothing to replace.
    let r = a
        .send("POST", &format!("/api/shopping/{}/refill", list["id"]), Some(json!({})))
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    for it in &list["items"].as_array().cloned().unwrap_or_default()[..2] {
        a.ok(
            "PUT",
            &format!("/api/shopping/items/{}", it["id"]),
            json!({"status": "no"}),
        )
        .await;
    }
    // The model proposes a rejected wine again and more than asked: two new ones are kept.
    a.reply(
        &json!({"items": [{"appellation": "a1"}, {"appellation": "B1"}, {"appellation": "B1 "}, {"appellation": "B2"}, {"appellation": "B3"}]})
            .to_string(),
    );
    let r = a
        .ok("POST", &format!("/api/shopping/{}/refill", list["id"]), json!({}))
        .await;
    assert_eq!(r["added"], 2);
    let last = a
        .claude
        .prompts
        .lock()
        .expect("lock")
        .last()
        .map(|p| p.0.clone())
        .unwrap_or_default();
    assert!(last.contains("Propose-moi 2 vins"));
    let s = a.state().await;
    assert_eq!(s["shopping"].as_array().map(Vec::len), Some(1));
    let items = s["shopping"][0]["items"].as_array().cloned().unwrap_or_default();
    assert_eq!(items.len(), 8);
    assert_eq!(items[0]["status"], "no");
    assert_eq!(
        (items[6]["appellation"].clone(), items[7]["appellation"].clone()),
        (json!("B1"), json!("B2"))
    );

    let r = a.send("POST", "/api/shopping/999/refill", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn currency_is_chosen_in_the_app() {
    let a = app();
    assert_eq!(a.state().await["currency"], "EUR");
    for bad in [
        json!({}),
        json!({"currency": "chf"}),
        json!({"currency": "CHFR"}),
        json!({"currency": 3}),
    ] {
        assert_eq!(
            a.send("PUT", "/api/settings", Some(bad)).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    a.ok("PUT", "/api/settings", json!({"currency": "CHF"})).await;
    assert_eq!(a.state().await["currency"], "CHF");
    a.reply(&json!({"items": [{"appellation": "Fendant"}]}).to_string());
    a.ok("POST", "/api/shopping", json!({"mode": "taste"})).await;
    let prompt = a
        .claude
        .prompts
        .lock()
        .expect("lock")
        .last()
        .map(|p| p.0.clone())
        .unwrap_or_default();
    assert!(prompt.contains("25–35 CHF") && !prompt.contains('€'));
}

#[tokio::test]
async fn ai_is_set_up_in_the_app() {
    const KEY: &str = "sk-very-secret-key-a1b2";
    let a = app();
    let (url, seen) = fake_api().await;
    let settings = json!({"provider": "openai_compat", "base_url": url, "model": "m", "api_key": KEY});

    // Testing saves nothing.
    a.ok("POST", "/api/ai/settings/test", settings.clone()).await;
    assert_eq!(*seen.lock().expect("lock"), [format!("Bearer {KEY}")]);
    assert!(!a.dir.path().join("ai.json").exists());

    let saved = a.ok("PUT", "/api/ai/settings", settings).await;
    assert_eq!(saved["key_hint"], "a1b2");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(a.dir.path().join("ai.json")).expect("ai.json");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    }
    // Used at once, without a restart: the AI of the start is not asked any more.
    a.send("POST", "/api/shopping", Some(json!({"mode": "taste"}))).await;
    assert_eq!(seen.lock().expect("lock").len(), 2);
    assert!(a.claude.prompts.lock().expect("lock").is_empty());

    // The key never comes back, nor does it go in the export or the backups.
    for path in ["/api/ai/settings", "/api/state", "/api/export"] {
        let r = a.send("GET", path, None).await;
        assert_eq!(r.status, StatusCode::OK);
        assert!(!String::from_utf8_lossy(&r.body).contains(KEY), "{path}");
    }
    let conn = rusqlite::Connection::open(a.dir.path().join("cave.db")).expect("db");
    let tar = kve::backup::run(&conn, a.dir.path(), "2026-01-01")
        .expect("backup")
        .expect("archive");
    let tar = std::fs::read(tar).expect("tar");
    assert!(!tar.windows(KEY.len()).any(|w| w == KEY.as_bytes()));

    // An empty key keeps the saved one, for the same address only.
    a.ok(
        "PUT",
        "/api/ai/settings",
        json!({"provider": "openai_compat", "base_url": url, "model": "m2"}),
    )
    .await;
    let (elsewhere, seen) = fake_api().await;
    a.ok(
        "POST",
        "/api/ai/settings/test",
        json!({"provider": "openai_compat", "base_url": elsewhere, "model": "m"}),
    )
    .await;
    assert_eq!(*seen.lock().expect("lock"), [""]);
    let loaded = kve::ai_settings::AiSettings::load(a.dir.path())
        .expect("load")
        .expect("settings");
    assert_eq!(
        (loaded.api_key.as_deref(), loaded.model.as_deref()),
        (Some(KEY), Some("m2"))
    );

    for bad in [
        json!({}),
        json!({"provider": "deepseek"}),
        json!({"provider": "anthropic"}),
        json!({"provider": "openai_compat", "model": "m"}),
        json!({"provider": "openai_compat", "base_url": "file:///etc", "model": "m"}),
        json!({"provider": "openai_compat", "base_url": url}),
    ] {
        assert_eq!(
            a.send("PUT", "/api/ai/settings", Some(bad)).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    a.ok("PUT", "/api/ai/settings", json!({"provider": "none"})).await;
    assert_eq!(a.state().await["ai"], json!(false));
    assert!(
        !std::fs::read_to_string(a.dir.path().join("ai.json"))
            .expect("ai.json")
            .contains(KEY)
    );
}

#[tokio::test]
async fn ai_from_the_variables_is_read_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let opts = Options {
        auth: AuthMode::None,
        ai_from_env: true,
        ..Options::default()
    };
    let router = api::router(AppState::open(dir.path().to_path_buf(), opts).expect("open"));
    let req = Request::put("/api/ai/settings")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"provider": "none"}"#))
        .expect("request");
    assert_eq!(
        router.oneshot(req).await.expect("response").status(),
        StatusCode::BAD_REQUEST
    );
    assert!(!dir.path().join("ai.json").exists());
}

#[tokio::test]
async fn tidy_guides_one_move_at_a_time() {
    let a = app();
    for (color, region) in [
        ("red", "Bordeaux"),
        ("white", "Loire"),
        ("red", "Bordeaux"),
        ("white", "Loire"),
    ] {
        a.ok(
            "POST",
            "/api/wines",
            json!({"name": region, "color": color, "region": region, "quantity": 1}),
        )
        .await;
    }
    // Red and white one after the other, on the first row.
    for id in 1..=4 {
        a.ok("POST", &format!("/api/bottles/{id}/move"), json!({"zone_id": null}))
            .await;
    }
    for id in 1..=4 {
        a.ok(
            "POST",
            &format!("/api/bottles/{id}/move"),
            json!({"zone_id": 1, "row": 0, "col": id - 1}),
        )
        .await;
    }
    let before = a.state().await["bottles"].clone();
    let mut left = usize::MAX;
    loop {
        let plan = a.ok("POST", "/api/tidy", json!({})).await;
        let moves = plan["moves"].as_array().expect("moves").clone();
        if left == usize::MAX {
            assert!(!moves.is_empty());
            assert_eq!(a.state().await["bottles"], before, "looking at the plan moves nothing");
        }
        assert!(moves.len() < left);
        left = moves.len();
        let Some(m) = moves.first() else { break };
        a.ok("POST", &format!("/api/bottles/{}/move", m["bottle_id"]), m.clone())
            .await;
    }
    assert!(
        a.state().await["bottles"]
            .as_array()
            .expect("bottles")
            .iter()
            .all(|b| b["zone_id"] == 1)
    );
}

#[tokio::test]
async fn each_zone_has_its_own_order() {
    let a = app();
    a.ok(
        "POST",
        "/api/zones",
        json!({"name": "Frigo", "kind": "shelves", "rows": 2, "cols": 3}),
    )
    .await;
    for bad in [
        json!({}),
        json!({"by": ["price"]}),
        json!({"by": ["color", "color"]}),
        json!({"by": [1]}),
    ] {
        assert_eq!(
            a.send("PUT", "/api/zones/2/order", Some(bad)).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    let r = a
        .send("PUT", "/api/zones/99/order", Some(json!({"by": ["color"]})))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    a.ok("PUT", "/api/zones/2/order", json!({"by": ["stage", "color"]}))
        .await;

    // To drink in ten years, then now, side by side in both zones.
    let y = year();
    for (from, until) in [(y + 10, y + 20), (y - 5, y - 1), (y + 10, y + 20), (y - 5, y - 1)] {
        a.ok(
            "POST",
            "/api/wines",
            json!({"name": from, "color": "red", "drink_from": from, "drink_until": until, "quantity": 1}),
        )
        .await;
    }
    for (id, zone, col) in [(1, 2, 0), (2, 2, 1), (3, 1, 0), (4, 1, 1)] {
        a.ok(
            "POST",
            &format!("/api/bottles/{id}/move"),
            json!({"zone_id": zone, "row": 0, "col": col}),
        )
        .await;
    }
    let plan = a.ok("POST", "/api/tidy", json!({})).await;
    assert_eq!(
        plan["moves"],
        json!([{"bottle_id": 2, "zone_id": 2, "row": 0, "col": 0}, {"bottle_id": 1, "zone_id": 2, "row": 1, "col": 0}])
    );

    // Once the first bottle is moved the zone is sorted, but the plan announced is followed to its end.
    a.ok("POST", "/api/bottles/2/move", json!({"zone_id": 2, "row": 0, "col": 0}))
        .await;
    assert_eq!(a.ok("POST", "/api/tidy", json!({})).await["moves"], json!([]));
    assert_eq!(
        a.ok("POST", "/api/tidy", json!({"started": [2]})).await["moves"][0]["row"],
        1
    );

    // The order goes with the export.
    let export = a.send("GET", "/api/export", None).await.json();
    let b = app();
    b.ok("POST", "/api/import/apogee", export).await;
    assert_eq!(b.state().await["zones"][1]["sort_by"], "stage,color");
    a.ok("PUT", "/api/zones/2/order", json!({"by": []})).await;
    assert_eq!(a.state().await["zones"][1]["sort_by"], Value::Null);
}

#[tokio::test]
async fn impossible_years_are_refused() {
    let a = app();
    for field in ["vintage", "drink_from", "drink_peak", "drink_until"] {
        for year in [json!(9_000_000_000_000_000_i64), json!(-1), json!("10000")] {
            let mut wine = json!({"producer": "X", "quantity": 0});
            wine[field] = year;
            let r = a.send("POST", "/api/wines", Some(wine.clone())).await;
            assert_eq!(r.status, StatusCode::BAD_REQUEST, "{wine}");
            for (path, body) in [
                ("/api/import/wines", json!({"wines": [wine]})),
                ("/api/import/apogee", json!({"wines": [wine]})),
            ] {
                assert_eq!(a.send("POST", path, Some(body)).await.status, StatusCode::BAD_REQUEST);
            }
        }
    }
    a.ok(
        "POST",
        "/api/wines",
        json!({"producer": "Vieux", "vintage": 1865, "drink_until": 2100}),
    )
    .await;
}

/// The whole import holds the only database lock: it must stay short.
#[tokio::test]
async fn imports_are_bounded() {
    let a = app();
    let rows = |n: usize, quantity: i64| vec![json!({"producer": "X", "quantity": quantity}); n];
    let many = |n: usize| vec![json!({}); n];
    for (path, body) in [
        ("/api/import/wines", json!({"wines": rows(MAX_ROWS + 1, 0)})),
        ("/api/import/wines", json!({"wines": rows(MAX_ROWS, 120)})),
        ("/api/import/apogee", json!({"wines": many(MAX_ENTRIES + 1)})),
        (
            "/api/import/apogee",
            json!({"wines": [{}], "bottles": many(MAX_ENTRIES + 1)}),
        ),
        (
            "/api/import/apogee",
            json!({"wines": [{}], "zones": many(MAX_ZONES + 1)}),
        ),
        (
            "/api/import/apogee",
            json!({"wines": [{}], "stock": many(MAX_ZONES + 1)}),
        ),
    ] {
        let r = a.send("POST", path, Some(body)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
        assert_eq!(
            r.json()["error"],
            json!("fichier trop gros : importe-le en plusieurs fois")
        );
    }
    assert_eq!(a.state().await["wines"], json!([]));
}

#[cfg(unix)]
#[tokio::test]
async fn database_and_backups_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let mode = |name: &str| {
        let meta = std::fs::metadata(dir.path().join(name)).expect(name);
        meta.permissions().mode() & 0o777
    };
    let open = || AppState::open(dir.path().to_path_buf(), Options::default()).expect("open");
    // Those of an older Kve are closed too.
    open().backup().expect("backup");
    for (name, old) in [("cave.db", 0o644), ("backups", 0o755)] {
        std::fs::set_permissions(dir.path().join(name), std::fs::Permissions::from_mode(old)).expect("chmod");
    }
    open().backup().expect("backup");
    assert_eq!((mode("cave.db"), mode("backups")), (0o600, 0o700));
}
