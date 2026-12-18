//! Taste profile computed locally from the journal (or the cellar when little is rated).
//! No AI call: this is the base the shopping-list generation (#48) sends to the model.

use std::collections::HashMap;

use serde_json::{Value, json};

/// Below this many rated tastings, the profile falls back on the cellar's contents.
pub const MIN_RATED: usize = 3;
/// A rating at or below this is a « not for me »; above it counts as liking.
const NEUTRAL: f64 = 12.0;
const TOP: usize = 4;

pub struct Tasted {
    pub wine_id: i64,
    pub label: String,
    pub color: String,
    pub appellation: Option<String>,
    pub region: Option<String>,
    pub grapes: Option<String>,
    pub rating: f64,
}

pub struct Stocked {
    pub color: String,
    pub appellation: Option<String>,
    pub region: Option<String>,
    pub grapes: Option<String>,
    pub in_cellar: i64,
    pub price: Option<f64>,
}

/// What the user said about their tastes (« Ajuster »). Every field is optional.
#[derive(Default)]
pub struct Prefs {
    pub likes: Vec<String>,
    pub avoids: Vec<String>,
    pub colors: Vec<String>,
    pub budget: Option<f64>,
    pub style: Option<String>,
}

impl Prefs {
    pub fn to_json(&self) -> Value {
        json!({"likes": self.likes, "avoids": self.avoids, "colors": self.colors, "budget": self.budget, "style": self.style})
    }
}

/// Splits a free-text list (« Syrah, Grenache / Mourvèdre ») into trimmed, non-empty items.
pub fn split_list(s: &str) -> Vec<String> {
    s.split([',', '/', ';', '&', '+'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}

/// Score per name, case-insensitive; the first spelling met is the one shown.
#[derive(Default)]
struct Tally {
    by_key: HashMap<String, (String, f64, f64, usize)>, // display, weighted score, rating sum, count
}

impl Tally {
    fn add(&mut self, name: &str, weight: f64, rating: f64) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let e = self
            .by_key
            .entry(name.to_lowercase())
            .or_insert_with(|| (name.to_owned(), 0.0, 0.0, 0));
        e.1 += weight;
        e.2 += rating;
        e.3 += 1;
    }

    /// Positive scores, best first (ties by name, for a stable output).
    fn top(&self) -> Vec<String> {
        let mut v: Vec<_> = self.by_key.values().filter(|e| e.1 > 0.0).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.into_iter().take(TOP).map(|e| e.0.clone()).collect()
    }

    /// Names whose average rating is « not for me ».
    fn disliked(&self) -> Vec<(String, f64)> {
        self.by_key
            .values()
            .filter(|e| e.3 > 0 && e.2 / e.3 as f64 <= NEUTRAL)
            .map(|e| (e.0.clone(), e.2 / e.3 as f64))
            .collect()
    }
}

/// Nearest-rank percentile of sorted values.
fn percentile(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    Some(sorted[rank - 1])
}

pub fn profile(tasted: &[Tasted], stocked: &[Stocked], prefs: &Prefs) -> Value {
    let rated = tasted.len();
    let from_journal = rated >= MIN_RATED;
    let (mut app, mut reg, mut gr, mut col) = (Tally::default(), Tally::default(), Tally::default(), Tally::default());

    if from_journal {
        for t in tasted {
            let w = t.rating - NEUTRAL;
            app.add(t.appellation.as_deref().unwrap_or(""), w, t.rating);
            reg.add(t.region.as_deref().unwrap_or(""), w, t.rating);
            col.add(&t.color, w, t.rating);
            for g in split_list(t.grapes.as_deref().unwrap_or("")) {
                gr.add(&g, w, t.rating);
            }
        }
    } else {
        for s in stocked.iter().filter(|s| s.in_cellar > 0) {
            let w = s.in_cellar as f64;
            app.add(s.appellation.as_deref().unwrap_or(""), w, 0.0);
            reg.add(s.region.as_deref().unwrap_or(""), w, 0.0);
            col.add(&s.color, w, 0.0);
            for g in split_list(s.grapes.as_deref().unwrap_or("")) {
                gr.add(&g, w, 0.0);
            }
        }
    }

    // Styles set aside: appellations and grapes rated « not for me », worst first.
    let mut avoid: Vec<(String, f64)> = if from_journal {
        let mut d = app.disliked();
        d.extend(gr.disliked());
        d
    } else {
        Vec::new()
    };
    avoid.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let avoid: Vec<String> = avoid.into_iter().take(TOP).map(|a| a.0).collect();

    let mut prices: Vec<f64> = stocked.iter().filter_map(|s| s.price).filter(|p| *p > 0.0).collect();
    prices.sort_by(f64::total_cmp);
    let price = match (percentile(&prices, 0.5), percentile(&prices, 0.8)) {
        (Some(median), Some(high)) => json!({"median": median, "high": high}),
        _ => Value::Null,
    };

    // Favourites: best rating per wine, 16/20 and up.
    let mut best: HashMap<i64, &Tasted> = HashMap::new();
    for t in tasted.iter().filter(|t| t.rating >= 16.0) {
        let e = best.entry(t.wine_id).or_insert(t);
        if t.rating > e.rating {
            *e = t;
        }
    }
    let mut fav: Vec<&Tasted> = best.into_values().collect();
    fav.sort_by(|a, b| b.rating.total_cmp(&a.rating).then_with(|| a.label.cmp(&b.label)));
    let favorites: Vec<Value> = fav
        .into_iter()
        .take(3)
        .map(|t| json!({"wine_id": t.wine_id, "label": t.label, "rating": t.rating}))
        .collect();

    let source = if from_journal {
        "journal"
    } else if stocked.iter().any(|s| s.in_cellar > 0) {
        "cellar"
    } else {
        "empty"
    };
    json!({
        "source": source,
        "rated": rated,
        "regions": reg.top(),
        "appellations": app.top(),
        "grapes": gr.top(),
        "colors": col.top(),
        "avoid": avoid,
        "price": price,
        "favorites": favorites,
        "prefs": prefs.to_json(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tasted(id: i64, app: &str, region: &str, grapes: &str, color: &str, rating: f64) -> Tasted {
        Tasted {
            wine_id: id,
            label: format!("Vin {id}"),
            color: color.into(),
            appellation: Some(app.into()),
            region: Some(region.into()),
            grapes: Some(grapes.into()),
            rating,
        }
    }

    fn stocked(app: &str, region: &str, color: &str, n: i64, price: Option<f64>) -> Stocked {
        Stocked {
            color: color.into(),
            appellation: Some(app.into()),
            region: Some(region.into()),
            grapes: None,
            in_cellar: n,
            price,
        }
    }

    #[test]
    fn journal_profile_weighs_by_rating() {
        let t = vec![
            tasted(1, "Pauillac", "Bordeaux", "Cabernet Sauvignon, Merlot", "red", 17.0),
            tasted(2, "Pauillac", "Bordeaux", "Cabernet Sauvignon", "red", 16.0),
            tasted(3, "Vouvray", "Loire", "Chenin blanc", "white", 15.0),
            tasted(4, "Muscadet", "loire", "Melon de Bourgogne", "white", 10.0),
        ];
        let p = profile(&t, &[], &Prefs::default());
        assert_eq!(p["source"], "journal");
        assert_eq!(p["rated"], 4);
        assert_eq!(p["appellations"], json!(["Pauillac", "Vouvray"]));
        // « Loire » and « loire » are one region: 15 − 12 + 10 − 12 = 1, after Bordeaux (9).
        assert_eq!(p["regions"], json!(["Bordeaux", "Loire"]));
        assert_eq!(p["grapes"][0], "Cabernet Sauvignon");
        assert_eq!(p["avoid"], json!(["Melon de Bourgogne", "Muscadet"]));
        assert_eq!(p["favorites"].as_array().map(Vec::len), Some(2));
        assert_eq!(p["favorites"][0]["rating"], 17.0);
    }

    #[test]
    fn cold_start_uses_the_cellar() {
        let t = vec![tasted(1, "Chablis", "Bourgogne", "Chardonnay", "white", 18.0)];
        let s = vec![
            stocked("Chablis", "Bourgogne", "white", 2, Some(25.0)),
            stocked("Pomerol", "Bordeaux", "red", 6, Some(90.0)),
            stocked("Gigondas", "Rhône", "red", 0, Some(30.0)),
        ];
        let p = profile(&t, &s, &Prefs::default());
        assert_eq!(p["source"], "cellar");
        // The empty Gigondas does not count; the most stocked comes first.
        assert_eq!(p["appellations"], json!(["Pomerol", "Chablis"]));
        assert_eq!(p["avoid"], json!([]));
        assert_eq!(p["price"], json!({"median": 30.0, "high": 90.0}));
        // The favourite is shown even before the journal is large enough.
        assert_eq!(p["favorites"][0]["wine_id"], 1);
    }

    #[test]
    fn empty_cellar() {
        let p = profile(&[], &[], &Prefs::default());
        assert_eq!(p["source"], "empty");
        assert_eq!(p["price"], Value::Null);
        assert_eq!(p["regions"], json!([]));
    }

    #[test]
    fn split_list_cases() {
        assert_eq!(
            split_list(" Syrah, Grenache / Mourvèdre ;"),
            vec!["Syrah", "Grenache", "Mourvèdre"]
        );
        assert!(split_list("").is_empty());
    }

    #[test]
    fn percentile_nearest_rank() {
        assert_eq!(percentile(&[10.0, 20.0, 30.0, 40.0, 50.0], 0.5), Some(30.0));
        assert_eq!(percentile(&[10.0, 20.0, 30.0, 40.0, 50.0], 0.8), Some(40.0));
        assert_eq!(percentile(&[7.0], 0.8), Some(7.0));
        assert_eq!(percentile(&[], 0.5), None);
    }
}
