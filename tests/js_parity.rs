//! Compare `domain::maturity` et `domain::guess_garde` aux sorties des fonctions du front.
//! Fixture générée par `node tests/fixtures/gen_js_fixtures.js > tests/fixtures/js_domain.json`.

use apogee::domain::{GardeInput, guess_garde, maturity};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/js_domain.json")).expect("fixture JSON valide")
}

#[test]
fn maturity_matches_js() {
    let fx = fixture();
    let cases = fx["maturity"].as_array().expect("tableau maturity");
    assert!(cases.len() > 1000);
    for c in cases {
        let got = maturity(
            c["from"].as_i64(),
            c["peak"].as_i64(),
            c["until"].as_i64(),
            c["year"].as_i64().unwrap_or(0),
        );
        assert_eq!(got.as_str(), c["out"], "cas {c}");
    }
}

#[test]
fn garde_matches_js() {
    let fx = fixture();
    let cases = fx["garde"].as_array().expect("tableau garde");
    assert!(cases.len() > 2000);
    for c in cases {
        let w = GardeInput {
            color: c["color"].as_str().unwrap_or_default(),
            vintage: c["vintage"].as_i64(),
            appellation: c["appellation"].as_str(),
            region: c["region"].as_str(),
            name: c["name"].as_str(),
            grapes: c["grapes"].as_str(),
        };
        let g = guess_garde(&w, c["year"].as_i64().unwrap_or(0));
        let out = &c["out"];
        assert_eq!(
            (g.drink_from, g.drink_peak, g.drink_until),
            (
                out["drink_from"].as_i64().unwrap_or(-1),
                out["drink_peak"].as_i64().unwrap_or(-1),
                out["drink_until"].as_i64().unwrap_or(-1)
            ),
            "cas {c}"
        );
    }
}
