//! Logique métier en fonctions pures : maturité, règles de garde, résumé, places libres, échange de places.
//!
//! `maturity` et `guess_garde` sont la copie exacte des fonctions du front (`web/app.js`), qui garde
//! sa propre version en phase 1. Les tests les comparent aux sorties du JS (`tests/fixtures/js_domain.json`).

use std::collections::HashSet;
use std::sync::LazyLock;

/// Couleurs acceptées. Toute autre valeur devient `red` à l'écriture.
pub const COLORS: [&str; 6] = ["red", "white", "rose", "sparkling", "sweet", "fortified"];

pub fn is_color(s: &str) -> bool {
    COLORS.contains(&s)
}

// ---------- Maturité ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maturity {
    Wait,
    Ready,
    Peak,
    Soon,
    Past,
    Unknown,
}

impl Maturity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wait => "wait",
            Self::Ready => "ready",
            Self::Peak => "peak",
            Self::Soon => "soon",
            Self::Past => "past",
            Self::Unknown => "unknown",
        }
    }

    /// Ordre du tri « par urgence » du front.
    pub fn priority(self) -> u8 {
        match self {
            Self::Past => 0,
            Self::Soon => 1,
            Self::Peak => 2,
            Self::Ready => 3,
            Self::Wait => 4,
            Self::Unknown => 5,
        }
    }
}

/// Statut de maturité pour l'année `year`. Une année à 0 compte comme absente (comme en JS).
pub fn maturity(from: Option<i64>, peak: Option<i64>, until: Option<i64>, year: i64) -> Maturity {
    let (Some(f), Some(u)) = (from.filter(|&x| x != 0), until.filter(|&x| x != 0)) else {
        return Maturity::Unknown;
    };
    if year < f {
        return Maturity::Wait;
    }
    if year > u {
        return Maturity::Past;
    }
    let span = u - f;
    if span > 1 && year >= u - i64::from(span > 4) {
        return Maturity::Soon;
    }
    if peak.is_some_and(|p| p != 0 && (year - p).abs() <= 1) {
        return Maturity::Peak;
    }
    Maturity::Ready
}

// ---------- Règles de garde ----------

/// `[dès, apogée, jusqu'à]` en années après le millésime.
type Rule = [i64; 3];
/// Règles d'une appellation, par couleur.
type ByColor = &'static [(&'static str, Rule)];

/// Règles du front, dans le même ordre (la première qui matche et connaît la couleur gagne).
const GARDE_RULES: [(&str, ByColor); 13] = [
    (
        r"bordeaux|médoc|medoc|pauillac|margaux|saint[- ]?julien|saint[- ]?est[eè]phe|pessac|graves|pomerol|saint[- ]?[ée]milion",
        &[("red", [6, 12, 22]), ("white", [2, 5, 10]), ("sweet", [6, 20, 45])],
    ),
    (
        r"sauternes|barsac|loupiac|tokaj|tokaji",
        &[("sweet", [6, 20, 45]), ("white", [6, 20, 45])],
    ),
    (
        r"bourgogne|burgundy|c[ôo]te de nuits|c[ôo]te de beaune|gevrey|chambertin|vosne|pommard|volnay|nuits|chablis|meursault|puligny|chassagne|beaune|mercurey|givry",
        &[("red", [4, 8, 15]), ("white", [3, 6, 12])],
    ),
    (
        r"beaujolais|morgon|fleurie|moulin[- ]?[àa][- ]?vent|brouilly|juli[ée]nas|chiroubles|r[ée]gni[ée]",
        &[("red", [1, 3, 7])],
    ),
    (
        r"c[ôo]te[- ]r[ôo]tie|hermitage|cornas|saint[- ]?joseph|crozes",
        &[("red", [5, 10, 18]), ("white", [3, 6, 12])],
    ),
    (
        r"rh[ôo]ne|ch[âa]teauneuf|gigondas|vacqueyras|lirac|ventoux|cairanne|rasteau",
        &[("red", [3, 7, 14]), ("white", [1, 3, 6])],
    ),
    (
        r"loire|chinon|bourgueil|saumur|sancerre|pouilly|vouvray|savenni[èe]res|muscadet|anjou|montlouis",
        &[("red", [2, 5, 10]), ("white", [2, 5, 12]), ("sweet", [5, 15, 35])],
    ),
    (
        r"alsace|riesling|gew[üu]rz|pinot gris",
        &[("white", [2, 6, 14]), ("sweet", [4, 12, 30])],
    ),
    (r"champagne", &[("sparkling", [3, 8, 18])]),
    (
        r"languedoc|roussillon|corbi[èe]res|minervois|pic saint|faug[èe]res|bandol|provence|cahors|madiran|sud[- ]ouest",
        &[("red", [3, 7, 14])],
    ),
    (r"barolo|barbaresco|brunello|amarone", &[("red", [7, 14, 25])]),
    (r"rioja|ribera|priorat|chianti|toscan|bolgheri", &[("red", [4, 9, 18])]),
    (
        r"porto|port|banyuls|maury|rivesaltes|xer[eè]s|sherry|madeira|mad[èe]re",
        &[("fortified", [3, 15, 40]), ("sweet", [3, 15, 40])],
    ),
];

const GARDE_DEFAULT: [(&str, Rule); 6] = [
    ("red", [3, 6, 10]),
    ("white", [1, 3, 6]),
    ("rose", [0, 1, 2]),
    ("sparkling", [0, 2, 4]),
    ("sweet", [4, 12, 30]),
    ("fortified", [2, 10, 30]),
];

/// Regex compilées une fois. Le JS est insensible à la casse : on met le texte en minuscules
/// et les motifs sont déjà en minuscules (`regex-lite` ne gère pas la casse Unicode).
static COMPILED_RULES: LazyLock<Vec<(regex_lite::Regex, ByColor)>> = LazyLock::new(|| {
    GARDE_RULES
        .iter()
        .filter_map(|(pat, by)| regex_lite::Regex::new(pat).ok().map(|re| (re, *by)))
        .collect()
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Garde {
    pub drink_from: i64,
    pub drink_peak: i64,
    pub drink_until: i64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GardeInput<'a> {
    pub color: &'a str,
    pub vintage: Option<i64>,
    pub appellation: Option<&'a str>,
    pub region: Option<&'a str>,
    pub name: Option<&'a str>,
    pub grapes: Option<&'a str>,
}

fn lookup(by: &[(&str, Rule)], color: &str) -> Option<Rule> {
    by.iter().find(|(c, _)| *c == color).map(|(_, r)| *r)
}

/// Fenêtre de garde par défaut (règles locales), comme `guessGarde` du front.
pub fn guess_garde(w: &GardeInput<'_>, year: i64) -> Garde {
    let hay = [w.appellation, w.region, w.name, w.grapes]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let rule = COMPILED_RULES
        .iter()
        .find_map(|(re, by)| if re.is_match(&hay) { lookup(by, w.color) } else { None })
        .or_else(|| lookup(&GARDE_DEFAULT, w.color))
        .unwrap_or([3, 6, 10]);
    let [a, b, c] = rule;
    match w.vintage.filter(|&v| v != 0) {
        Some(v) => Garde {
            drink_from: v + a,
            drink_peak: v + b,
            drink_until: v + c,
        },
        None => Garde {
            drink_from: year,
            drink_peak: year + (b - a).min(2),
            drink_until: year + (c - a).max(2),
        },
    }
}

// ---------- Statistiques (/api/stats) ----------

/// Un vin avec au moins une bouteille en cave.
#[derive(Debug, Clone, Default)]
pub struct StockedWine {
    /// Nombre de bouteilles `in`.
    pub n: i64,
    pub color: String,
    pub drink_from: Option<i64>,
    pub drink_peak: Option<i64>,
    pub drink_until: Option<i64>,
    pub price: Option<f64>,
    /// `"producer name vintage"` déjà mis en forme.
    pub label: String,
}

/// Statistiques de la cave (JSON stable, documenté pour le widget homepage).
/// La maturité suit les mêmes règles que l'interface.
pub fn stats(wines: &[StockedWine], year: i64) -> serde_json::Value {
    const ALL: [Maturity; 6] = [
        Maturity::Wait,
        Maturity::Ready,
        Maturity::Peak,
        Maturity::Soon,
        Maturity::Past,
        Maturity::Unknown,
    ];
    let m = |w: &StockedWine| maturity(w.drink_from, w.drink_peak, w.drink_until, year);
    let count = |pred: &dyn Fn(&StockedWine) -> bool| wines.iter().filter(|w| pred(w)).map(|w| w.n).sum::<i64>();
    let by_maturity: serde_json::Map<String, serde_json::Value> = ALL
        .iter()
        .map(|&k| (k.as_str().to_owned(), count(&|w| m(w) == k).into()))
        .collect();
    let by_color: serde_json::Map<String, serde_json::Value> = COLORS
        .iter()
        .map(|&c| (c.to_owned(), count(&|w| w.color == c).into()))
        .collect();
    let urgent = |w: &StockedWine| matches!(m(w), Maturity::Soon | Maturity::Past);
    let value: f64 = wines.iter().map(|w| w.price.unwrap_or(0.0) * w.n as f64).sum();
    serde_json::json!({
        "bottles": count(&|_| true),
        "wines": wines.len(),
        "ready": count(&|w| matches!(m(w), Maturity::Ready | Maturity::Peak | Maturity::Soon)),
        "drink_soon": count(&urgent),
        "drink_soon_names": wines.iter().filter(|w| urgent(w)).map(|w| w.label.clone()).collect::<Vec<_>>(),
        "value": value.round() as i64,
        "maturity": by_maturity,
        "by_color": by_color,
    })
}

// ---------- Places ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Slot {
    pub zone_id: i64,
    pub row: i64,
    pub col: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct ZoneDims {
    pub id: i64,
    pub rows: i64,
    pub cols: i64,
}

/// Places libres, zone par zone (dans l'ordre donné), ligne par ligne, colonne par colonne.
pub fn free_slots(zones: &[ZoneDims], used: &HashSet<Slot>) -> Vec<Slot> {
    zones
        .iter()
        .flat_map(|z| {
            (0..z.rows).flat_map(move |row| {
                (0..z.cols).map(move |col| Slot {
                    zone_id: z.id,
                    row,
                    col,
                })
            })
        })
        .filter(|s| !used.contains(s))
        .collect()
}

/// Nombre de bouteilles ajoutées en une fois (1..120).
pub fn clamp_quantity(n: i64) -> i64 {
    n.clamp(1, 120)
}

/// Lignes ou colonnes d'une zone (1..30).
pub fn clamp_dim(n: i64) -> i64 {
    n.clamp(1, 30)
}

pub fn slot_in_zone(z: &ZoneDims, row: i64, col: i64) -> bool {
    (0..z.rows).contains(&row) && (0..z.cols).contains(&col)
}

/// Déplacements à appliquer pour mettre `bottle` en `to`. Si une autre bouteille occupe `to`,
/// elle prend l'ancienne place de `bottle` (« à ranger » si celle-ci n'était pas placée).
pub fn plan_move(bottle: i64, from: Option<Slot>, to: Slot, occupant: Option<i64>) -> Vec<(i64, Option<Slot>)> {
    let mut moves = Vec::with_capacity(2);
    if let Some(other) = occupant.filter(|&o| o != bottle) {
        moves.push((other, from));
    }
    moves.push((bottle, Some(to)));
    moves
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_garde_rules_compile() {
        assert_eq!(COMPILED_RULES.len(), GARDE_RULES.len());
    }

    #[test]
    fn maturity_audit_cases() {
        use Maturity::*;
        let cases = [
            ((Some(2028), Some(2030), Some(2035)), Wait),
            ((Some(2026), None, Some(2040)), Ready),
            ((Some(2020), Some(2026), Some(2030)), Peak),
            ((Some(2020), Some(2027), Some(2032)), Peak),
            ((Some(2020), Some(2023), Some(2027)), Soon),
            ((Some(2024), Some(2025), Some(2026)), Soon),
            ((Some(2025), Some(2026), Some(2026)), Peak),
            ((Some(2020), Some(2022), Some(2025)), Past),
            ((None, None, Some(2030)), Unknown),
        ];
        for ((f, p, u), want) in cases {
            assert_eq!(maturity(f, p, u, 2026), want, "{f:?} {p:?} {u:?}");
        }
    }

    #[test]
    fn garde_audit_cases() {
        let g = |color, vintage, appellation: Option<&'static str>, region: Option<&'static str>| {
            let w = GardeInput {
                color,
                vintage,
                appellation,
                region,
                ..Default::default()
            };
            let r = guess_garde(&w, 2026);
            (r.drink_from, r.drink_peak, r.drink_until)
        };
        assert_eq!(g("red", Some(2018), None, Some("Bordeaux")), (2024, 2030, 2040));
        assert_eq!(g("sweet", Some(2015), Some("Sauternes"), None), (2021, 2035, 2060));
        assert_eq!(g("white", Some(2022), Some("Chablis"), None), (2025, 2028, 2034));
        assert_eq!(g("red", Some(2023), Some("Morgon"), None), (2024, 2026, 2030));
        assert_eq!(g("rose", Some(2025), None, None), (2025, 2026, 2027));
        assert_eq!(g("sparkling", None, Some("Champagne"), None), (2026, 2028, 2041));
        assert_eq!(g("red", Some(2020), Some("Saint-Joseph"), None), (2025, 2030, 2038));
        assert_eq!(
            g("white", Some(2021), Some("Côtes du Rhône"), Some("Rhône")),
            (2022, 2024, 2027)
        );
    }

    #[test]
    fn stats_follow_ui_maturity() {
        let w = |n, color: &str, f, p, u, price, label: &str| StockedWine {
            n,
            color: color.into(),
            drink_from: f,
            drink_peak: p,
            drink_until: u,
            price,
            label: label.into(),
        };
        let wines = [
            w(2, "red", Some(2020), Some(2026), Some(2035), Some(10.5), "A"), // apogée
            w(1, "white", Some(2020), None, Some(2026), None, "B"),           // à boire vite
            w(3, "red", Some(2028), None, Some(2035), Some(1.0), "C"),        // patience
            w(1, "rose", Some(2018), None, Some(2024), Some(0.5), "D"),       // passée
            w(1, "red", None, None, Some(2030), None, "E"),                   // inconnue
        ];
        let s = stats(&wines, 2026);
        assert_eq!(s["bottles"], 8);
        assert_eq!(s["wines"], 5);
        assert_eq!(s["ready"], 3);
        assert_eq!(s["drink_soon"], 2);
        assert_eq!(s["drink_soon_names"], serde_json::json!(["B", "D"]));
        assert_eq!(s["value"], 25); // 21 + 3 + 0.5
        assert_eq!(
            s["maturity"],
            serde_json::json!({"wait": 3, "ready": 0, "peak": 2, "soon": 1, "past": 1, "unknown": 1})
        );
        assert_eq!(
            s["by_color"],
            serde_json::json!({"red": 6, "white": 1, "rose": 1, "sparkling": 0, "sweet": 0, "fortified": 0})
        );
    }

    #[test]
    fn free_slots_order_and_occupancy() {
        let zones = [
            ZoneDims {
                id: 2,
                rows: 1,
                cols: 2,
            },
            ZoneDims {
                id: 1,
                rows: 2,
                cols: 1,
            },
        ];
        let used: HashSet<Slot> = [Slot {
            zone_id: 2,
            row: 0,
            col: 0,
        }]
        .into();
        let got = free_slots(&zones, &used);
        let want = [
            Slot {
                zone_id: 2,
                row: 0,
                col: 1,
            },
            Slot {
                zone_id: 1,
                row: 0,
                col: 0,
            },
            Slot {
                zone_id: 1,
                row: 1,
                col: 0,
            },
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn move_swaps_with_occupant() {
        let a = Slot {
            zone_id: 1,
            row: 0,
            col: 0,
        };
        let b = Slot {
            zone_id: 1,
            row: 0,
            col: 1,
        };
        assert_eq!(plan_move(10, Some(a), b, Some(11)), vec![(11, Some(a)), (10, Some(b))]);
        assert_eq!(plan_move(10, None, b, Some(11)), vec![(11, None), (10, Some(b))]);
        assert_eq!(plan_move(10, Some(a), b, None), vec![(10, Some(b))]);
        assert_eq!(plan_move(10, Some(b), b, Some(10)), vec![(10, Some(b))]);
    }

    #[test]
    fn clamps() {
        assert_eq!(clamp_quantity(0), 1);
        assert_eq!(clamp_quantity(500), 120);
        assert_eq!(clamp_dim(-3), 1);
        assert_eq!(clamp_dim(31), 30);
    }
}
