//! Business logic as pure functions: maturity, drinking-window rules, summary, free slots, slot swaps.
//!
//! `maturity` and `guess_garde` are exact copies of the front-end functions (`web/app.js`), which keeps
//! its own version since phase 1. Tests compare them with the JS outputs (`tests/fixtures/js_domain.json`).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// Accepted colours. Any other value becomes `red` when written.
pub const COLORS: [&str; 6] = ["red", "white", "rose", "sparkling", "sweet", "fortified"];

pub fn is_color(s: &str) -> bool {
    COLORS.contains(&s)
}

// ---------- Maturity ----------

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

    /// Sort order of the front end's « by urgency » sort.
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

/// Maturity status for year `year`. A year of 0 counts as missing (as in JS).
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

// ---------- Drinking-window rules ----------

/// `[from, peak, until]` in years after the vintage.
type Rule = [i64; 3];
/// Rules for one appellation, per colour.
type ByColor = &'static [(&'static str, Rule)];

/// The front end's rules, in the same order (the first one that matches and knows the colour wins).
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

/// Regexes compiled once. The JS is case-insensitive: the text is lowercased
/// and the patterns are already lowercase (`regex-lite` has no Unicode case folding).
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

/// Default drinking window (local rules), like the front end's `guessGarde`.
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

// ---------- Statistics (/api/stats) ----------

/// A wine with at least one bottle in the cellar.
#[derive(Debug, Clone, Default)]
pub struct StockedWine {
    /// Number of bottles `in`.
    pub n: i64,
    pub color: String,
    pub drink_from: Option<i64>,
    pub drink_peak: Option<i64>,
    pub drink_until: Option<i64>,
    pub price: Option<f64>,
    /// `"producer name vintage"`, already formatted.
    pub label: String,
}

/// Cellar statistics (stable JSON, documented for the homepage widget).
/// Maturity follows the same rules as the UI.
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

// ---------- Slots ----------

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

/// Free slots, zone by zone (in the given order), row by row, column by column.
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

/// What matters about a wine to choose its slot. `wine` is negative for a wine not saved yet.
#[derive(Debug, Clone, Default)]
pub struct Kind {
    pub wine: i64,
    pub color: String,
    pub appellation: Option<String>,
    pub region: Option<String>,
    pub drink_until: Option<i64>,
    /// How soon to drink it, 0 = now (see `stage`).
    pub stage: i64,
    pub producer: Option<String>,
    pub vintage: Option<i64>,
}

/// The soonest to drink first; the wines without a window last.
pub fn stage(m: Maturity) -> i64 {
    use Maturity::*;
    [Past, Soon, Peak, Ready, Wait, Unknown]
        .iter()
        .position(|&x| x == m)
        .map_or(0, |i| i as i64)
}

/// What a zone can be sorted by. The user picks several, in order: each one sorts inside the groups of the previous.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Criterion {
    Color,
    Stage,
    Region,
    Producer,
    Vintage,
}

impl Criterion {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "color" => Self::Color,
            "stage" => Self::Stage,
            "region" => Self::Region,
            "producer" => Self::Producer,
            "vintage" => Self::Vintage,
            _ => return None,
        })
    }

    /// (unknown, number, text): the wines without this information come last.
    fn key(self, k: &Kind) -> (bool, i64, String) {
        let text = |v: &Option<String>| {
            let v = v.as_deref().unwrap_or_default().trim().to_lowercase();
            (v.is_empty(), 0, v)
        };
        match self {
            Self::Color => {
                let rank = ["red", "rose", "white", "sparkling", "sweet", "fortified"];
                let i = rank.iter().position(|c| *c == k.color).unwrap_or(rank.len());
                (false, i as i64, String::new())
            }
            Self::Stage => (false, k.stage, String::new()),
            Self::Region => text(&k.region),
            Self::Producer => text(&k.producer),
            Self::Vintage => (k.vintage.is_none(), k.vintage.unwrap_or(0), String::new()),
        }
    }
}

/// The criteria chosen for each zone; the others follow the likeness of the wines.
pub type Orders = HashMap<i64, Vec<Criterion>>;

type SortKey = Vec<(bool, i64, String)>;

fn sort_key(k: &Kind, by: &[Criterion]) -> SortKey {
    by.iter().map(|c| c.key(k)).collect()
}

#[derive(Debug, Clone)]
pub struct Placed {
    pub kind: Kind,
    pub slot: Slot,
}

/// Squared distance in a zone; a row apart counts for more, so that alike bottles line up. `None` across zones.
fn distance(a: Slot, b: Slot) -> Option<i64> {
    (a.zone_id == b.zone_id).then(|| (a.col - b.col).pow(2) + 2 * (a.row - b.row).pow(2))
}

/// Up to two columns, or one row and one column, away.
const NEAR: i64 = 4;

fn alike(a: &Option<String>, b: &Option<String>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.trim().to_lowercase() == b.trim().to_lowercase())
}

/// How much two different wines belong together: colour first, then the drinking window and the origin.
/// Negative between reds and whites, which therefore start at opposite ends of an empty rack.
fn affinity(a: &Kind, b: &Kind) -> i64 {
    let dark = |k: &Kind| matches!(k.color.as_str(), "red" | "fortified");
    if a.color != b.color {
        return if dark(a) == dark(b) { 500 } else { -2000 };
    }
    let window = match (a.drink_until, b.drink_until) {
        (Some(x), Some(y)) => (1000 - 100 * (x - y).abs()).max(0),
        _ => 0,
    };
    let origin = if alike(&a.appellation, &b.appellation) {
        800
    } else if alike(&a.region, &b.region) {
        400
    } else {
        0
    };
    2000 + window + origin
}

/// Takes from `free` the best slots for `n` bottles of `w`: next to the same wine if there is room,
/// else among the bottles most like it. Equal slots: the first one. Bottles already placed never move.
pub fn choose_slots(free: &mut Vec<Slot>, placed: &mut Vec<Placed>, w: &Kind, n: usize) -> Vec<Slot> {
    /// What the bottles of the zone say about a slot, updated as bottles are placed.
    #[derive(Clone, Copy, Default)]
    struct Score {
        same: i64,
        near_same: bool,
        others: i64,
    }
    impl Score {
        fn add(&mut self, slot: Slot, p: &Placed, w: &Kind) {
            let Some(d) = distance(slot, p.slot).filter(|&d| d > 0) else {
                return;
            };
            if p.kind.wine == w.wine {
                self.same += 1000 / d;
                self.near_same |= d <= NEAR;
            } else {
                self.others += affinity(w, &p.kind) / d;
            }
        }
    }

    let mut scores = vec![Score::default(); free.len()];
    for p in placed.iter() {
        for (score, &slot) in scores.iter_mut().zip(free.iter()) {
            score.add(slot, p, w);
        }
    }
    let mut open: HashSet<Slot> = free.iter().copied().collect();
    let mut out = Vec::new();
    while out.len() < n {
        // Several bottles to come: rather where they fit together than in a hole.
        let wanted = (n - out.len() - 1).min(3);
        let room = |s: Slot| {
            let around = (-1..=1).flat_map(|r| (-2..=2).map(move |c| (r, c)));
            let near = around.map(|(r, c)| Slot {
                row: s.row + r,
                col: s.col + c,
                ..s
            });
            let fits = near.filter(|&f| distance(s, f).is_some_and(|d| d > 0 && d <= NEAR) && open.contains(&f));
            i64::try_from(fits.take(wanted).count()).unwrap_or(0)
        };
        let rank = |i: usize| {
            let score = scores[i];
            let same = if score.near_same { score.same } else { 0 };
            (same, score.others + 500 * room(free[i]), std::cmp::Reverse(i))
        };
        let Some(i) = (0..free.len()).max_by_key(|&i| rank(i)) else {
            break;
        };
        let slot = free.remove(i);
        scores.remove(i);
        open.remove(&slot);
        let p = Placed { kind: w.clone(), slot };
        for (score, &slot) in scores.iter_mut().zip(free.iter()) {
            score.add(slot, &p, w);
        }
        placed.push(p);
        out.push(slot);
    }
    out
}

/// Like `choose_slots`, but in a zone with an order of its own, the slot is the one that breaks this order the least.
pub fn place(free: &mut Vec<Slot>, placed: &mut Vec<Placed>, w: &Kind, n: usize, orders: &Orders) -> Vec<Slot> {
    let mut slots = choose_slots(free, placed, w, n);
    for slot in &mut slots {
        let Some(by) = orders.get(&slot.zone_id) else { continue };
        let key = sort_key(w, by);
        let others: Vec<(Slot, SortKey)> = placed
            .iter()
            .filter(|p| p.slot.zone_id == slot.zone_id && p.slot != *slot)
            .map(|p| (p.slot, sort_key(&p.kind, by)))
            .collect();
        let rank = |s: Slot| {
            let at = (s.row, s.col);
            let wrong = |(o, k): &&(Slot, SortKey)| if (o.row, o.col) < at { *k > key } else { *k < key };
            (others.iter().filter(wrong).count(), at)
        };
        let here = |f: &&mut Slot| f.zone_id == slot.zone_id;
        if let Some(best) = free.iter_mut().filter(here).min_by_key(|f| rank(**f))
            && rank(*best) < rank(*slot)
        {
            if let Some(p) = placed.iter_mut().find(|p| p.slot == *slot) {
                p.slot = *best;
            }
            std::mem::swap(best, slot);
        }
    }
    slots
}

/// Slots of a zone sorted by `by`, read like a page. Each group of the first criterion starts a row if they all can.
fn sorted_target(zone: ZoneDims, wines: &[(&Kind, usize)], by: &[Criterion]) -> Vec<Placed> {
    let mut groups: Vec<Vec<&Kind>> = Vec::new();
    for &(k, n) in wines {
        let same = |g: &&mut Vec<&Kind>| g.first().is_some_and(|f| by[0].key(f) == by[0].key(k));
        match groups.last_mut().filter(same) {
            Some(g) => g.extend(vec![k; n]),
            None => groups.push(vec![k; n]),
        }
    }
    let cols = usize::try_from(zone.cols).unwrap_or(1).max(1);
    let rows: usize = groups.iter().map(|g| g.len().div_ceil(cols)).sum();
    let own_rows = i64::try_from(rows).is_ok_and(|r| r <= zone.rows);
    let (slots, mut i) = (free_slots(&[zone], &HashSet::new()), 0);
    let mut out = Vec::new();
    for g in groups {
        for k in g {
            let Some(&slot) = slots.get(i) else { return out };
            out.push(Placed { kind: k.clone(), slot });
            i += 1;
        }
        if own_rows {
            i = i.next_multiple_of(cols);
        }
    }
    out
}

/// How well a zone is arranged, by the rules of `choose_slots`: the higher, the closer the bottles that go together.
fn layout_score(placed: &[Placed]) -> i64 {
    let pairs = placed
        .iter()
        .enumerate()
        .flat_map(|(i, a)| placed[..i].iter().map(move |b| (a, b)));
    pairs
        .filter_map(|(a, b)| {
            let d = distance(a.slot, b.slot).filter(|&d| d > 0)?;
            // More than any two different wines.
            let score = if a.kind.wine == b.kind.wine {
                4000
            } else {
                affinity(&a.kind, &b.kind)
            };
            Some(score / d)
        })
        .sum()
}

/// Moves (bottle, new slot) that put one zone in order: by the criteria `by`, or by likeness if there are none.
/// Nothing moves if it is as good already; with `finish`, a sorted zone still goes to the exact places announced.
///
/// The target depends on which bottles are there, not on where they are: moves made one at a time, and stopped
/// at any point, lead to the same end.
pub fn tidy(zone: ZoneDims, bottles: &[(i64, Placed)], by: &[Criterion], finish: bool) -> Vec<(i64, Slot)> {
    let mut wines: Vec<(&Kind, usize)> = Vec::new();
    for (_, p) in bottles {
        match wines.iter_mut().find(|(k, _)| k.wine == p.kind.wine) {
            Some((_, n)) => *n += 1,
            None => wines.push((&p.kind, 1)),
        }
    }
    let now: Vec<Placed> = bottles.iter().map(|(_, p)| p.clone()).collect();
    let mut target = Vec::new();
    if by.is_empty() {
        wines.sort_by_cached_key(|(k, _)| {
            let region = sort_key(k, &[Criterion::Region]);
            let appellation = k.appellation.as_deref().unwrap_or_default().trim().to_lowercase();
            (k.color.clone(), region, appellation, k.drink_until, k.wine)
        });
        let mut free = free_slots(&[zone], &HashSet::new());
        for (k, n) in wines {
            choose_slots(&mut free, &mut target, k, n);
        }
        if layout_score(&now) >= layout_score(&target) {
            return Vec::new();
        }
    } else {
        let mut read: Vec<&Placed> = now.iter().collect();
        read.sort_by_key(|p| (p.slot.row, p.slot.col));
        // A hole left by a bottle that was drunk is not a reason to move all the others.
        if !finish && read.is_sorted_by_key(|p| sort_key(&p.kind, by)) {
            return Vec::new();
        }
        wines.sort_by_cached_key(|(k, _)| (sort_key(k, by), k.drink_until, k.wine));
        target = sorted_target(zone, &wines, by);
    }
    // The bottles of a wine are interchangeable: those already on one of its slots stay.
    let mut moving = Vec::new();
    for (id, p) in bottles {
        match target
            .iter()
            .position(|t| t.kind.wine == p.kind.wine && t.slot == p.slot)
        {
            Some(i) => drop(target.swap_remove(i)),
            None => moving.push((*id, p.kind.wine)),
        }
    }
    target.sort_by_key(|t| (t.slot.row, t.slot.col));
    target
        .iter()
        .filter_map(|t| {
            let i = moving.iter().position(|&(_, wine)| wine == t.kind.wine)?;
            Some((moving.remove(i).0, t.slot))
        })
        .collect()
}

/// Why this slot: what the bottles around it have in common with `w`.
pub fn slot_reason(placed: &[Placed], w: &Kind, slot: Slot) -> Option<&'static str> {
    let near = || {
        placed
            .iter()
            .filter(|p| distance(slot, p.slot).is_some_and(|d| d > 0 && d <= NEAR))
            .map(|p| &p.kind)
    };
    let same_color = || near().filter(|k| k.color == w.color);
    if near().any(|k| k.wine == w.wine) {
        Some("wine")
    } else if same_color().any(|k| alike(&k.appellation, &w.appellation)) {
        Some("appellation")
    } else if same_color().any(|k| alike(&k.region, &w.region)) {
        Some("region")
    } else {
        same_color().next().map(|_| "color")
    }
}

/// Number of bottles added at once (1..120).
pub fn clamp_quantity(n: i64) -> i64 {
    n.clamp(1, 120)
}

/// Rows or columns of a zone (1..30).
pub fn clamp_dim(n: i64) -> i64 {
    n.clamp(1, 30)
}

pub fn slot_in_zone(z: &ZoneDims, row: i64, col: i64) -> bool {
    (0..z.rows).contains(&row) && (0..z.cols).contains(&col)
}

/// Moves to apply to put `bottle` at `to`. If another bottle occupies `to`,
/// it takes `bottle`'s old slot (« to place » if `bottle` was not placed).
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

    /// A shuffled zone: bottle `i` of wine `wines[i]` on the i-th slot.
    fn zone_of(zone: ZoneDims, wines: &[(i64, &str, &str)]) -> Vec<(i64, Placed)> {
        let slots = free_slots(&[zone], &HashSet::new());
        let placed = wines.iter().zip(slots).map(|(&(wine, color, region), slot)| Placed {
            kind: Kind {
                wine,
                color: color.into(),
                region: Some(region.into()),
                ..Kind::default()
            },
            slot,
        });
        (1..).zip(placed).collect()
    }

    const MIXED: [(i64, &str, &str); 11] = [
        (1, "red", "Bordeaux"),
        (2, "white", "Loire"),
        (3, "red", "Rhône"),
        (1, "red", "Bordeaux"),
        (4, "white", "Alsace"),
        (5, "red", "Bordeaux"),
        (2, "white", "Loire"),
        (3, "red", "Rhône"),
        (4, "white", "Alsace"),
        (1, "red", "Bordeaux"),
        (5, "red", "Bordeaux"),
    ];

    #[test]
    fn tidy_can_stop_and_resume() {
        use Criterion::*;
        for by in [
            &[][..],
            &[Color, Region],
            &[Region, Color],
            &[Producer],
            &[Stage, Color],
        ] {
            stop_and_resume(by);
        }
    }

    fn stop_and_resume(by: &[Criterion]) {
        let zone = ZoneDims {
            id: 1,
            rows: 3,
            cols: 4,
        };
        // Whichever bottle the user takes first, every swap leads to the same end.
        for pick in 0..3 {
            let mut bottles = zone_of(zone, &MIXED);
            let start: Vec<Placed> = bottles.iter().map(|(_, p)| p.clone()).collect();
            let mut left = tidy(zone, &bottles, by, false);
            assert_eq!(
                left.is_empty(),
                by == [Criterion::Producer],
                "nothing to sort by: nothing moves"
            );
            while let Some(&(id, to)) = left.get(pick % left.len().max(1)) {
                let at = |s: Slot| move |(_, p): &(i64, Placed)| p.slot == s;
                let i = bottles.iter().position(|b| b.0 == id).unwrap();
                let from = bottles[i].1.slot;
                if let Some(j) = bottles.iter().position(at(to)) {
                    bottles[j].1.slot = from;
                }
                bottles[i].1.slot = to;
                let next = tidy(zone, &bottles, by, false);
                assert!(next.len() < left.len(), "a step never undoes another");
                left = next;
            }
            let end: Vec<Placed> = bottles.iter().map(|(_, p)| p.clone()).collect();
            if by.is_empty() {
                assert!(layout_score(&end) > layout_score(&start));
            }
            let used: HashSet<Slot> = end.iter().map(|p| p.slot).collect();
            assert_eq!(used.len(), MIXED.len());
        }
    }

    #[test]
    fn criteria_sort_like_a_page() {
        use Criterion::*;
        let zone = ZoneDims {
            id: 1,
            rows: 3,
            cols: 4,
        };
        let mut bottles = zone_of(zone, &MIXED[..8]);
        for (id, to) in tidy(zone, &bottles, &[Color, Region], false) {
            bottles[usize::try_from(id - 1).unwrap()].1.slot = to;
        }
        let read = |bottles: &[(i64, Placed)]| {
            let mut all: Vec<_> = bottles.iter().map(|(_, p)| p).collect();
            all.sort_by_key(|p| (p.slot.row, p.slot.col));
            all.iter().map(|p| (p.kind.wine, p.slot.row)).collect::<Vec<_>>()
        };
        // Reds (Bordeaux, then Rhône) over two rows, whites (Alsace, then Loire) on their own.
        let sorted = [(1, 0), (1, 0), (5, 0), (3, 0), (3, 1), (4, 2), (2, 2), (2, 2)];
        assert_eq!(read(&bottles), sorted);

        // A new bottle goes with its group without moving the others; a drunk one leaves a hole.
        let orders = Orders::from([(1, vec![Color, Region])]);
        let mut placed: Vec<Placed> = bottles.iter().map(|(_, p)| p.clone()).collect();
        let used = placed.iter().map(|p| p.slot).collect();
        let mut free = free_slots(&[zone], &used);
        let w = Kind {
            wine: 9,
            color: "red".into(),
            region: Some("Rhône".into()),
            ..Kind::default()
        };
        assert_eq!(
            place(&mut free, &mut placed, &w, 1, &orders),
            [Slot {
                zone_id: 1,
                row: 1,
                col: 1
            }]
        );
        assert!(
            !free.contains(&Slot {
                zone_id: 1,
                row: 1,
                col: 1
            }) && free.len() == 3
        );
        bottles.remove(0);
        assert_eq!(tidy(zone, &bottles, &[Color, Region], false), []);
    }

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
            w(2, "red", Some(2020), Some(2026), Some(2035), Some(10.5), "A"), // peak
            w(1, "white", Some(2020), None, Some(2026), None, "B"),           // drink soon
            w(3, "red", Some(2028), None, Some(2035), Some(1.0), "C"),        // wait
            w(1, "rose", Some(2018), None, Some(2024), Some(0.5), "D"),       // past
            w(1, "red", None, None, Some(2030), None, "E"),                   // unknown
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

    fn kind(wine: i64, color: &str, appellation: &str, until: i64) -> Kind {
        Kind {
            wine,
            color: color.into(),
            appellation: Some(appellation.into()),
            region: None,
            drink_until: Some(until),
            ..Kind::default()
        }
    }

    /// Places wines one after the other in empty zones, and draws them: one letter per wine.
    fn fill(zones: &[(i64, i64)], wines: &[(Kind, usize)]) -> Vec<String> {
        let zones: Vec<ZoneDims> = (1..)
            .zip(zones)
            .map(|(id, &(rows, cols))| ZoneDims { id, rows, cols })
            .collect();
        let (mut free, mut placed) = (free_slots(&zones, &HashSet::new()), Vec::new());
        for (w, n) in wines {
            choose_slots(&mut free, &mut placed, w, *n);
        }
        let letter = |zone_id, row, col| {
            let p = placed.iter().find(|p| p.slot == Slot { zone_id, row, col });
            p.map_or('.', |p| char::from(b'a' + u8::try_from(p.kind.wine).expect("small id")))
        };
        zones
            .iter()
            .flat_map(|z| (0..z.rows).map(move |r| (z, r)))
            .map(|(z, r)| (0..z.cols).map(|c| letter(z.id, r, c)).collect())
            .collect()
    }

    #[test]
    fn choose_slots_groups_alike_bottles() {
        let (a, b) = (kind(0, "red", "Bandol", 2035), kind(1, "white", "Chablis", 2028));
        // Same wine side by side; reds and whites at opposite ends.
        assert_eq!(
            fill(&[(3, 5)], &[(a.clone(), 3), (b.clone(), 2)]),
            ["aaa..", ".....", "...bb"]
        );
        // More of a wine already there: next to it, not in the first free slot.
        let c = kind(2, "red", "Morgon", 2027);
        let drawn = fill(&[(3, 5)], &[(a.clone(), 2), (b.clone(), 2), (c, 1), (b.clone(), 1)]);
        assert_eq!(drawn, ["aac..", ".....", "..bbb"]);
        // Another zone is free: the whites get their own.
        assert_eq!(fill(&[(1, 4), (1, 4)], &[(a, 2), (b, 2)]), ["aa..", "bb.."]);
    }

    #[test]
    fn choose_slots_prefers_close_windows_and_stops_when_full() {
        let zones = [ZoneDims {
            id: 1,
            rows: 1,
            cols: 5,
        }];
        let at = |col| Slot {
            zone_id: 1,
            row: 0,
            col,
        };
        let mut placed = vec![
            Placed {
                kind: kind(1, "red", "Pauillac", 2045),
                slot: at(0),
            },
            Placed {
                kind: kind(2, "red", "Morgon", 2027),
                slot: at(4),
            },
        ];
        let used = placed.iter().map(|p| p.slot).collect();
        let mut free = free_slots(&zones, &used);
        let young = kind(3, "red", "Gamay", 2027);
        assert_eq!(choose_slots(&mut free, &mut placed.clone(), &young, 1), [at(3)]);
        assert_eq!(slot_reason(&placed, &young, at(3)), Some("color"));
        assert_eq!(
            slot_reason(&placed, &kind(3, "red", " bandol", 2027), at(3)),
            Some("color")
        );
        assert_eq!(
            slot_reason(&placed, &kind(3, "red", "morgon ", 2027), at(3)),
            Some("appellation")
        );
        assert_eq!(
            slot_reason(&placed, &kind(2, "red", "Morgon", 2027), at(3)),
            Some("wine")
        );
        assert_eq!(slot_reason(&placed, &kind(3, "white", "Morgon", 2027), at(3)), None);
        // Two free slots left for three bottles.
        assert_eq!(choose_slots(&mut free, &mut placed, &young, 3).len(), 2);
        assert!(free.is_empty());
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
