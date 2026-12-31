//! Shopping list (#48): the prompt sent to the AI and the clean-up of its answer.
//! The taste profile itself is computed locally (`taste.rs`); the AI only proposes wines.

use serde_json::{Map, Value, json};

use crate::compat::strip_truncate;
use crate::domain;
use crate::error::ApiError;

/// Wines per list (decided in #48).
pub const ITEMS: usize = 6;
pub const KINDS: [&str; 3] = ["safe", "discovery", "keeper"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Close to what the user already likes.
    Taste,
    /// Out of the ordinary, but anchored in what they like.
    Discovery,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "taste" => Some(Self::Taste),
            "discovery" => Some(Self::Discovery),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Taste => "taste",
            Self::Discovery => "discovery",
        }
    }
}

/// What the request asks for.
pub struct Ask {
    pub mode: Mode,
    /// 1 = a little, 2 = clearly, 3 = completely (Discovery only).
    pub distance: i64,
    pub novelties: bool,
    /// How many wines to propose: `ITEMS` for a new list, fewer to complete one.
    pub count: usize,
}

/// What the cellar and the journal say, already summarised in lines for the prompt.
#[derive(Default)]
pub struct Context {
    /// « € », or the ISO code of the currency chosen in the settings.
    pub currency: String,
    pub profile: Value,
    /// One line per wine in the cellar.
    pub cellar: Vec<String>,
    /// Holes: missing colours, years with nothing ready, favourites almost gone.
    pub gaps: Vec<String>,
    /// Proposals marked « not for me » earlier: never again.
    pub rejected: Vec<String>,
    /// Proposals still to buy: not proposed twice.
    pub pending: Vec<String>,
}

/// 18.0 → « 18 », 15.5 → « 15.5 ».
pub fn score(v: &Value) -> String {
    match v.as_f64() {
        Some(f) if f.fract() == 0.0 => format!("{f:.0}"),
        Some(f) => f.to_string(),
        None => String::new(),
    }
}

fn bullet(lines: &[String]) -> String {
    if lines.is_empty() {
        "(aucun)".into()
    } else {
        lines.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n")
    }
}

/// The profile as plain lines, rather than raw JSON: shorter, and what the model needs.
fn profile_lines(p: &Value, cur: &str) -> String {
    let list = |k: &str| -> String {
        p[k].as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    };
    let prefs = &p["prefs"];
    let plist = |k: &str| -> String {
        prefs[k]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    };
    let favs = p["favorites"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|f| format!("{} ({}/20)", f["label"].as_str().unwrap_or(""), score(&f["rating"])))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let price = match (p["price"]["median"].as_f64(), p["price"]["high"].as_f64()) {
        (Some(m), Some(h)) => format!("{m:.0} {cur} en général, jusqu'à {h:.0} {cur}"),
        _ => String::new(),
    };
    let budget = prefs["budget"]
        .as_f64()
        .map(|b| format!("{b:.0} {cur} maximum par bouteille"));
    let style = match prefs["style"].as_str() {
        Some("adventurous") => "plutôt aventureux",
        Some("classic") => "plutôt classique",
        _ => "",
    };
    let source = match p["source"].as_str() {
        Some("journal") => format!("d'après {} dégustations notées", p["rated"]),
        Some("cellar") => "d'après le contenu de la cave (peu de dégustations notées)".into(),
        _ => "presque rien : se fier aux réponses ci-dessous".into(),
    };
    let rows = [
        ("Profil", source),
        ("Régions aimées", list("regions")),
        ("Appellations aimées", list("appellations")),
        ("Cépages aimés", list("grapes")),
        (
            "Couleurs",
            if plist("colors").is_empty() {
                list("colors")
            } else {
                plist("colors")
            },
        ),
        ("Aime aussi (dit par l'utilisateur)", plist("likes")),
        (
            "Évite",
            [list("avoid"), plist("avoids")]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        ("Coups de cœur", favs),
        ("Prix habituels", price),
        ("Budget", budget.unwrap_or_default()),
        ("Tempérament", style.into()),
    ];
    rows.iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("- {k} : {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn prompt(ask: &Ask, ctx: &Context, year: i64, lang: &str) -> String {
    let lang = if lang == "en" { "en anglais" } else { "en français" };
    let mode = match ask.mode {
        Mode::Taste => "SELON MES GOÛTS : des vins proches de ce que j'aime déjà (même famille de styles, appellations voisines, producteurs dans la même veine). Surtout des « valeurs sûres »."
            .to_string(),
        Mode::Discovery => {
            let how_far = match ask.distance {
                1 => "un peu : même pays ou région voisine, un cépage ou un style que je ne connais pas encore",
                3 => "totalement : d'autres pays, d'autres cépages, des styles que je n'ai jamais goûtés",
                _ => "franchement : une autre région ou un autre pays, en gardant ce que j'aime dans le verre",
            };
            format!(
                "DÉCOUVERTE : des vins qui sortent de mon ordinaire, choisis à partir de ce que j'aime (garde le caractère qui me plaît : fruit, fraîcheur, épices, garde… et change de région, de cépage ou de pays). Jusqu'où sortir de mes habitudes : {how_far}. Surtout des « découvertes »."
            )
        }
    };
    let novelties = if ask.novelties {
        format!(
            "\nNOUVEAUTÉS : propose surtout des cuvées ou des millésimes sortis récemment (en {year} ou {}). Vérifie avec la recherche web qu'ils existent et sont en vente ; n'invente rien.",
            year - 1
        )
    } else {
        String::new()
    };
    format!(
        "Tu es mon sommelier. Nous sommes en {year}. Propose-moi {count} vins À ACHETER qui devraient me plaire.
Mode : {mode}{novelties}

Ce que j'aime :
{profile}

Ma cave (ne propose aucun de ces vins) :
{cellar}

Les trous de ma cave (une ou deux propositions « pour la garde » peuvent les combler) :
{gaps}

Déjà proposés, encore à acheter (ne les repropose pas) :
{pending}

Écartés (« pas pour moi ») : ne les propose plus, ni rien de trop proche :
{rejected}

Règles :
- Des vins réels, qu'on trouve chez un caviste. Un ou deux producteurs en exemple par vin.
- Respecte mon budget. Le prix est une ESTIMATION par bouteille, sous forme de fourchette (« 25–35 {cur} »).
- « why » : UNE phrase {lang}, rattachée à mon carnet ou à ma cave quand c'est possible (« tu as mis 18/20 au Musar 1999 : ce Bandol a le même côté épicé »). Pas de superlatifs creux.
- « kind » : « safe » (valeur sûre), « discovery » (découverte) ou « keeper » (pour la garde, pour combler un trou).
- « color » : red, white, rose, sparkling, sweet ou fortified.
- drink_from / drink_until : fenêtre de garde indicative (années) pour les millésimes conseillés.

Réponds UNIQUEMENT par un JSON :
{{\"items\": [{{\"name\": \"<cuvée, ou vide>\", \"appellation\": \"\", \"region\": \"\", \"country\": \"\", \"color\": \"red\", \"producers\": [\"\"], \"vintages\": \"<ex. 2019, 2020>\", \"price\": \"<ex. 25–35 {cur}>\", \"why\": \"\", \"kind\": \"safe\", \"drink_from\": 2026, \"drink_until\": 2034}}]}}",
        count = ask.count,
        cur = ctx.currency,
        profile = profile_lines(&ctx.profile, &ctx.currency),
        cellar = bullet(&ctx.cellar),
        gaps = bullet(&ctx.gaps),
        pending = bullet(&ctx.pending),
        rejected = bullet(&ctx.rejected),
    )
}

/// One proposal, cleaned up: every field optional except a name or an appellation.
#[derive(Debug, PartialEq)]
pub struct Item {
    pub name: Option<String>,
    pub appellation: Option<String>,
    pub region: Option<String>,
    pub country: Option<String>,
    pub color: Option<String>,
    pub producers: Option<String>,
    pub vintages: Option<String>,
    pub price: Option<String>,
    pub why: Option<String>,
    pub kind: String,
    pub drink_from: Option<i64>,
    pub drink_until: Option<i64>,
}

fn text(v: &Value, max: usize) -> Option<String> {
    let s = match v {
        Value::String(s) => strip_truncate(s, max),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    (!s.is_empty()).then_some(s)
}

fn year(v: &Value) -> Option<i64> {
    let y = match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }?;
    (1900..=2200).contains(&y).then_some(y)
}

/// One proposal from untrusted JSON (the model's answer, or an imported file).
/// `None` without a name nor an appellation.
pub fn clean_item(o: &Map<String, Value>, mode: Mode) -> Option<Item> {
    let g = |k: &str| o.get(k).unwrap_or(&Value::Null);
    let (name, appellation) = (text(g("name"), 120), text(g("appellation"), 120));
    if name.is_none() && appellation.is_none() {
        return None;
    }
    let producers = match g("producers") {
        Value::Array(a) => {
            let p: Vec<String> = a.iter().filter_map(|p| text(p, 80)).take(2).collect();
            (!p.is_empty()).then(|| p.join(", "))
        }
        v => text(v, 160),
    };
    let color = text(g("color"), 20)
        .map(|c| c.to_lowercase())
        .filter(|c| domain::is_color(c));
    let kind = text(g("kind"), 20)
        .filter(|k| KINDS.contains(&k.as_str()))
        .unwrap_or_else(|| (if mode == Mode::Taste { "safe" } else { "discovery" }).into());
    let (from, until) = (year(g("drink_from")), year(g("drink_until")));
    let (drink_from, drink_until) = match (from, until) {
        (Some(f), Some(u)) if f > u => (None, None),
        pair => pair,
    };
    Some(Item {
        name,
        appellation,
        region: text(g("region"), 80),
        country: text(g("country"), 60),
        color,
        producers,
        vintages: text(g("vintages"), 60),
        price: text(g("price"), 40),
        why: text(g("why"), 300),
        kind,
        drink_from,
        drink_until,
    })
}

/// Identity of a proposal, to spot the same wine twice: cuvée and appellation, case and spaces aside.
pub fn key(name: Option<&str>, appellation: Option<&str>) -> String {
    let norm = |s: Option<&str>| s.unwrap_or_default().trim().to_lowercase();
    format!("{}|{}", norm(name), norm(appellation))
}

/// Keeps at most `max` valid proposals, skipping the wines in `taken` and repeats.
/// The model is not trusted with types or values.
pub fn finish(out: &Map<String, Value>, mode: Mode, max: usize, taken: &[String]) -> Result<Vec<Item>, ApiError> {
    let mut seen: Vec<String> = taken.to_vec();
    let items: Vec<Item> = out
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|o| clean_item(o, mode))
        .filter(|it| {
            let k = key(it.name.as_deref(), it.appellation.as_deref());
            let new = !seen.contains(&k);
            seen.push(k);
            new
        })
        .take(max)
        .collect();
    if items.is_empty() {
        return Err(ApiError::Unavailable("L'IA n'a proposé aucun vin exploitable.".into()));
    }
    Ok(items)
}

impl Item {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name, "appellation": self.appellation, "region": self.region, "country": self.country,
            "color": self.color, "producers": self.producers, "vintages": self.vintages, "price": self.price,
            "why": self.why, "kind": self.kind, "drink_from": self.drink_from, "drink_until": self.drink_until,
        })
    }
}

/// Years among the next nine where no bottle of the cellar is ready to drink.
pub fn empty_years(windows: &[(Option<i64>, Option<i64>, i64)], year: i64) -> Vec<i64> {
    (year..year + 9)
        .filter(|&y| {
            !windows
                .iter()
                .any(|&(from, until, n)| n > 0 && from.is_some_and(|f| f <= y) && until.is_some_and(|u| y <= u))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => Map::new(),
        }
    }

    #[test]
    fn finish_cleans_and_caps() {
        let mut items: Vec<Value> = (0..9)
            .map(|i| json!({"appellation": format!("A{i}"), "color": "Red", "kind": "safe", "producers": ["P1", "P2", "P3"]}))
            .collect();
        items.insert(0, json!({"why": "no name nor appellation"}));
        items.insert(1, json!("not an object"));
        items.insert(
            2,
            json!({"name": "Cuvée X", "color": "blue", "kind": "great", "drink_from": "2030", "drink_until": 2028, "price": 30}),
        );
        let out = finish(&obj(json!({"items": items})), Mode::Discovery, ITEMS, &[]).unwrap();
        assert_eq!(out.len(), ITEMS);
        let x = &out[0];
        assert_eq!(x.name.as_deref(), Some("Cuvée X"));
        assert_eq!(x.color, None);
        assert_eq!(x.kind, "discovery");
        assert_eq!((x.drink_from, x.drink_until), (None, None));
        assert_eq!(x.price.as_deref(), Some("30"));
        assert_eq!(out[1].color.as_deref(), Some("red"));
        assert_eq!(out[1].producers.as_deref(), Some("P1, P2"));
    }

    #[test]
    fn finish_without_items_is_an_error() {
        assert!(finish(&obj(json!({"items": []})), Mode::Taste, ITEMS, &[]).is_err());
        assert!(finish(&obj(json!({"oops": 1})), Mode::Taste, ITEMS, &[]).is_err());
    }

    #[test]
    fn prompt_follows_mode_and_options() {
        let ctx = Context {
            currency: "CHF".into(),
            profile: json!({"source": "journal", "rated": 5, "regions": ["Bordeaux"], "favorites": [{"label": "Musar", "rating": 18.0}],
                            "prefs": {"budget": 40.0, "avoids": ["Muscadet"]}, "price": {"median": 30.0, "high": 60.0}}),
            cellar: vec!["Batailley 2011".into()],
            ..Context::default()
        };
        let taste = prompt(
            &Ask {
                mode: Mode::Taste,
                distance: 2,
                novelties: false,
                count: ITEMS,
            },
            &ctx,
            2026,
            "fr",
        );
        assert!(taste.contains("SELON MES GOÛTS"));
        assert!(!taste.contains("NOUVEAUTÉS"));
        assert!(taste.contains("- Régions aimées : Bordeaux"));
        assert!(taste.contains("Musar (18/20)"));
        assert!(taste.contains("40 CHF maximum") && !taste.contains('€'));
        assert!(taste.contains("- Batailley 2011"));
        assert!(taste.contains("en français"));
        let far = prompt(
            &Ask {
                mode: Mode::Discovery,
                distance: 3,
                novelties: true,
                count: ITEMS,
            },
            &ctx,
            2026,
            "en",
        );
        assert!(far.contains("DÉCOUVERTE") && far.contains("totalement") && far.contains("NOUVEAUTÉS"));
        assert!(far.contains("en anglais"));
    }

    #[test]
    fn empty_years_finds_holes() {
        // Ready 2026–2027, then 2031–2040; one window without bottles does not count.
        let w = [
            (Some(2020), Some(2027), 2),
            (Some(2031), Some(2040), 1),
            (Some(2028), Some(2030), 0),
        ];
        assert_eq!(empty_years(&w, 2026), vec![2028, 2029, 2030]);
    }
}
