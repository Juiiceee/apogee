//! Minimum stock (#49): « always keep 2 Chablis », « at least 6 reds ready to drink ».
//! A rule targets one wine, or a style (appellation, region, colour); every criterion given must match.

use serde_json::{Map, Value, json};

use crate::compat::{get, py_int, strip_truncate, truthy};
use crate::domain::{self, Maturity};
use crate::error::ApiError;

pub struct Rule {
    pub id: i64,
    pub wine_id: Option<i64>,
    pub appellation: Option<String>,
    pub region: Option<String>,
    pub color: Option<String>,
    pub ready_only: bool,
    pub min_qty: i64,
}

/// A wine with its bottles in the cellar.
pub struct Stocked {
    pub id: i64,
    pub appellation: Option<String>,
    pub region: Option<String>,
    pub color: String,
    pub drink_from: Option<i64>,
    pub drink_peak: Option<i64>,
    pub drink_until: Option<i64>,
    pub n: i64,
}

fn same(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (None, _) => true,
        (Some(want), Some(have)) => want.trim().to_lowercase() == have.trim().to_lowercase(),
        (Some(_), None) => false,
    }
}

/// « Ready » as on the home page: ready, at its peak, or to drink soon (not past it).
fn ready(w: &Stocked, year: i64) -> bool {
    matches!(
        domain::maturity(w.drink_from, w.drink_peak, w.drink_until, year),
        Maturity::Ready | Maturity::Peak | Maturity::Soon
    )
}

impl Rule {
    pub fn matches(&self, w: &Stocked, year: i64) -> bool {
        let target = match self.wine_id {
            Some(id) => w.id == id,
            None => {
                same(&self.appellation, &w.appellation)
                    && same(&self.region, &w.region)
                    && self.color.as_deref().is_none_or(|c| c == w.color)
            }
        };
        target && (!self.ready_only || ready(w, year))
    }

    /// Bottles in the cellar that count for this rule.
    pub fn have(&self, wines: &[Stocked], year: i64) -> i64 {
        wines.iter().filter(|w| self.matches(w, year)).map(|w| w.n).sum()
    }

    pub fn to_json(&self, have: i64) -> Value {
        json!({
            "id": self.id, "wine_id": self.wine_id, "appellation": self.appellation, "region": self.region,
            "color": self.color, "ready_only": self.ready_only, "min_qty": self.min_qty, "have": have,
        })
    }
}

/// A rule from the request body (`POST` / `PUT /api/stock`), validated. `id` is set by the caller.
pub fn parse(body: &Map<String, Value>) -> Result<Rule, ApiError> {
    let text = |k: &str| -> Result<Option<String>, ApiError> {
        match get(body, k) {
            Value::Null => Ok(None),
            Value::String(s) => {
                let s = strip_truncate(s, 120);
                Ok((!s.is_empty()).then_some(s))
            }
            _ => Err(ApiError::bad(format!("« {k} » invalide"))),
        }
    };
    let wine_id = match get(body, "wine_id") {
        Value::Null => None,
        v => Some(py_int(v)?),
    };
    let color = text("color")?;
    if color.as_deref().is_some_and(|c| !domain::is_color(c)) {
        return Err(ApiError::bad("couleur inconnue"));
    }
    let rule = Rule {
        id: 0,
        wine_id,
        // A rule on one wine ignores the style criteria.
        appellation: if wine_id.is_some() { None } else { text("appellation")? },
        region: if wine_id.is_some() { None } else { text("region")? },
        color: if wine_id.is_some() { None } else { color },
        ready_only: truthy(get(body, "ready_only")),
        min_qty: py_int(get(body, "min_qty"))?,
    };
    if !(1..=999).contains(&rule.min_qty) {
        return Err(ApiError::bad("quantité minimale invalide"));
    }
    if rule.wine_id.is_none() && rule.appellation.is_none() && rule.region.is_none() && rule.color.is_none() {
        return Err(ApiError::bad(
            "règle vide : un vin, une appellation, une région ou une couleur",
        ));
    }
    Ok(rule)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wine(id: i64, app: &str, region: &str, color: &str, window: (i64, i64), n: i64) -> Stocked {
        Stocked {
            id,
            appellation: Some(app.into()),
            region: Some(region.into()),
            color: color.into(),
            drink_from: Some(window.0),
            drink_peak: None,
            drink_until: Some(window.1),
            n,
        }
    }

    fn rule(wine_id: Option<i64>, app: Option<&str>, color: Option<&str>, ready_only: bool) -> Rule {
        Rule {
            id: 1,
            wine_id,
            appellation: app.map(String::from),
            region: None,
            color: color.map(String::from),
            ready_only,
            min_qty: 2,
        }
    }

    #[test]
    fn counts_by_wine_style_and_maturity() {
        let ws = [
            wine(1, "Chablis", "Bourgogne", "white", (2024, 2030), 1),
            wine(2, "chablis ", "Bourgogne", "white", (2028, 2035), 2),
            wine(3, "Pauillac", "Bordeaux", "red", (2020, 2032), 4),
            wine(4, "Gigondas", "Rhône", "red", (2030, 2040), 3),
        ];
        assert_eq!(rule(Some(1), None, None, false).have(&ws, 2026), 1);
        // Case and spaces do not matter.
        assert_eq!(rule(None, Some("Chablis"), None, false).have(&ws, 2026), 3);
        assert_eq!(rule(None, Some("Chablis"), None, true).have(&ws, 2026), 1);
        assert_eq!(rule(None, None, Some("red"), false).have(&ws, 2026), 7);
        assert_eq!(rule(None, None, Some("red"), true).have(&ws, 2026), 4);
        assert_eq!(rule(None, Some("Chablis"), Some("red"), false).have(&ws, 2026), 0);
    }

    #[test]
    fn parse_validates() {
        let ok = |v: Value| parse(v.as_object().unwrap_or(&Map::new()));
        let r = ok(json!({"appellation": " Chablis ", "min_qty": "2"})).expect("valid");
        assert_eq!((r.appellation.as_deref(), r.min_qty), (Some("Chablis"), 2));
        let r = ok(json!({"wine_id": 3, "appellation": "ignored", "min_qty": 1})).expect("valid");
        assert_eq!((r.wine_id, r.appellation), (Some(3), None));
        for bad in [
            json!({"min_qty": 2}),
            json!({"color": "blue", "min_qty": 2}),
            json!({"color": "red", "min_qty": 0}),
            json!({"color": "red"}),
            json!({"appellation": 3, "min_qty": 2}),
        ] {
            assert!(ok(bad).is_err());
        }
    }
}
