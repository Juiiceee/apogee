//! Current shop prices of the wines in the cellar (off by default, see `PUT /api/prices`).
//!
//! The shop's sitemap lists every product page, with the producer, wine and vintage in the address. Kve
//! downloads it once a week, matches the wines on its own side, then opens only the pages of the wines found.
//! A doubtful match is dropped: no price is better than the price of another wine.

use std::collections::HashSet;
use std::io::Read;
use std::time::Duration;

use regex_lite::Regex;
use serde_json::Value;

pub const SHOP_URL: &str = "https://www.wineandco.com";
/// Daily reference rates of the European Central Bank: units of each currency for one euro.
pub const RATES_URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
/// Pause between two pages.
pub const PAUSE: Duration = Duration::from_secs(10);
/// Days between two checks of the same wine, and between two downloads of the sitemap.
pub const EVERY_DAYS: i64 = 7;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; wine-price-check/1.0)";
/// Largest page or (unpacked) sitemap read.
const MAX_BYTES: u64 = 20_000_000;

#[derive(Debug, thiserror::Error)]
pub enum PriceError {
    /// The shop does not want us now (403, 429): leave it alone for a while.
    #[error("le site refuse la requête ({0})")]
    Refused(u16),
    #[error("{0}")]
    Failed(String),
}

impl From<reqwest::Error> for PriceError {
    fn from(e: reqwest::Error) -> Self {
        Self::Failed(e.to_string())
    }
}

/// What identifies a wine on the shop.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wanted {
    pub producer: String,
    pub name: String,
    pub appellation: String,
    pub grapes: String,
    pub color: String,
    pub vintage: Option<i64>,
    pub size_ml: i64,
}

#[derive(Debug, PartialEq)]
pub struct Offer {
    /// Name of the wine on the shop.
    pub name: String,
    pub price: f64,
    pub in_stock: bool,
}

pub struct Shop {
    client: reqwest::Client,
    base_url: String,
}

impl Shop {
    pub fn new(base_url: &str) -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .user_agent(USER_AGENT)
                .build()?,
            base_url: base_url.trim_end_matches('/').to_owned(),
        })
    }

    /// Body of a page, `None` if it no longer exists.
    async fn get(&self, url: &str) -> Result<Option<Vec<u8>>, PriceError> {
        let mut resp = self.client.get(url).send().await?;
        match resp.status().as_u16() {
            200 => {}
            404 | 410 => return Ok(None),
            s @ (401 | 403 | 429) => return Err(PriceError::Refused(s)),
            s => return Err(PriceError::Failed(format!("{url} a répondu {s}"))),
        }
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            body.extend_from_slice(&chunk);
            if body.len() as u64 > MAX_BYTES {
                return Err(PriceError::Failed(format!("{url} est trop gros")));
            }
        }
        Ok(Some(body))
    }

    /// Addresses of all the product pages.
    pub async fn products(&self) -> Result<Vec<String>, PriceError> {
        let mut todo = vec![format!("{}/sitemap.xml", self.base_url)];
        let mut out = Vec::new();
        let mut read = 0;
        while let Some(url) = todo.pop() {
            read += 1;
            let Some(body) = self.get(&url).await? else { continue };
            let xml = unpack(body)?;
            let locs = locs(&xml)
                .into_iter()
                .filter(|u| u.starts_with(&format!("{}/", self.base_url)));
            if xml.contains("<sitemapindex") {
                // One file today; the limit only guards against a sitemap that loops.
                todo.extend(locs.take(10 - read.min(10)));
            } else {
                out.extend(locs.filter(|u| slug(u).is_some()));
            }
        }
        if out.is_empty() {
            return Err(PriceError::Failed("aucun vin dans le plan du site".into()));
        }
        Ok(out)
    }

    /// Today's exchange rate, from the file at `url` (`RATES_URL`).
    pub async fn rate(&self, url: &str, from: &str, to: &str) -> Result<Option<f64>, PriceError> {
        let body = self.get(url).await?.unwrap_or_default();
        Ok(parse_rate(&String::from_utf8_lossy(&body), from, to))
    }

    pub async fn offer(&self, url: &str) -> Result<Option<Offer>, PriceError> {
        let body = self.get(url).await?;
        Ok(body.and_then(|b| parse_offer(&String::from_utf8_lossy(&b))))
    }
}

/// How many `to` for one `from`, in the file of the ECB. `None` for a currency it does not follow.
fn parse_rate(xml: &str, from: &str, to: &str) -> Option<f64> {
    let per_euro = |code: &str| {
        if code == "EUR" {
            return Some(1.0);
        }
        let (_, rest) = xml.split_once(&format!("currency='{code}' rate='"))?;
        rest.split('\'').next()?.parse::<f64>().ok().filter(|r| *r > 0.0)
    };
    Some(per_euro(to)? / per_euro(from)?)
}

/// The sitemap is a `.xml.gz` file.
fn unpack(body: Vec<u8>) -> Result<String, PriceError> {
    let bytes = if body.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(body.as_slice())
            .take(MAX_BYTES)
            .read_to_end(&mut out)
            .map_err(|e| PriceError::Failed(e.to_string()))?;
        out
    } else {
        body
    };
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn locs(xml: &str) -> Vec<String> {
    xml.split("<loc>")
        .skip(1)
        .filter_map(|s| s.split("</loc>").next())
        .map(|s| s.trim().to_owned())
        .collect()
}

/// `https://shop/chateau-x-2015/18040` → `(chateau-x-2015, 18040)`; `None` if it is not a product page.
fn slug(url: &str) -> Option<(&str, u64)> {
    let path = url.split_once("://")?.1.split_once('/')?.1;
    let (slug, id) = path.trim_end_matches('/').split_once('/')?;
    Some((slug, id.parse().ok()?))
}

/// Price in the page's structured data (schema.org `Product`).
fn parse_offer(html: &str) -> Option<Offer> {
    static LD: std::sync::LazyLock<Option<Regex>> =
        std::sync::LazyLock::new(|| Regex::new(r#"(?s)<script[^>]*application/ld\+json[^>]*>(.*?)</script>"#).ok());
    for block in LD.as_ref()?.captures_iter(html) {
        let Ok(v) = serde_json::from_str::<Value>(&block[1]) else {
            continue;
        };
        let items = match v {
            Value::Array(a) => a,
            v => vec![v],
        };
        for p in items.iter().filter(|p| p["@type"] == "Product") {
            let offer = &p["offers"];
            let price = match &offer["price"] {
                Value::String(s) => s.parse().ok(),
                v => v.as_f64(),
            };
            if let Some(price) = price.filter(|p: &f64| p.is_finite() && *p > 0.0)
                && offer["priceCurrency"] == "EUR"
            {
                let in_stock = offer["availability"].as_str().is_some_and(|s| s.ends_with("/InStock"));
                let name = p["name"].as_str().unwrap_or_default().trim().to_owned();
                return Some(Offer { name, price, in_stock });
            }
        }
    }
    None
}

/// Words that do not tell two wines apart.
const COMMON: [&str; 31] = [
    "chateau", "ch", "domaine", "dom", "maison", "de", "du", "des", "la", "le", "les", "et", "en", "au", "aux", "sur",
    "cuvee", "vin", "grand", "grands", "cru", "crus", "classe", "aoc", "aop", "igp", "docg", "doc", "brut", "the",
    "and",
];

/// Lowercase words without accents. Single letters are dropped (« l' », « d' », « E. Guigal »).
fn words(s: &str) -> Vec<String> {
    let mut plain = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => plain.push('a'),
            'ç' => plain.push('c'),
            'é' | 'è' | 'ê' | 'ë' => plain.push('e'),
            'î' | 'ï' | 'í' | 'ì' => plain.push('i'),
            'ñ' => plain.push('n'),
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => plain.push('o'),
            'ù' | 'û' | 'ü' | 'ú' => plain.push('u'),
            'ÿ' => plain.push('y'),
            'œ' => plain.push_str("oe"),
            'æ' => plain.push_str("ae"),
            c => plain.push(c),
        }
    }
    plain
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| match w {
            "st" => "saint",
            "ste" => "sainte",
            w => w,
        })
        .filter(|w| w.chars().count() > 1 && !COMMON.contains(w))
        .map(str::to_owned)
        .collect()
}

/// Without what is in brackets: labels read by the AI often add the owners there (« Château X (EARL Y) »).
fn without_brackets(s: &str) -> String {
    let mut depth = 0;
    s.chars()
        .filter(|c| {
            match c {
                '(' => depth += 1,
                ')' if depth > 0 => {
                    depth -= 1;
                    return false;
                }
                _ => {}
            }
            depth == 0
        })
        .collect()
}

fn vintage(word: &str) -> Option<i64> {
    word.parse().ok().filter(|y| (1900..=2100).contains(y))
}

#[derive(Debug, PartialEq)]
pub enum Match<'a> {
    Sure(&'a str),
    /// Close enough to ask the user.
    Maybe(&'a str),
}

/// Words the page may have in excess and still be suggested.
const MAX_EXTRA: usize = 4;
/// Suggestions refused before Kve stops asking about a wine.
const MAX_REFUSED: usize = 3;

/// The product page of this wine: same vintage, same size, same colour, every word of the producer and of the name.
/// A word that the wine does not explain (another cuvée, a producer read wrong) makes it a mere suggestion.
/// `refused`: pages the user said no to.
pub fn find<'a>(wine: &Wanted, products: &'a [String], refused: &[String]) -> Option<Match<'a>> {
    if !matches!(wine.size_ml, 750 | 1500) {
        return None;
    }
    let appellation: HashSet<String> = words(&wine.appellation).into_iter().collect();
    // People often repeat the appellation or the vintage in the name: neither is required there.
    let own: HashSet<String> = [&wine.producer, &wine.name]
        .map(|s| words(&without_brackets(s)))
        .concat()
        .into_iter()
        .filter(|w| vintage(w).is_none() && w != "magnum")
        .collect();
    let required: Vec<&String> = own
        .iter()
        .filter(|w| !appellation.contains(*w) && !matches!(w.as_str(), "rouge" | "blanc" | "rose"))
        .collect();
    if required.is_empty() {
        return None;
    }
    let appellation: Vec<&String> = appellation.iter().filter(|w| !required.contains(w)).collect();
    let grapes = words(&wine.grapes);

    // Number of unexplained words, `None` if it is another wine.
    let extra = |slug: &str| {
        let all = words(slug);
        if all.iter().find_map(|w| vintage(w)) != wine.vintage
            || all.iter().any(|w| w == "magnum") != (wine.size_ml == 1500)
            || !required.iter().all(|w| all.contains(w))
        {
            return None;
        }
        // « Côtes du Rhône » is not « Côtes du Rhône Villages »: the whole appellation, or none of it.
        let said = appellation.iter().filter(|w| all.contains(w)).count();
        if said != 0 && said != appellation.len() {
            return None;
        }
        // « Cheval Blanc » is red: the words of the name itself say nothing about the colour.
        let says = |c: &str| all.iter().any(|w| w == c) && !own.contains(c);
        let wrong_color = match wine.color.as_str() {
            "red" => says("blanc") || says("rose"),
            // Without a word on the colour, a page that does not name the appellation is the château's red.
            "white" => says("rouge") || says("rose") || (said == 0 && !all.iter().any(|w| w == "blanc")),
            "rose" => !all.iter().any(|w| w == "rose"),
            "sparkling" => says("rose"),
            _ => says("rouge") || says("rose"),
        };
        if wrong_color
            || all
                .iter()
                .any(|w| matches!(w.as_str(), "coffret" | "caisse" | "lot" | "pack"))
        {
            return None;
        }
        let explained = |w: &String| {
            own.contains(w)
                || appellation.contains(&w)
                || grapes.contains(w)
                || vintage(w).is_some()
                || matches!(w.as_str(), "magnum" | "rouge" | "blanc" | "rose")
        };
        Some(all.iter().filter(|w| !explained(w)).count())
    };
    let max = if refused.len() < MAX_REFUSED { MAX_EXTRA } else { 0 };
    products
        .iter()
        .filter(|u| !refused.contains(u))
        .filter_map(|u| {
            let (s, id) = slug(u)?;
            Some((u.as_str(), extra(s).filter(|n| *n <= max)?, id))
        })
        // The closest one; the same wine listed twice: the latest page.
        .min_by_key(|(_, extra, id)| (*extra, std::cmp::Reverse(*id)))
        .map(|(u, extra, _)| if extra == 0 { Match::Sure(u) } else { Match::Maybe(u) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wine(producer: &str, name: &str, appellation: &str, color: &str, vintage: Option<i64>) -> Wanted {
        Wanted {
            producer: producer.into(),
            name: name.into(),
            appellation: appellation.into(),
            color: color.into(),
            vintage,
            size_ml: 750,
            ..Wanted::default()
        }
    }

    fn found(w: &Wanted, slugs: &[&str]) -> Option<String> {
        let urls: Vec<String> = slugs
            .iter()
            .enumerate()
            .map(|(i, s)| format!("https://shop/{s}/{}", i + 1))
            .collect();
        match find(w, &urls, &[])? {
            Match::Sure(u) => slug(u).map(|(s, _)| s.to_owned()),
            Match::Maybe(_) => None,
        }
    }

    #[test]
    fn finds_the_same_wine_only() {
        let sociando = wine("Château Sociando-Mallet", "", "Haut-Médoc", "red", Some(2015));
        let page = "chateau-sociando-mallet-2015";
        assert_eq!(found(&sociando, &[page]).as_deref(), Some(page));
        for other in [
            "chateau-sociando-mallet-2016",
            "la-demoiselle-de-sociando-mallet-2015",
            "chateau-sociando-mallet-2015-magnum",
            "coffret-chateau-sociando-mallet-2015",
        ] {
            assert_eq!(found(&sociando, &[other]), None, "{other}");
        }
        let magnum = Wanted {
            size_ml: 1500,
            ..sociando.clone()
        };
        assert_eq!(found(&magnum, &[page]), None);
        assert!(found(&magnum, &["chateau-sociando-mallet-2015-magnum"]).is_some());
        assert_eq!(
            found(
                &Wanted {
                    size_ml: 375,
                    ..sociando
                },
                &[page]
            ),
            None
        );
    }

    #[test]
    fn appellation_is_all_or_nothing() {
        let page = "e.-guigal-cotes-du-rhone-rouge-2020";
        assert!(found(&wine("Guigal", "", "Côtes du Rhône", "red", Some(2020)), &[page]).is_some());
        assert!(
            found(
                &wine("E. Guigal", "Côtes-du-Rhône", "Côtes-du-Rhône", "red", Some(2020)),
                &[page]
            )
            .is_some()
        );
        for a in ["Côtes du Rhône Villages", "Gigondas", ""] {
            assert_eq!(found(&wine("Guigal", "", a, "red", Some(2020)), &[page]), None, "{a}");
        }
    }

    #[test]
    fn owners_in_brackets_are_not_required() {
        let b = wine(
            "Maucaillou (Pascal et Magali Dourthe, propriété de Baurech)",
            "Le B par Maucaillou",
            "Bordeaux Supérieur",
            "red",
            Some(2022),
        );
        let page = "le-b-par-maucaillou-rouge-2022";
        let others = ["le-b-par-maucaillou-blanc-2022", "chateau-maucaillou-2022"];
        assert_eq!(found(&b, &[others[0], page, others[1]]).as_deref(), Some(page));
        assert_eq!(found(&b, &others), None);
    }

    #[test]
    fn suggests_the_closest_then_the_next() {
        let bonnet = wine(
            "Château Bonnet (EARL Perrachon)",
            "",
            "Moulin-à-Vent",
            "red",
            Some(2022),
        );
        let urls: Vec<String> = [
            "chateau-bonnet-moulin-a-vent-la-tres-vieille-parcelle-2022/1",
            "chateau-bonnet-moulin-a-vent-le-petit-brennay-2022/2",
            "chateau-bonnet-moulin-a-vent-le-petit-brennay-2021/3",
            "coffret-chateau-bonnet-moulin-a-vent-2022/4",
        ]
        .map(|s| format!("https://shop/{s}"))
        .to_vec();
        assert_eq!(find(&bonnet, &urls, &[]), Some(Match::Maybe(&urls[1])));
        assert_eq!(find(&bonnet, &urls, &urls[1..2]), Some(Match::Maybe(&urls[0])));
        assert_eq!(find(&bonnet, &urls, &urls[..2]), None);
        // Three refusals: no more questions, but a sure page is still found.
        let refused = ["a", "b", "c"].map(String::from);
        assert_eq!(find(&bonnet, &urls, &refused), None);
        let sure = vec!["https://shop/chateau-bonnet-moulin-a-vent-2022/5".to_owned()];
        assert_eq!(find(&bonnet, &sure, &refused), Some(Match::Sure(&sure[0])));
    }

    #[test]
    fn colour_must_agree() {
        let white = |p: &str, a: &str| wine(p, "", a, "white", Some(2018));
        assert_eq!(
            found(&white("Château Brown", "Pessac-Léognan"), &["chateau-brown-2018"]),
            None
        );
        assert!(found(&white("Château Brown", "Pessac-Léognan"), &["chateau-brown-blanc-2018"]).is_some());
        assert!(found(&white("Vacheron", "Sancerre"), &["domaine-vacheron-sancerre-2018"]).is_some());
        let red = |p: &str| wine(p, "", "", "red", Some(2018));
        assert_eq!(found(&red("Château Brown"), &["chateau-brown-blanc-2018"]), None);
        assert!(found(&red("Château Cheval Blanc"), &["chateau-cheval-blanc-2018"]).is_some());
        assert_eq!(
            found(&wine("Miraval", "", "", "rose", Some(2025)), &["miraval-2025"]),
            None
        );
        assert!(found(&wine("Miraval", "", "", "rose", Some(2025)), &["miraval-rose-2025"]).is_some());
    }

    #[test]
    fn no_vintage_and_no_name() {
        let nv = wine("Ruinart", "", "Champagne", "sparkling", None);
        assert!(found(&nv, &["champagne-ruinart-brut"]).is_some());
        assert_eq!(found(&nv, &["champagne-ruinart-2015"]), None);
        assert_eq!(found(&nv, &["champagne-ruinart-rose"]), None);
        assert_eq!(
            found(&wine("", "", "Champagne", "sparkling", None), &["champagne-brut"]),
            None
        );
    }

    #[test]
    fn reads_the_offer() {
        let page = |price: &str, currency: &str, stock: &str| {
            format!(
                r#"<script type="application/ld+json">[{{"@type":"BreadcrumbList"}},{{"@type":"Product","name":"Château X","offers":
                {{"price":"{price}","priceCurrency":"{currency}","availability":"https://schema.org/{stock}"}}}}]</script>"#
            )
        };
        let offer = |in_stock| {
            Some(Offer {
                name: "Château X".into(),
                price: 47.0,
                in_stock,
            })
        };
        assert_eq!(parse_offer(&page("47.00", "EUR", "OutOfStock")), offer(false));
        assert_eq!(parse_offer(&page("47.00", "EUR", "InStock")), offer(true));
        assert_eq!(parse_offer(&page("0", "EUR", "InStock")), None);
        assert_eq!(parse_offer(&page("47.00", "USD", "InStock")), None);
        assert_eq!(parse_offer("<html></html>"), None);
    }
}
