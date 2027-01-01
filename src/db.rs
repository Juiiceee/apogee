//! SQLite: versioned migrations and queries. The SQL is identical to the Python version's.

use std::collections::HashSet;
use std::path::Path;

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::{Map, Value, json};

use crate::compat::{self, from_sql, get, py_float, py_int, require, sql_f64, sql_or, to_sql, truthy};
use crate::domain::{self, Criterion, Kind, Orders, Placed, Slot, StockedWine, ZoneDims};
use crate::error::ApiError;
use crate::prices::{Offer, Wanted};
use crate::{shopping, stock, taste};

/// v1 = the Python version's schema, unchanged (no indexes).
const SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS zones (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL DEFAULT 'grid',
  rows INTEGER NOT NULL, cols INTEGER NOT NULL, sort INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS wines (
  id INTEGER PRIMARY KEY, name TEXT, producer TEXT, appellation TEXT, region TEXT, country TEXT,
  color TEXT NOT NULL DEFAULT 'red', vintage INTEGER, grapes TEXT, size_ml INTEGER DEFAULT 750,
  price REAL, purchased_at TEXT, purchased_from TEXT,
  drink_from INTEGER, drink_peak INTEGER, drink_until INTEGER, garde_source TEXT DEFAULT 'auto',
  notes TEXT, photo TEXT, created_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS bottles (
  id INTEGER PRIMARY KEY, wine_id INTEGER NOT NULL REFERENCES wines(id) ON DELETE CASCADE,
  zone_id INTEGER REFERENCES zones(id) ON DELETE SET NULL, row INTEGER, col INTEGER,
  status TEXT NOT NULL DEFAULT 'in', added_at TEXT NOT NULL, removed_at TEXT);
CREATE TABLE IF NOT EXISTS tastings (
  id INTEGER PRIMARY KEY, wine_id INTEGER NOT NULL REFERENCES wines(id) ON DELETE CASCADE,
  bottle_id INTEGER, date TEXT NOT NULL, rating REAL, notes TEXT, occasion TEXT, food TEXT);
";

/// v2 = local accounts and sessions (SHA-256 hash of the token).
const SCHEMA_V2: &str = "
CREATE TABLE users (
  id INTEGER PRIMARY KEY, username TEXT NOT NULL UNIQUE COLLATE NOCASE, password_hash TEXT NOT NULL,
  is_admin INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
CREATE TABLE sessions (
  token_hash TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL);
CREATE INDEX sessions_user ON sessions(user_id);
";

/// v3 = the AI-estimated drinking window is tagged `ai` (no longer `claude`, whatever the provider).
const SCHEMA_V3: &str = "UPDATE wines SET garde_source = 'ai' WHERE garde_source = 'claude';";

/// v4 = what the user says about their tastes (a single row), for the taste profile (#48).
const SCHEMA_V4: &str = "
CREATE TABLE taste_prefs (
  id INTEGER PRIMARY KEY CHECK (id = 1), likes TEXT, avoids TEXT, colors TEXT, budget REAL, style TEXT);
";

/// v5 = shopping lists proposed by the AI (#48), kept with the profile they were made from.
const SCHEMA_V5: &str = "
CREATE TABLE shopping_lists (
  id INTEGER PRIMARY KEY, created_at TEXT NOT NULL, mode TEXT NOT NULL, distance INTEGER,
  novelties INTEGER NOT NULL DEFAULT 0, profile TEXT, model TEXT);
CREATE TABLE shopping_items (
  id INTEGER PRIMARY KEY, list_id INTEGER NOT NULL REFERENCES shopping_lists(id) ON DELETE CASCADE,
  sort INTEGER NOT NULL DEFAULT 0, name TEXT, appellation TEXT, region TEXT, country TEXT, color TEXT,
  producers TEXT, vintages TEXT, price TEXT, why TEXT, kind TEXT NOT NULL DEFAULT 'safe',
  drink_from INTEGER, drink_until INTEGER, status TEXT NOT NULL DEFAULT 'todo',
  wine_id INTEGER REFERENCES wines(id) ON DELETE SET NULL);
CREATE INDEX shopping_items_list ON shopping_items(list_id);
";

/// v6 = minimum stock rules (#49): one wine, or a style; `notify` / `last_alert_at` for the alerts.
const SCHEMA_V6: &str = "
CREATE TABLE stock_rules (
  id INTEGER PRIMARY KEY, wine_id INTEGER REFERENCES wines(id) ON DELETE CASCADE,
  appellation TEXT, region TEXT, color TEXT, ready_only INTEGER NOT NULL DEFAULT 0,
  min_qty INTEGER NOT NULL, notify INTEGER NOT NULL DEFAULT 0, last_alert_at TEXT, created_at TEXT NOT NULL);
";

/// v7 = account photo: name of a file in `photos/`, like a wine's photo.
const SCHEMA_V7: &str = "ALTER TABLE users ADD COLUMN avatar TEXT;";

/// v8 = current shop prices: the switch (a single row), one price per wine and per day, and when each wine was
/// last looked up, found or not.
const SCHEMA_V8: &str = "
CREATE TABLE price_watch (id INTEGER PRIMARY KEY CHECK (id = 1), enabled INTEGER NOT NULL);
CREATE TABLE market_prices (
  id INTEGER PRIMARY KEY, wine_id INTEGER NOT NULL REFERENCES wines(id) ON DELETE CASCADE,
  date TEXT NOT NULL, price REAL NOT NULL, url TEXT NOT NULL, in_stock INTEGER NOT NULL,
  UNIQUE (wine_id, date));
ALTER TABLE wines ADD COLUMN price_checked_at TEXT;
";

/// v9 = shop pages looked at with the user: suggested (`maybe`, one per wine at most), confirmed (`yes`) or refused (`no`).
const SCHEMA_V9: &str = "
CREATE TABLE price_links (
  wine_id INTEGER NOT NULL REFERENCES wines(id) ON DELETE CASCADE, url TEXT NOT NULL, status TEXT NOT NULL,
  name TEXT NOT NULL, date TEXT NOT NULL, price REAL NOT NULL, in_stock INTEGER NOT NULL,
  PRIMARY KEY (wine_id, url));
";

/// v10 = settings of the household chosen in the app, one row per setting.
const SCHEMA_V10: &str = "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);";

/// v11 = what each zone is sorted by: criteria separated by commas, NULL = by likeness.
const SCHEMA_V11: &str = "ALTER TABLE zones ADD COLUMN sort_by TEXT;";

/// Migrations in order: migration at index i goes from version i to i + 1.
const MIGRATIONS: &[&str] = &[
    SCHEMA_V1, SCHEMA_V2, SCHEMA_V3, SCHEMA_V4, SCHEMA_V5, SCHEMA_V6, SCHEMA_V7, SCHEMA_V8, SCHEMA_V9, SCHEMA_V10,
    SCHEMA_V11,
];

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("la base est en version {found}, plus récente que ce binaire (version {supported})")]
    TooNew { found: i64, supported: i64 },
}

pub fn open(path: &Path) -> Result<Connection, DbError> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    migrate(&conn)?;
    keep_private(path, 0o600);
    Ok(conn)
}

/// Closes a file or folder to the other accounts of the machine: the database and its backups hold the password hashes.
/// Some file systems (network shares) have no such rights: not worth refusing to start.
pub fn keep_private(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        let rights = std::os::unix::fs::PermissionsExt::from_mode(mode);
        if let Err(e) = std::fs::set_permissions(path, rights) {
            tracing::warn!("droits de {} inchangés : {e}", path.display());
        }
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// Applies missing migrations, then creates the default zone if none exists (like `init()`).
/// An existing Python database (`user_version = 0`, tables present) moves to v1 with no other change:
/// the schema uses `IF NOT EXISTS`.
pub fn migrate(conn: &Connection) -> Result<(), DbError> {
    let supported = MIGRATIONS.len() as i64;
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if current > supported {
        return Err(DbError::TooNew {
            found: current,
            supported,
        });
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", i + 1))?;
    }
    let has_zone = conn
        .query_row("SELECT 1 FROM zones", [], |_| Ok(()))
        .optional()?
        .is_some();
    if !has_zone {
        conn.execute(
            "INSERT INTO zones(name, kind, rows, cols, sort) VALUES ('Casier', 'grid', 4, 6, 0)",
            [],
        )?;
    }
    Ok(())
}

// ---------- Helpers ----------

fn query_json(conn: &Connection, sql: &str, params: impl rusqlite::Params) -> rusqlite::Result<Vec<Value>> {
    let mut stmt = conn.prepare(sql)?;
    let names: Vec<String> = stmt.column_names().map(String::from).collect();
    let rows = stmt.query_map(params, |row| {
        let mut m = Map::with_capacity(names.len());
        for (i, name) in names.iter().enumerate() {
            m.insert(name.clone(), from_sql(row.get::<_, Sql>(i)?));
        }
        Ok(Value::Object(m))
    })?;
    rows.collect()
}

/// `datetime.now().isoformat(timespec="seconds")`, local time.
pub fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub fn current_year() -> i64 {
    i64::from(chrono::Datelike::year(&chrono::Local::now()))
}

fn ok() -> Value {
    json!({"ok": true})
}

fn place(slot: Option<Slot>) -> [Sql; 3] {
    match slot {
        Some(s) => [Sql::Integer(s.zone_id), Sql::Integer(s.row), Sql::Integer(s.col)],
        None => [Sql::Null, Sql::Null, Sql::Null],
    }
}

// ---------- Reads ----------

pub fn state(conn: &Connection) -> Result<Value, ApiError> {
    let zones = query_json(conn, "SELECT * FROM zones ORDER BY sort, id", [])?;
    let wines = query_json(
        conn,
        "
            SELECT w.*, (SELECT COUNT(*) FROM bottles b WHERE b.wine_id = w.id AND b.status = 'in') AS in_cellar,
                   (SELECT COUNT(*) FROM bottles b WHERE b.wine_id = w.id AND b.status != 'in') AS drunk,
                   (SELECT ROUND(AVG(rating), 1) FROM tastings t WHERE t.wine_id = w.id) AS avg_rating,
                   p.price AS market_price, p.date AS market_date, p.url AS market_url, p.in_stock AS market_in_stock,
                   l.url AS suggested_url, l.name AS suggested_name, l.price AS suggested_price
            FROM wines w LEFT JOIN market_prices p
              ON p.id = (SELECT id FROM market_prices WHERE wine_id = w.id ORDER BY date DESC LIMIT 1)
            LEFT JOIN price_links l ON l.wine_id = w.id AND l.status = 'maybe'
            ORDER BY w.created_at DESC",
        [],
    )?;
    let bottles = query_json(conn, "SELECT * FROM bottles WHERE status = 'in' ORDER BY id", [])?;
    let tastings = query_json(conn, "SELECT * FROM tastings ORDER BY date DESC, id DESC", [])?;
    let taste = taste_profile(conn)?;
    let shopping = shopping_lists(conn)?;
    let stock = stock_rules(conn)?;
    let (reference, rate) = reference(conn)?;
    Ok(
        json!({"zones": zones, "wines": wines, "bottles": bottles, "tastings": tastings, "year": current_year(),
              "taste": taste, "shopping": shopping, "stock": stock, "prices": prices_enabled(conn)?, "currency": currency(conn)?, "reference": reference, "rate": rate}),
    )
}

/// `GET /api/export`: everything in the state, plus the bottles no longer in the cellar. They have a list of their own:
/// an older version ignores it, instead of putting them back in the cellar.
pub fn export(conn: &Connection) -> Result<Value, ApiError> {
    let mut v = state(conn)?;
    v["gone_bottles"] = json!(query_json(
        conn,
        "SELECT * FROM bottles WHERE status != 'in' ORDER BY id",
        []
    )?);
    Ok(v)
}

// ---------- Taste profile ----------

pub fn taste_prefs(conn: &Connection) -> Result<taste::Prefs, ApiError> {
    let row = conn
        .query_row(
            "SELECT likes, avoids, colors, budget, style FROM taste_prefs WHERE id = 1",
            [],
            |r| {
                let list = |i: usize| -> rusqlite::Result<Vec<String>> {
                    Ok(taste::split_list(&r.get::<_, Option<String>>(i)?.unwrap_or_default()))
                };
                Ok(taste::Prefs {
                    likes: list(0)?,
                    avoids: list(1)?,
                    colors: list(2)?,
                    budget: r.get(3)?,
                    style: r.get(4)?,
                })
            },
        )
        .optional()?;
    Ok(row.unwrap_or_default())
}

fn opt_str(v: &Sql) -> Option<String> {
    compat::sql_truthy(v).then(|| compat::sql_str(v))
}

pub fn taste_profile(conn: &Connection) -> Result<Value, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT w.id, COALESCE(NULLIF(w.producer, ''), NULLIF(w.name, ''), w.appellation, '') || COALESCE(' ' || w.vintage, ''), w.color,
                w.appellation, w.region, w.grapes, t.rating
         FROM tastings t JOIN wines w ON w.id = t.wine_id WHERE t.rating IS NOT NULL",
    )?;
    // Columns read loosely (any SQLite type): a database edited by hand must not break the state.
    let tasted = stmt
        .query_map([], |r| {
            let v = |i: usize| r.get::<_, Sql>(i);
            Ok((r.get::<_, i64>(0)?, v(1)?, v(2)?, v(3)?, v(4)?, v(5)?, v(6)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|(wine_id, label, color, app, region, grapes, rating)| {
            Some(taste::Tasted {
                wine_id,
                label: compat::sql_str(&label),
                color: compat::sql_str(&color),
                appellation: opt_str(&app),
                region: opt_str(&region),
                grapes: opt_str(&grapes),
                rating: sql_f64(&rating)?,
            })
        })
        .collect::<Vec<_>>();
    let mut stmt = conn.prepare(
        "SELECT w.color, w.appellation, w.region, w.grapes, w.price,
                (SELECT COUNT(*) FROM bottles b WHERE b.wine_id = w.id AND b.status = 'in')
         FROM wines w",
    )?;
    let stocked = stmt
        .query_map([], |r| {
            let v = |i: usize| r.get::<_, Sql>(i);
            Ok(taste::Stocked {
                color: compat::sql_str(&v(0)?),
                appellation: opt_str(&v(1)?),
                region: opt_str(&v(2)?),
                grapes: opt_str(&v(3)?),
                price: sql_f64(&v(4)?),
                in_cellar: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(taste::profile(&tasted, &stocked, &taste_prefs(conn)?))
}

/// `PUT /api/taste`: replaces what the user said about their tastes. Missing keys are cleared.
pub fn save_taste_prefs(conn: &Connection, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let text = |k: &str| -> Result<Option<String>, ApiError> {
        let items: Vec<String> = match get(body, k) {
            Value::Null => Vec::new(),
            Value::String(s) => taste::split_list(s),
            Value::Array(a) => a.iter().filter_map(Value::as_str).flat_map(taste::split_list).collect(),
            _ => return Err(ApiError::bad(format!("« {k} » : liste attendue"))),
        };
        let joined = compat::strip_truncate(&items.join(", "), 300);
        Ok((!joined.is_empty()).then_some(joined))
    };
    let colors = text("colors")?;
    if let Some(c) = &colors
        && !taste::split_list(c).iter().all(|c| domain::is_color(c))
    {
        return Err(ApiError::bad("couleur inconnue"));
    }
    let budget = match get(body, "budget") {
        Value::Null => None,
        Value::String(s) if s.trim().is_empty() => None,
        v => Some(py_float(v)?),
    };
    if budget.is_some_and(|b| !(0.0..=100_000.0).contains(&b)) {
        return Err(ApiError::bad("budget invalide"));
    }
    let style = match get(body, "style") {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) if s == "classic" || s == "adventurous" => Some(s.clone()),
        _ => return Err(ApiError::bad("style invalide")),
    };
    conn.execute(
        "INSERT INTO taste_prefs(id, likes, avoids, colors, budget, style) VALUES (1, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET likes = excluded.likes, avoids = excluded.avoids,
           colors = excluded.colors, budget = excluded.budget, style = excluded.style",
        params![text("likes")?, text("avoids")?, colors, budget, style],
    )?;
    Ok(ok())
}

pub fn stats(conn: &Connection) -> Result<Value, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT w.producer, w.name, w.vintage, w.color, w.drink_from, w.drink_peak, w.drink_until, w.price,
                COUNT(b.id) AS n
         FROM wines w JOIN bottles b ON b.wine_id = w.id AND b.status = 'in' GROUP BY w.id ORDER BY w.id",
    )?;
    let year = |v: Sql| sql_f64(&v).filter(|&x| x != 0.0).map(|x| x as i64);
    let wines = stmt
        .query_map([], |r| {
            let (producer, name, vintage): (Sql, Sql, Sql) = (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok(StockedWine {
                n: r.get(8)?,
                color: sql_or(&r.get(3)?, ""),
                drink_from: year(r.get(4)?),
                drink_peak: year(r.get(5)?),
                drink_until: year(r.get(6)?),
                price: sql_f64(&r.get(7)?),
                label: format!(
                    "{} {} {}",
                    sql_or(&producer, ""),
                    sql_or(&name, ""),
                    sql_or(&vintage, "")
                )
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(domain::stats(&wines, current_year()))
}

/// Wines with at least one bottle in the cellar, for the « Tonight » pairing.
pub struct PairingWine {
    pub id: i64,
    /// Line sent to the AI.
    pub line: String,
}

pub fn pairing_wines(conn: &Connection) -> Result<Vec<PairingWine>, ApiError> {
    let mut stmt = conn.prepare(
        "
            SELECT w.id, w.name, w.producer, w.appellation, w.region, w.color, w.vintage, w.grapes,
                   w.drink_from, w.drink_peak, w.drink_until, COUNT(b.id) AS n
            FROM wines w JOIN bottles b ON b.wine_id = w.id AND b.status = 'in' GROUP BY w.id",
    )?;
    let rows = stmt.query_map([], |r| {
        let v = |i: usize| r.get::<_, Sql>(i);
        let (id, name, producer, appellation, region) = (r.get::<_, i64>(0)?, v(1)?, v(2)?, v(3)?, v(4)?);
        let (color, vintage, grapes, from, until) = (v(5)?, v(6)?, v(7)?, v(8)?, v(10)?);
        let place = if compat::sql_truthy(&appellation) {
            compat::sql_str(&appellation)
        } else {
            sql_or(&region, "")
        };
        let line = format!(
            "{id} | {} | {} {} | {place} | {} | {} | garde {}-{}",
            compat::sql_str(&color),
            sql_or(&producer, ""),
            sql_or(&name, ""),
            sql_or(&vintage, "NM"),
            sql_or(&grapes, ""),
            compat::sql_str(&from),
            compat::sql_str(&until),
        );
        Ok(PairingWine { id, line })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

// ---------- Wines ----------

const WINE_FIELDS: [&str; 18] = [
    "name",
    "producer",
    "appellation",
    "region",
    "country",
    "color",
    "vintage",
    "grapes",
    "size_ml",
    "price",
    "purchased_at",
    "purchased_from",
    "drink_from",
    "drink_peak",
    "drink_until",
    "garde_source",
    "notes",
    "photo",
];
const INT_FIELDS: [&str; 5] = ["vintage", "size_ml", "drink_from", "drink_peak", "drink_until"];

/// `clean_wine`: keeps only the known fields present in the body, normalised, in `WINE_FIELDS` order.
pub fn clean_wine(body: &Map<String, Value>) -> Result<Vec<(&'static str, Sql)>, ApiError> {
    let mut out = Vec::new();
    for f in WINE_FIELDS {
        let Some(raw) = body.get(f) else { continue };
        let mut v = match raw {
            Value::String(s) if s.trim().is_empty() => Value::Null,
            Value::String(s) => Value::String(s.trim().to_owned()),
            other => other.clone(),
        };
        if INT_FIELDS.contains(&f) && !v.is_null() {
            let n = compat::py_int_via_float(&v)?;
            // The browser draws the drinking window year by year: an absurd one would freeze it.
            if f != "size_ml" && !(0..=9999).contains(&n) {
                return Err(ApiError::bad("année invalide"));
            }
            v = Value::from(n);
        }
        if f == "price" && !v.is_null() {
            v = match &v {
                Value::String(s) => Value::from(py_float(&Value::String(s.replace(',', ".")))?),
                Value::Number(_) => Value::from(py_float(&v)?),
                _ => return Err(ApiError::bad("prix invalide")),
            };
        }
        if f == "color" && !v.as_str().is_some_and(domain::is_color) {
            v = Value::from("red");
        }
        if f == "photo" && truthy(&v) {
            match v.as_str() {
                Some(s) if crate::photos::is_photo_name(s) => {}
                Some(_) => v = Value::Null,
                None => return Err(ApiError::bad("photo invalide")),
            }
        }
        out.push((f, to_sql(&v)?));
    }
    Ok(out)
}

pub fn insert_wine(conn: &Connection, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let mut w = clean_wine(body)?;
    w.push(("created_at", Sql::Text(now())));
    let cols: Vec<&str> = w.iter().map(|(k, _)| *k).collect();
    let marks = vec!["?"; w.len()].join(",");
    conn.execute(
        &format!("INSERT INTO wines({}) VALUES ({marks})", cols.join(",")),
        params_from_iter(w.iter().map(|(_, v)| v)),
    )?;
    let wid = conn.last_insert_rowid();
    // Drunk on the spot (at a restaurant): the bottle goes straight to the journal, never to a slot.
    if let Some(tasting) = get(body, "tasting").as_object() {
        taste_wine(conn, wid, tasting)?;
    } else {
        add_bottles(conn, wid, quantity(body)?, &places(body)?, auto_place(body))?;
    }
    Ok(json!({"id": wid}))
}

/// Records a bottle drunk without having been in the cellar.
pub fn taste_wine(conn: &Connection, wine_id: i64, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let exists = conn
        .query_row("SELECT 1 FROM wines WHERE id = ?", [wine_id], |_| Ok(()))
        .optional()?;
    if exists.is_none() {
        return Ok(None);
    }
    add_bottles(conn, wine_id, 1, &[], false)?;
    drink_bottle(conn, conn.last_insert_rowid(), body)
}

pub fn update_wine(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let w = clean_wine(body)?;
    if !w.is_empty() {
        let before = wanted(conn, id)?;
        let sets: Vec<String> = w.iter().map(|(k, _)| format!("{k} = ?")).collect();
        let mut values: Vec<Sql> = w.into_iter().map(|(_, v)| v).collect();
        values.push(Sql::Integer(id));
        conn.execute(
            &format!("UPDATE wines SET {} WHERE id = ?", sets.join(", ")),
            params_from_iter(values),
        )?;
        // Another vintage or another cuvée now: the prices found were for something else.
        if wanted(conn, id)? != before {
            conn.execute("DELETE FROM market_prices WHERE wine_id = ?", [id])?;
            conn.execute("DELETE FROM price_links WHERE wine_id = ?", [id])?;
            conn.execute("UPDATE wines SET price_checked_at = NULL WHERE id = ?", [id])?;
        }
    }
    Ok(ok())
}

pub fn delete_wine(conn: &Connection, id: i64) -> Result<Value, ApiError> {
    conn.execute("DELETE FROM wines WHERE id = ?", [id])?;
    Ok(ok())
}

/// `POST /api/wines/:id/merge`: the wine `from` is the same as `id`. Its bottles (which stay in their slots),
/// tastings and links move to `id`, whose empty fields it fills; then it is deleted.
pub fn merge_wines(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let from = py_int(get(body, "from"))?;
    let identity = |w: i64| {
        conn.query_row(
            "SELECT vintage, color, COALESCE(size_ml, 750) FROM wines WHERE id = ?",
            [w],
            |r| Ok((r.get::<_, Sql>(0)?, r.get::<_, Sql>(1)?, r.get::<_, Sql>(2)?)),
        )
        .optional()
    };
    let (Some(a), Some(b)) = (identity(id)?, identity(from)?) else {
        return Ok(None);
    };
    if id == from || a != b {
        return Err(ApiError::bad("ces deux fiches ne sont pas le même vin"));
    }
    for table in ["bottles", "tastings", "shopping_items"] {
        conn.execute(&format!("UPDATE {table} SET wine_id = ? WHERE wine_id = ?"), [id, from])?;
    }
    conn.execute(
        "UPDATE OR IGNORE market_prices SET wine_id = ? WHERE wine_id = ?",
        [id, from],
    )?;
    conn.execute(
        "UPDATE OR IGNORE price_links SET wine_id = ? WHERE wine_id = ? AND status != 'maybe'",
        [id, from],
    )?;
    // One minimum stock per wine: the one of the page kept, if it has one.
    conn.execute(
        "UPDATE stock_rules SET wine_id = ?1 WHERE wine_id = ?2
         AND NOT EXISTS (SELECT 1 FROM stock_rules WHERE wine_id = ?1)",
        [id, from],
    )?;
    // The drinking window goes as a whole.
    conn.execute(
        "UPDATE wines SET (drink_from, drink_peak, drink_until, garde_source) =
           (SELECT drink_from, drink_peak, drink_until, garde_source FROM wines WHERE id = ?2)
         WHERE id = ?1 AND drink_from IS NULL AND drink_until IS NULL",
        [id, from],
    )?;
    for f in [
        "name",
        "producer",
        "appellation",
        "region",
        "country",
        "grapes",
        "price",
        "purchased_at",
        "purchased_from",
        "photo",
    ] {
        conn.execute(
            &format!("UPDATE wines SET {f} = COALESCE({f}, (SELECT {f} FROM wines WHERE id = ?2)) WHERE id = ?1"),
            [id, from],
        )?;
    }
    // Notes are never lost: both are kept when they differ.
    conn.execute(
        "UPDATE wines SET notes = CASE WHEN COALESCE(wines.notes, '') = '' THEN o.notes
                                       ELSE wines.notes || char(10) || o.notes END
         FROM (SELECT notes FROM wines WHERE id = ?2) AS o
         WHERE wines.id = ?1 AND COALESCE(o.notes, '') NOT IN ('', COALESCE(wines.notes, ''))",
        [id, from],
    )?;
    delete_wine(conn, from).map(Some)
}

/// `int(b.get("quantity") or 1)`.
pub fn quantity(body: &Map<String, Value>) -> Result<i64, ApiError> {
    let q = get(body, "quantity");
    if truthy(q) { py_int(q) } else { Ok(1) }
}

/// `b.get("auto_place", True)`.
pub fn auto_place(body: &Map<String, Value>) -> bool {
    body.get("auto_place").is_none_or(truthy)
}

/// `places`: the slots chosen by hand (`[{zone_id, row, col}]`), for the first bottles.
pub fn places(body: &Map<String, Value>) -> Result<Vec<Slot>, ApiError> {
    let invalid = || ApiError::bad("emplacement invalide");
    let list = match get(body, "places") {
        Value::Null => return Ok(Vec::new()),
        v => v.as_array().ok_or_else(invalid)?,
    };
    let at = |p: &Value, k: &str| p.get(k).and_then(coord).ok_or_else(invalid);
    list.iter()
        .map(|p| {
            Ok(Slot {
                zone_id: at(p, "zone_id")?,
                row: at(p, "row")?,
                col: at(p, "col")?,
            })
        })
        .collect()
}

/// Takes the `chosen` slots out of the free ones; refuses a slot taken, unknown or given twice.
fn take_slots(free: &mut Vec<Slot>, chosen: &[Slot]) -> Result<(), ApiError> {
    for slot in chosen {
        let i = free
            .iter()
            .position(|s| s == slot)
            .ok_or_else(|| ApiError::bad("cette place n'est plus libre"))?;
        free.remove(i);
    }
    Ok(())
}

/// The first bottles go to the `chosen` slots, the others next to alike bottles if `auto_place`, else unplaced.
pub fn add_bottles(
    conn: &Connection,
    wine_id: i64,
    qty: i64,
    chosen: &[Slot],
    auto_place: bool,
) -> Result<(), ApiError> {
    let qty = usize::try_from(domain::clamp_quantity(qty)).unwrap_or(1);
    let mut slots = chosen.to_vec();
    if auto_place || !chosen.is_empty() {
        let mut free = free_slots(conn, None)?;
        take_slots(&mut free, chosen)?;
        if auto_place && let Some(w) = wine_kind(conn, wine_id)? {
            let mut placed = placed_bottles(conn)?;
            placed.extend(chosen.iter().map(|&slot| Placed { kind: w.clone(), slot }));
            let rest = qty.saturating_sub(chosen.len());
            slots.extend(domain::place(&mut free, &mut placed, &w, rest, &zone_orders(conn)?));
        }
    }
    let added = now();
    for i in 0..qty {
        let [z, r, c] = place(slots.get(i).copied());
        conn.execute(
            "INSERT INTO bottles(wine_id, zone_id, row, col, added_at) VALUES (?,?,?,?,?)",
            params![wine_id, z, r, c, added],
        )?;
    }
    Ok(())
}

/// `POST /api/places`: where `quantity` bottles would go, and why. The wine is `wine_id`, or the fields of a new one.
/// With `wines`, a list of such wines to put away together: `{"wines": [...]}`, in the same order.
pub fn suggest_places(conn: &Connection, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let list: Vec<&Map<String, Value>> = match get(body, "wines") {
        Value::Null => vec![body],
        Value::Array(l) if l.len() <= 200 => l.iter().filter_map(Value::as_object).collect(),
        _ => return Err(ApiError::bad("liste « wines » invalide")),
    };
    let (mut free, mut placed) = (free_slots(conn, None)?, placed_bottles(conn)?);
    // The slots chosen by hand first, for all the wines: the others go around them.
    let mut todo = Vec::new();
    for (new_id, item) in (1..).zip(list) {
        let w = match get(item, "wine_id") {
            Value::Null => {
                let fields = clean_wine(item)?;
                let f = |k: &str| fields.iter().find(|(n, _)| *n == k).map_or(&Sql::Null, |(_, v)| v);
                kind(-new_id, KIND_FIELDS.map(f))
            }
            id => match wine_kind(conn, py_int(id)?)? {
                Some(w) => w,
                None => return Ok(None),
            },
        };
        let chosen = places(item)?;
        take_slots(&mut free, &chosen)?;
        placed.extend(chosen.iter().map(|&slot| Placed { kind: w.clone(), slot }));
        let qty = usize::try_from(domain::clamp_quantity(quantity(item)?)).unwrap_or(1);
        todo.push((w, qty.saturating_sub(chosen.len())));
    }
    let orders = zone_orders(conn)?;
    let mut out = Vec::new();
    for (w, n) in todo {
        let around = placed.len();
        let slots = domain::place(&mut free, &mut placed, &w, n, &orders);
        let why = slots
            .first()
            .and_then(|&s| domain::slot_reason(&placed[..around], &w, s));
        let slots: Vec<Value> = slots
            .iter()
            .map(|s| json!({"zone_id": s.zone_id, "row": s.row, "col": s.col}))
            .collect();
        out.push(json!({"places": slots, "why": why}));
    }
    Ok(Some(if get(body, "wines").is_null() {
        out.swap_remove(0)
    } else {
        json!({"wines": out})
    }))
}

/// The columns that `kind` reads, in its order.
const KIND_FIELDS: [&str; 8] = [
    "color",
    "appellation",
    "region",
    "drink_until",
    "drink_from",
    "drink_peak",
    "producer",
    "vintage",
];

fn kind(wine: i64, [color, appellation, region, until, from, peak, producer, vintage]: [&Sql; 8]) -> Kind {
    let int = |v: &Sql| match v {
        Sql::Integer(y) => Some(*y),
        _ => None,
    };
    let maturity = domain::maturity(int(from), int(peak), int(until), current_year());
    Kind {
        wine,
        color: opt_str(color).unwrap_or_else(|| "red".into()),
        appellation: opt_str(appellation),
        region: opt_str(region),
        drink_until: int(until),
        stage: domain::stage(maturity),
        producer: opt_str(producer),
        vintage: int(vintage),
    }
}

/// The `kind` of a row that starts with the id of the wine, then `KIND_FIELDS`.
fn row_kind(r: &rusqlite::Row<'_>) -> rusqlite::Result<Kind> {
    let mut v = Vec::with_capacity(KIND_FIELDS.len());
    for i in 1..=KIND_FIELDS.len() {
        v.push(r.get::<_, Sql>(i)?);
    }
    Ok(kind(r.get(0)?, std::array::from_fn(|i| &v[i])))
}

fn wine_kind(conn: &Connection, id: i64) -> Result<Option<Kind>, ApiError> {
    Ok(conn
        .query_row(
            &format!("SELECT id, {} FROM wines WHERE id = ?", KIND_FIELDS.join(", ")),
            [id],
            row_kind,
        )
        .optional()?)
}

fn placed_bottles(conn: &Connection) -> Result<Vec<Placed>, ApiError> {
    Ok(bottles_in_place(conn)?.into_iter().map(|(_, p)| p).collect())
}

/// The same with the id of each bottle.
fn bottles_in_place(conn: &Connection) -> Result<Vec<(i64, Placed)>, ApiError> {
    Ok(conn
        .prepare(&format!(
            "SELECT w.id, {}, b.zone_id, b.row, b.col, b.id
             FROM bottles b JOIN wines w ON w.id = b.wine_id
             WHERE b.status = 'in' AND b.zone_id IS NOT NULL AND b.row IS NOT NULL AND b.col IS NOT NULL
             ORDER BY b.id",
            KIND_FIELDS.map(|f| format!("w.{f}")).join(", ")
        ))?
        .query_map([], |r| {
            let placed = Placed {
                kind: row_kind(r)?,
                slot: Slot {
                    zone_id: r.get(9)?,
                    row: r.get(10)?,
                    col: r.get(11)?,
                },
            };
            Ok((r.get(12)?, placed))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn parse_order(text: &str) -> Vec<Criterion> {
    text.split(',').filter_map(Criterion::parse).collect()
}

fn zone_orders(conn: &Connection) -> Result<Orders, ApiError> {
    Ok(conn
        .prepare("SELECT id, sort_by FROM zones WHERE sort_by IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, parse_order(&r.get::<_, String>(1)?))))?
        .filter(|r| !matches!(r, Ok((_, by)) if by.is_empty()))
        .collect::<rusqlite::Result<_>>()?)
}

/// `PUT /api/zones/:id/order`: `{"by": ["stage", "color"]}`; an empty list goes back to the likeness of the wines.
pub fn save_zone_order(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let invalid = || ApiError::bad("critères de rangement invalides");
    let by = get(body, "by").as_array().ok_or_else(invalid)?;
    let names: Vec<&str> = by.iter().filter_map(Value::as_str).collect();
    let once = names.iter().collect::<HashSet<_>>().len() == by.len();
    if !once || !names.iter().all(|n| Criterion::parse(n).is_some()) {
        return Err(invalid());
    }
    let text = (!names.is_empty()).then(|| names.join(","));
    let n = conn.execute("UPDATE zones SET sort_by = ? WHERE id = ?", params![text, id])?;
    Ok((n > 0).then(ok))
}

/// The order of an exported zone (`sort_by`), if it has one.
pub fn import_zone_order(conn: &Connection, id: i64, zone: &Map<String, Value>) -> Result<(), ApiError> {
    if let Some(text) = get(zone, "sort_by").as_str() {
        let by: Vec<&str> = text.split(',').collect();
        save_zone_order(conn, id, json!({"by": by}).as_object().unwrap_or(&Map::new()))?;
    }
    Ok(())
}

/// `POST /api/tidy`: the moves that put each zone in its best order. A bottle never changes zone: the one it is in
/// may have been chosen (a wine fridge), and the bottles « to place » have their own button.
/// `{"started": [1]}`: zones being tidied, to be finished as announced.
pub fn tidy(conn: &Connection, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let started = get(body, "started").as_array().cloned().unwrap_or_default();
    let zones = conn
        .prepare("SELECT id, rows, cols FROM zones ORDER BY sort, id")?
        .query_map([], |r| {
            Ok(ZoneDims {
                id: r.get(0)?,
                rows: r.get(1)?,
                cols: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let bottles = bottles_in_place(conn)?;
    let orders = zone_orders(conn)?;
    let mut moves = Vec::new();
    for zone in zones {
        let here: Vec<_> = bottles
            .iter()
            .filter(|(_, p)| p.slot.zone_id == zone.id)
            .cloned()
            .collect();
        let by = orders.get(&zone.id).map_or(&[][..], Vec::as_slice);
        let finish = started.contains(&zone.id.into());
        for (id, to) in domain::tidy(zone, &here, by, finish) {
            moves.push(json!({"bottle_id": id, "zone_id": to.zone_id, "row": to.row, "col": to.col}));
        }
    }
    Ok(json!({"moves": moves}))
}

/// Free slots, optionally limited to one zone (filter applied as received, as in Python).
fn free_slots(conn: &Connection, zone_filter: Option<&Sql>) -> Result<Vec<Slot>, ApiError> {
    let read = |r: &rusqlite::Row<'_>| {
        Ok(ZoneDims {
            id: r.get(0)?,
            rows: r.get(1)?,
            cols: r.get(2)?,
        })
    };
    let zones = match zone_filter {
        Some(id) => conn
            .prepare("SELECT id, rows, cols FROM zones WHERE id = ? ORDER BY sort, id")?
            .query_map([id], read)?
            .collect::<rusqlite::Result<Vec<_>>>()?,
        None => conn
            .prepare("SELECT id, rows, cols FROM zones ORDER BY sort, id")?
            .query_map([], read)?
            .collect::<rusqlite::Result<Vec<_>>>()?,
    };
    let used = conn
        .prepare("SELECT zone_id, row, col FROM bottles WHERE status = 'in' AND zone_id IS NOT NULL")?
        .query_map([], |r| {
            Ok(match (r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?) {
                (Some(row), Some(col)) => Some(Slot {
                    zone_id: r.get(0)?,
                    row,
                    col,
                }),
                _ => None,
            })
        })?
        .filter_map(|r| r.transpose())
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    Ok(domain::free_slots(&zones, &used))
}

// ---------- Bottles ----------

struct Bottle {
    wine_id: i64,
    slot: Option<Slot>,
}

fn bottle_in(conn: &Connection, id: i64) -> Result<Option<Bottle>, ApiError> {
    Ok(conn
        .query_row(
            "SELECT wine_id, zone_id, row, col FROM bottles WHERE id = ? AND status = 'in'",
            [id],
            |r| {
                let slot = match (
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ) {
                    (Some(zone_id), Some(row), Some(col)) => Some(Slot { zone_id, row, col }),
                    _ => None,
                };
                Ok(Bottle {
                    wine_id: r.get(0)?,
                    slot,
                })
            },
        )
        .optional()?)
}

fn set_place(conn: &Connection, id: i64, slot: Option<Slot>) -> rusqlite::Result<usize> {
    let [z, r, c] = place(slot);
    conn.execute(
        "UPDATE bottles SET zone_id = ?, row = ?, col = ? WHERE id = ?",
        params![z, r, c, id],
    )
}

/// Integer for a coordinate (accepts `3` and `3.0`, like Python comparisons).
fn coord(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        _ => None,
    }
}

pub fn move_bottle(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let Some(bt) = bottle_in(conn, id)? else {
        return Ok(None);
    };
    let zone_id = get(body, "zone_id");
    if zone_id.is_null() {
        set_place(conn, id, None)?;
        return Ok(Some(ok()));
    }
    let invalid = || ApiError::bad("emplacement invalide");
    let zid = coord(zone_id).ok_or_else(invalid)?;
    let zone = conn
        .query_row("SELECT id, rows, cols FROM zones WHERE id = ?", [zid], |r| {
            Ok(ZoneDims {
                id: r.get(0)?,
                rows: r.get(1)?,
                cols: r.get(2)?,
            })
        })
        .optional()?;
    let (row, col) = (
        coord(get(body, "row")).ok_or_else(invalid)?,
        coord(get(body, "col")).ok_or_else(invalid)?,
    );
    let zone = zone.filter(|z| domain::slot_in_zone(z, row, col)).ok_or_else(invalid)?;
    let to = Slot {
        zone_id: zone.id,
        row,
        col,
    };
    let occupant: Option<i64> = conn
        .query_row(
            "SELECT id FROM bottles WHERE status = 'in' AND zone_id = ? AND row = ? AND col = ?",
            params![to.zone_id, to.row, to.col],
            |r| r.get(0),
        )
        .optional()?;
    for (bid, slot) in domain::plan_move(id, bt.slot, to, occupant) {
        set_place(conn, bid, slot)?;
    }
    Ok(Some(ok()))
}

pub fn drink_bottle(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let Some(bt) = bottle_in(conn, id)? else {
        return Ok(None);
    };
    let gifted = truthy(get(body, "gifted"));
    let status = if gifted { "gifted" } else { "drunk" };
    let date = get(body, "date");
    let day = if truthy(date) {
        to_sql(date)?
    } else {
        Sql::Text(today())
    };
    conn.execute(
        "UPDATE bottles SET status = ?, removed_at = ?, zone_id = NULL, row = NULL, col = NULL WHERE id = ?",
        params![status, day, id],
    )?;
    if !gifted {
        let rating = match get(body, "rating") {
            Value::Null => Sql::Null,
            Value::String(s) if s.is_empty() => Sql::Null,
            r => Sql::Real(py_float(r)?),
        };
        conn.execute(
            "INSERT INTO tastings(wine_id, bottle_id, date, rating, notes, occasion, food) VALUES (?,?,?,?,?,?,?)",
            params![
                bt.wine_id,
                id,
                day,
                rating,
                to_sql(get(body, "notes"))?,
                to_sql(get(body, "occasion"))?,
                to_sql(get(body, "food"))?
            ],
        )?;
    }
    Ok(Some(ok()))
}

pub fn delete_bottle(conn: &Connection, id: i64) -> Result<Value, ApiError> {
    conn.execute("DELETE FROM bottles WHERE id = ?", [id])?;
    Ok(ok())
}

pub fn autoplace(conn: &Connection, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let loose: Vec<(i64, i64)> = conn
        .prepare("SELECT id, wine_id FROM bottles WHERE status = 'in' AND zone_id IS NULL ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let zone = get(body, "zone_id");
    let filter = if truthy(zone) { Some(to_sql(zone)?) } else { None };
    let (mut free, mut placed) = (free_slots(conn, filter.as_ref())?, placed_bottles(conn)?);
    let orders = zone_orders(conn)?;
    for same in loose.chunk_by(|a, b| a.1 == b.1) {
        let Some(w) = wine_kind(conn, same[0].1)? else { continue };
        let slots = domain::place(&mut free, &mut placed, &w, same.len(), &orders);
        for (&(bid, _), slot) in same.iter().zip(slots) {
            set_place(conn, bid, Some(slot))?;
        }
    }
    Ok(ok())
}

// ---------- Tastings ----------

/// ⚠ Replaces all 5 columns: a missing key becomes NULL (as in Python).
pub fn update_tasting(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let v = |k| to_sql(get(body, k));
    conn.execute(
        "UPDATE tastings SET date = ?, rating = ?, notes = ?, occasion = ?, food = ? WHERE id = ?",
        params![v("date")?, v("rating")?, v("notes")?, v("occasion")?, v("food")?, id],
    )?;
    Ok(ok())
}

pub fn delete_tasting(conn: &Connection, id: i64) -> Result<Value, ApiError> {
    conn.execute("DELETE FROM tastings WHERE id = ?", [id])?;
    Ok(ok())
}

// ---------- Zones ----------

fn zone_name(body: &Map<String, Value>) -> Result<String, ApiError> {
    let name = require(body, "name")?
        .as_str()
        .ok_or_else(|| ApiError::bad("nom de zone invalide"))?;
    let name = name.trim();
    Ok(if name.is_empty() {
        "Zone".to_owned()
    } else {
        name.to_owned()
    })
}

fn zone_kind(body: &Map<String, Value>) -> Result<Sql, ApiError> {
    body.get("kind").map_or(Ok(Sql::Text("grid".into())), to_sql)
}

fn zone_dim(body: &Map<String, Value>, key: &str) -> Result<i64, ApiError> {
    Ok(domain::clamp_dim(py_int(require(body, key)?)?))
}

pub fn insert_zone(conn: &Connection, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let (name, kind) = (zone_name(body)?, zone_kind(body)?);
    let (rows, cols) = (zone_dim(body, "rows")?, zone_dim(body, "cols")?);
    // ⚠ `int(b.get("sort") or 99)`: a sort of 0 becomes 99.
    let sort = get(body, "sort");
    let sort = if truthy(sort) { py_int(sort)? } else { 99 };
    conn.execute(
        "INSERT INTO zones(name, kind, rows, cols, sort) VALUES (?,?,?,?,?)",
        params![name, kind, rows, cols, sort],
    )?;
    Ok(ok())
}

pub fn update_zone(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let (rows, cols) = (zone_dim(body, "rows")?, zone_dim(body, "cols")?);
    // Bottles outside the new size → « to place ».
    conn.execute(
        "UPDATE bottles SET zone_id = NULL, row = NULL, col = NULL WHERE zone_id = ? AND (row >= ? OR col >= ?)",
        params![id, rows, cols],
    )?;
    let (name, kind) = (zone_name(body)?, zone_kind(body)?);
    conn.execute(
        "UPDATE zones SET name = ?, kind = ?, rows = ?, cols = ? WHERE id = ?",
        params![name, kind, rows, cols, id],
    )?;
    Ok(ok())
}

pub fn delete_zone(conn: &Connection, id: i64) -> Result<Value, ApiError> {
    conn.execute(
        "UPDATE bottles SET zone_id = NULL, row = NULL, col = NULL WHERE zone_id = ?",
        [id],
    )?;
    conn.execute("DELETE FROM zones WHERE id = ?", [id])?;
    Ok(ok())
}

// ---------- Minimum stock ----------

/// Every rule with the number of bottles that count for it (`have`), in creation order.
pub fn stock_rules(conn: &Connection) -> Result<Value, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT w.id, w.appellation, w.region, w.color, w.drink_from, w.drink_peak, w.drink_until, COUNT(b.id)
         FROM wines w JOIN bottles b ON b.wine_id = w.id AND b.status = 'in' GROUP BY w.id",
    )?;
    let year_of = |v: &Sql| sql_f64(v).map(|f| f as i64);
    let wines = stmt
        .query_map([], |r| {
            let v = |i: usize| r.get::<_, Sql>(i);
            Ok(stock::Stocked {
                id: r.get(0)?,
                appellation: opt_str(&v(1)?),
                region: opt_str(&v(2)?),
                color: compat::sql_str(&v(3)?),
                drink_from: year_of(&v(4)?),
                drink_peak: year_of(&v(5)?),
                drink_until: year_of(&v(6)?),
                n: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = conn
        .prepare("SELECT id, wine_id, appellation, region, color, ready_only, min_qty FROM stock_rules ORDER BY id")?;
    let rules = stmt
        .query_map([], |r| {
            Ok(stock::Rule {
                id: r.get(0)?,
                wine_id: r.get(1)?,
                appellation: r.get(2)?,
                region: r.get(3)?,
                color: r.get(4)?,
                ready_only: r.get::<_, i64>(5)? != 0,
                min_qty: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let year = current_year();
    Ok(Value::Array(
        rules.iter().map(|r| r.to_json(r.have(&wines, year))).collect(),
    ))
}

fn check_stock_wine(conn: &Connection, rule: &stock::Rule) -> Result<(), ApiError> {
    if let Some(w) = rule.wine_id {
        let exists = conn
            .query_row("SELECT 1 FROM wines WHERE id = ?", [w], |_| Ok(()))
            .optional()?;
        if exists.is_none() {
            return Err(ApiError::bad("vin introuvable"));
        }
    }
    Ok(())
}

/// `POST /api/stock`. One rule per wine: a second one on the same wine replaces its quantity.
pub fn insert_stock_rule(conn: &Connection, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let rule = stock::parse(body)?;
    check_stock_wine(conn, &rule)?;
    if let Some(w) = rule.wine_id {
        let existing: Option<i64> = conn
            .query_row("SELECT id FROM stock_rules WHERE wine_id = ?", [w], |r| r.get(0))
            .optional()?;
        if let Some(id) = existing {
            conn.execute(
                "UPDATE stock_rules SET min_qty = ?, ready_only = ? WHERE id = ?",
                params![rule.min_qty, rule.ready_only, id],
            )?;
            return Ok(json!({"id": id}));
        }
    }
    conn.execute(
        "INSERT INTO stock_rules(wine_id, appellation, region, color, ready_only, min_qty, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![
            rule.wine_id,
            rule.appellation,
            rule.region,
            rule.color,
            rule.ready_only,
            rule.min_qty,
            now()
        ],
    )?;
    Ok(json!({"id": conn.last_insert_rowid()}))
}

pub fn update_stock_rule(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let rule = stock::parse(body)?;
    check_stock_wine(conn, &rule)?;
    let n = conn.execute(
        "UPDATE stock_rules SET wine_id = ?, appellation = ?, region = ?, color = ?, ready_only = ?, min_qty = ?
         WHERE id = ?",
        params![
            rule.wine_id,
            rule.appellation,
            rule.region,
            rule.color,
            rule.ready_only,
            rule.min_qty,
            id
        ],
    )?;
    Ok((n > 0).then(ok))
}

pub fn delete_stock_rule(conn: &Connection, id: i64) -> Result<Value, ApiError> {
    conn.execute("DELETE FROM stock_rules WHERE id = ?", [id])?;
    Ok(ok())
}

// ---------- Shopping lists ----------

/// The 20 most recent lists, newest first, each with its items in order.
pub fn shopping_lists(conn: &Connection) -> Result<Value, ApiError> {
    let mut lists = query_json(
        conn,
        "SELECT id, created_at, mode, distance, novelties, model FROM shopping_lists ORDER BY id DESC LIMIT 20",
        [],
    )?;
    for l in &mut lists {
        let id = l["id"].as_i64().unwrap_or_default();
        let items = query_json(
            conn,
            "SELECT id, name, appellation, region, country, color, producers, vintages, price, why, kind,
                    drink_from, drink_until, status, wine_id
             FROM shopping_items WHERE list_id = ? ORDER BY sort, id",
            [id],
        )?;
        l["novelties"] = Value::Bool(l["novelties"].as_i64().unwrap_or_default() != 0);
        l["items"] = Value::Array(items);
    }
    Ok(Value::Array(lists))
}

type CellarRow = (Sql, Sql, Sql, Sql, Sql, Sql, Sql, Sql, i64);

/// What the AI needs to know: profile, cellar, holes, and what was already proposed.
pub fn shopping_context(conn: &Connection, year: i64) -> Result<shopping::Context, ApiError> {
    let profile = taste_profile(conn)?;
    let mut stmt = conn.prepare(
        "SELECT w.producer, w.name, w.appellation, w.region, w.color, w.vintage, w.drink_from, w.drink_until,
                COUNT(b.id) AS n
         FROM wines w JOIN bottles b ON b.wine_id = w.id AND b.status = 'in' GROUP BY w.id ORDER BY n DESC",
    )?;
    let rows: Vec<CellarRow> = stmt
        .query_map([], |r| {
            let v = |i: usize| r.get::<_, Sql>(i);
            Ok((
                v(0)?,
                v(1)?,
                v(2)?,
                v(3)?,
                v(4)?,
                v(5)?,
                v(6)?,
                v(7)?,
                r.get::<_, i64>(8)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let year_of = |v: &Sql| sql_f64(v).map(|f| f as i64);
    let mut cellar = Vec::new();
    let mut colors = std::collections::HashSet::new();
    let windows: Vec<_> = rows.iter().map(|r| (year_of(&r.6), year_of(&r.7), r.8)).collect();
    for (producer, name, app, region, color, vintage, _, _, n) in &rows {
        colors.insert(compat::sql_str(color));
        // The prompt stays short: the most stocked wines are enough to know what is already there.
        if cellar.len() >= 150 {
            continue;
        }
        let place = if compat::sql_truthy(app) {
            compat::sql_str(app)
        } else {
            sql_or(region, "")
        };
        let label = [sql_or(producer, ""), sql_or(name, ""), place, sql_or(vintage, "NM")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        cellar.push(format!("{label} ({}, {n} btl)", compat::sql_str(color)));
    }
    let mut gaps = Vec::new();
    if !rows.is_empty() {
        for c in ["red", "white", "sparkling"] {
            if !colors.contains(c) {
                gaps.push(format!("aucun vin de couleur « {c} »"));
            }
        }
        let empty = shopping::empty_years(&windows, year);
        if !empty.is_empty() {
            let years = empty.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
            gaps.push(format!("rien de prêt à boire en {years}"));
        }
    }
    // Favourites (16/20 and up) with at most one bottle left.
    let mut stmt = conn.prepare(
        "SELECT COALESCE(NULLIF(w.producer, ''), w.name, w.appellation) || COALESCE(' ' || w.vintage, ''), MAX(t.rating),
                (SELECT COUNT(*) FROM bottles b WHERE b.wine_id = w.id AND b.status = 'in') AS n
         FROM tastings t JOIN wines w ON w.id = t.wine_id
         GROUP BY w.id HAVING MAX(t.rating) >= 16 AND n <= 1",
    )?;
    let low = stmt
        .query_map([], |r| {
            Ok((r.get::<_, Sql>(0)?, r.get::<_, Sql>(1)?, r.get::<_, i64>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (label, rating, n) in low {
        let left = if n == 0 {
            "plus aucune bouteille"
        } else {
            "plus qu'une bouteille"
        };
        gaps.push(format!(
            "coup de cœur presque épuisé : {} ({}/20), {left}",
            compat::sql_str(&label),
            shopping::score(&sql_f64(&rating).map_or(Value::Null, Value::from))
        ));
    }
    let item_lines = |status: &str| -> Result<Vec<String>, ApiError> {
        let mut stmt = conn.prepare(
            "SELECT name, appellation, producers FROM shopping_items WHERE status = ? ORDER BY id DESC LIMIT 60",
        )?;
        let v = stmt
            .query_map([status], |r| {
                let v = |i: usize| r.get::<_, Sql>(i);
                Ok([sql_or(&v(0)?, ""), sql_or(&v(1)?, ""), sql_or(&v(2)?, "")]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    };
    Ok(shopping::Context {
        currency: match currency(conn)? {
            c if c == "EUR" => "€".into(),
            c => c,
        },
        profile,
        cellar,
        gaps,
        rejected: item_lines("no")?,
        pending: item_lines("todo")?,
    })
}

/// `PUT /api/shopping/items/:id`: `todo`, `bought` (optionally with the wine added) or `no`.
pub fn update_shopping_item(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let status = match get(body, "status").as_str() {
        Some(s @ ("todo" | "bought" | "no")) => s,
        _ => return Err(ApiError::bad("statut invalide")),
    };
    // The wine is kept only for a purchase; any other status unlinks it.
    let wine_id = match (status, get(body, "wine_id")) {
        (_, Value::Null) => None,
        ("bought", v) => {
            let w = py_int(v)?;
            let exists = conn
                .query_row("SELECT 1 FROM wines WHERE id = ?", [w], |_| Ok(()))
                .optional()?;
            if exists.is_none() {
                return Err(ApiError::bad("vin introuvable"));
            }
            Some(w)
        }
        _ => None,
    };
    let n = conn.execute(
        "UPDATE shopping_items SET status = ?, wine_id = ? WHERE id = ?",
        params![status, wine_id, id],
    )?;
    Ok((n > 0).then(ok))
}

pub fn insert_shopping_item(conn: &Connection, list: i64, sort: i64, it: &shopping::Item) -> Result<(), ApiError> {
    conn.execute(
        "INSERT INTO shopping_items(list_id, sort, name, appellation, region, country, color, producers, vintages,
                                    price, why, kind, drink_from, drink_until)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            list,
            sort,
            it.name,
            it.appellation,
            it.region,
            it.country,
            it.color,
            it.producers,
            it.vintages,
            it.price,
            it.why,
            it.kind,
            it.drink_from,
            it.drink_until
        ],
    )?;
    Ok(())
}

/// What a refill needs: the list's request, with `count` = the wines missing to reach `ITEMS`
/// (proposals « not for me » do not count).
pub fn shopping_list_ask(conn: &Connection, id: i64) -> Result<Option<shopping::Ask>, ApiError> {
    let row = conn
        .query_row(
            "SELECT mode, distance, novelties,
                    (SELECT COUNT(*) FROM shopping_items WHERE list_id = l.id AND status != 'no')
             FROM shopping_lists l WHERE id = ?",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((mode, distance, novelties, kept)) = row else {
        return Ok(None);
    };
    let mode = shopping::Mode::parse(&mode).unwrap_or(shopping::Mode::Taste);
    let kept = usize::try_from(kept).unwrap_or(0);
    let ask = shopping::Ask {
        mode,
        distance: distance.unwrap_or(2),
        novelties: novelties != 0,
        count: shopping::ITEMS.saturating_sub(kept),
    };
    Ok(Some(ask))
}

/// Keys (`shopping::key`) of every proposal of a list, rejected ones included.
pub fn shopping_list_keys(conn: &Connection, list: i64) -> Result<Vec<String>, ApiError> {
    let mut stmt = conn.prepare("SELECT name, appellation FROM shopping_items WHERE list_id = ?")?;
    let keys = stmt
        .query_map([list], |r| {
            Ok(shopping::key(
                r.get::<_, Option<String>>(0)?.as_deref(),
                r.get::<_, Option<String>>(1)?.as_deref(),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(keys)
}

/// Adds proposals at the end of an existing list.
pub fn append_shopping_items(conn: &Connection, list: i64, items: &[shopping::Item]) -> Result<(), ApiError> {
    let next: i64 = conn.query_row(
        "SELECT COALESCE(MAX(sort) + 1, 0) FROM shopping_items WHERE list_id = ?",
        [list],
        |r| r.get(0),
    )?;
    for (i, it) in items.iter().enumerate() {
        insert_shopping_item(conn, list, next + i as i64, it)?;
    }
    Ok(())
}

pub fn insert_shopping_list(
    conn: &Connection,
    ask: &shopping::Ask,
    profile: &Value,
    model: &str,
    items: &[shopping::Item],
) -> Result<i64, ApiError> {
    conn.execute(
        "INSERT INTO shopping_lists(created_at, mode, distance, novelties, profile, model) VALUES (?, ?, ?, ?, ?, ?)",
        params![
            now(),
            ask.mode.as_str(),
            (ask.mode == shopping::Mode::Discovery).then_some(ask.distance),
            ask.novelties,
            profile.to_string(),
            (!model.is_empty()).then_some(model),
        ],
    )?;
    let list = conn.last_insert_rowid();
    for (i, it) in items.iter().enumerate() {
        insert_shopping_item(conn, list, i as i64, it)?;
    }
    Ok(list)
}

// ---------- Settings ----------

fn setting(conn: &Connection, key: &str) -> Result<Option<String>, ApiError> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0))
        .optional()?)
}

/// ISO code of the currency of every price typed in the app.
pub fn currency(conn: &Connection) -> Result<String, ApiError> {
    Ok(setting(conn, "currency")?.unwrap_or_else(|| "EUR".into()))
}

/// The currency that every conversion starts from, and how many of the current one it is worth.
/// Going through several currencies therefore loses nothing, and coming back gives the first amounts.
pub fn reference(conn: &Connection) -> Result<(String, f64), ApiError> {
    let rate = setting(conn, "rate")?.and_then(|r| r.parse().ok());
    Ok(match (setting(conn, "reference")?, rate) {
        (Some(code), Some(rate)) => (code, rate),
        _ => (currency(conn)?, 1.0),
    })
}

/// `PUT /api/settings`: `{"currency": "CHF", "rate": 0.92}`, the rate from the reference currency. The prices typed and
/// the budget are converted; without a rate they are kept as they are, and the new currency becomes the reference.
pub fn save_settings(conn: &Connection, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let code = get(body, "currency")
        .as_str()
        .filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))
        .ok_or_else(|| ApiError::bad("devise invalide"))?;
    let rate = match get(body, "rate") {
        Value::Null => None,
        v => Some(
            v.as_f64()
                .filter(|r| (1e-9..=1e9).contains(r))
                .ok_or_else(|| ApiError::bad("taux invalide"))?,
        ),
    };
    let (mut from, now) = reference(conn)?;
    let rate = if code == from { Some(1.0) } else { rate };
    if let Some(rate) = rate {
        // Not rounded to the cent: the next conversion starts from these amounts.
        for sql in [
            "UPDATE wines SET price = ROUND(price * ?, 6) WHERE price IS NOT NULL",
            "UPDATE taste_prefs SET budget = ROUND(budget * ?, 6) WHERE budget IS NOT NULL",
        ] {
            conn.execute(sql, [rate / now])?;
        }
    } else {
        code.clone_into(&mut from);
    }
    for (key, value) in [
        ("currency", code),
        ("reference", &from),
        ("rate", &rate.unwrap_or(1.0).to_string()),
    ] {
        conn.execute(
            "INSERT INTO settings(key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
    }
    Ok(ok())
}

// ---------- Shop prices ----------

pub fn prices_enabled(conn: &Connection) -> Result<bool, ApiError> {
    let on = conn.query_row("SELECT enabled FROM price_watch", [], |r| r.get(0));
    Ok(on.optional()?.unwrap_or(false))
}

/// `PUT /api/prices`: turns the price lookup on or off. The prices already found are kept.
pub fn save_prices_enabled(conn: &Connection, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let on = get(body, "enabled")
        .as_bool()
        .ok_or_else(|| ApiError::bad("« enabled » : booléen attendu"))?;
    conn.execute(
        "INSERT INTO price_watch(id, enabled) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled",
        [on],
    )?;
    Ok(ok())
}

fn wanted(conn: &Connection, id: i64) -> Result<Option<Wanted>, ApiError> {
    let row = conn.query_row(
        "SELECT producer, name, appellation, grapes, color, vintage, COALESCE(size_ml, 750) FROM wines WHERE id = ?",
        [id],
        |r| {
            let text = |i: usize| Ok::<_, rusqlite::Error>(sql_or(&r.get(i)?, ""));
            Ok(Wanted {
                producer: text(0)?,
                name: text(1)?,
                appellation: text(2)?,
                grapes: text(3)?,
                color: text(4)?,
                vintage: r.get(5)?,
                size_ml: r.get(6)?,
            })
        },
    );
    Ok(row.optional()?)
}

/// A wine to look up, and what the user already said about the shop's pages.
pub struct ToPrice {
    pub id: i64,
    pub wine: Wanted,
    pub confirmed: Option<String>,
    pub refused: Vec<String>,
}

/// Next wine to look up: in the cellar, never checked or not since `EVERY_DAYS`. `None` when all is up to date or off.
pub fn next_to_price(conn: &Connection) -> Result<Option<ToPrice>, ApiError> {
    if !prices_enabled(conn)? {
        return Ok(None);
    }
    let old = chrono::Local::now() - chrono::Duration::days(crate::prices::EVERY_DAYS);
    let id = conn
        .query_row(
            "SELECT id FROM wines w WHERE (price_checked_at IS NULL OR price_checked_at < ?)
             AND EXISTS (SELECT 1 FROM bottles b WHERE b.wine_id = w.id AND b.status = 'in')
             ORDER BY price_checked_at IS NOT NULL, price_checked_at, id DESC LIMIT 1",
            [old.format("%Y-%m-%dT%H:%M:%S").to_string()],
            |r| r.get(0),
        )
        .optional()?;
    let Some(id) = id else { return Ok(None) };
    let links = |status: &str| {
        conn.prepare("SELECT url FROM price_links WHERE wine_id = ? AND status = ? ORDER BY date DESC")?
            .query_map(params![id, status], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()
    };
    let (confirmed, refused) = (links("yes")?.into_iter().next(), links("no")?);
    Ok(wanted(conn, id)?.map(|wine| ToPrice {
        id,
        wine,
        confirmed,
        refused,
    }))
}

fn insert_price(conn: &Connection, id: i64, date: &str, url: &str, price: f64, in_stock: bool) -> Result<(), ApiError> {
    conn.execute(
        "INSERT INTO market_prices(wine_id, date, price, url, in_stock) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(wine_id, date) DO UPDATE SET price = excluded.price, url = excluded.url,
           in_stock = excluded.in_stock",
        params![id, date, price, url, in_stock],
    )?;
    Ok(())
}

/// `PUT /api/wines/:id/suggestion`: is the page suggested this wine? Yes: its price counts, and it is the page
/// followed from now on. No: the next closest page is looked for.
pub fn answer_suggestion(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Option<Value>, ApiError> {
    let url = get(body, "url")
        .as_str()
        .ok_or_else(|| ApiError::bad("« url » : texte attendu"))?;
    let yes = get(body, "ok")
        .as_bool()
        .ok_or_else(|| ApiError::bad("« ok » : booléen attendu"))?;
    let found = conn
        .query_row(
            "SELECT date, price, in_stock FROM price_links WHERE wine_id = ? AND url = ? AND status = 'maybe'",
            params![id, url],
            |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((date, price, in_stock)) = found else {
        return Ok(None);
    };
    conn.execute(
        "UPDATE price_links SET status = ? WHERE wine_id = ? AND url = ?",
        params![if yes { "yes" } else { "no" }, id, url],
    )?;
    if yes {
        insert_price(conn, id, &date, url, price, in_stock)?;
    } else {
        conn.execute("UPDATE wines SET price_checked_at = NULL WHERE id = ?", [id])?;
    }
    Ok(Some(ok()))
}

/// Records a lookup, with the page and its offer when there is one; `sure`: no need to ask the user. Nothing is written if the wine was edited or
/// deleted in the meantime: it will be looked up again.
pub fn save_price(
    conn: &Connection,
    id: i64,
    looked_up: &Wanted,
    found: Option<(&str, &Offer)>,
    sure: bool,
) -> Result<(), ApiError> {
    if wanted(conn, id)?.as_ref() != Some(looked_up) {
        return Ok(());
    }
    conn.execute("DELETE FROM price_links WHERE wine_id = ? AND status = 'maybe'", [id])?;
    match found {
        Some((url, o)) if sure => insert_price(conn, id, &today(), url, o.price, o.in_stock)?,
        Some((url, o)) => {
            // Answered while the page was loading: the answer stands.
            conn.execute(
                "INSERT INTO price_links(wine_id, url, status, name, date, price, in_stock)
                 VALUES (?, ?, 'maybe', ?, ?, ?, ?) ON CONFLICT DO NOTHING",
                params![id, url, o.name, today(), o.price, o.in_stock],
            )?;
        }
        None => {}
    }
    conn.execute("UPDATE wines SET price_checked_at = ? WHERE id = ?", params![now(), id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_database_migrates_to_latest() {
        let conn = Connection::open_in_memory().unwrap();
        // Database created by the Python version: schema v1, user_version 0, garde « claude ».
        conn.execute_batch(SCHEMA_V1).unwrap();
        conn.execute(
            "INSERT INTO wines (name, garde_source, created_at) VALUES ('A', 'claude', 'x'), ('B', 'manual', 'x')",
            [],
        )
        .unwrap();
        migrate(&conn).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, MIGRATIONS.len() as i64);
        let sources: Vec<String> = conn
            .prepare("SELECT garde_source FROM wines ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(sources, ["ai", "manual"]);
        let users: i64 = conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0)).unwrap();
        assert_eq!(users, 0);
    }
}
