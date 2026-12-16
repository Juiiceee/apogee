//! SQLite : migrations versionnées et requêtes. Le SQL reprend celui du Python à l'identique.

use std::collections::HashSet;
use std::path::Path;

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::{Map, Value, json};

use crate::compat::{self, from_sql, get, py_float, py_int, require, sql_f64, sql_or, to_sql, truthy};
use crate::domain::{self, Slot, StockedWine, ZoneDims};
use crate::error::ApiError;

/// v1 = schéma de la version Python, à l'identique (pas d'index).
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

/// v2 = comptes locaux et sessions (empreinte SHA-256 du jeton).
const SCHEMA_V2: &str = "
CREATE TABLE users (
  id INTEGER PRIMARY KEY, username TEXT NOT NULL UNIQUE COLLATE NOCASE, password_hash TEXT NOT NULL,
  is_admin INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
CREATE TABLE sessions (
  token_hash TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL);
CREATE INDEX sessions_user ON sessions(user_id);
";

/// v3 = la garde estimée par l'IA s'appelle `ai` (plus `claude`, quel que soit le fournisseur).
const SCHEMA_V3: &str = "UPDATE wines SET garde_source = 'ai' WHERE garde_source = 'claude';";

/// Migrations dans l'ordre : la migration d'indice i fait passer de la version i à i + 1.
const MIGRATIONS: &[&str] = &[SCHEMA_V1, SCHEMA_V2, SCHEMA_V3];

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
    Ok(conn)
}

/// Applique les migrations manquantes, puis crée la zone par défaut si aucune n'existe (comme `init()`).
/// Une base Python existante (`user_version = 0`, tables présentes) passe en v1 sans autre changement :
/// le schéma est en `IF NOT EXISTS`.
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

// ---------- Utilitaires ----------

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

/// `datetime.now().isoformat(timespec="seconds")`, heure locale.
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

// ---------- Lecture ----------

pub fn state(conn: &Connection) -> Result<Value, ApiError> {
    let zones = query_json(conn, "SELECT * FROM zones ORDER BY sort, id", [])?;
    let wines = query_json(
        conn,
        "
            SELECT w.*, (SELECT COUNT(*) FROM bottles b WHERE b.wine_id = w.id AND b.status = 'in') AS in_cellar,
                   (SELECT COUNT(*) FROM bottles b WHERE b.wine_id = w.id AND b.status != 'in') AS drunk,
                   (SELECT ROUND(AVG(rating), 1) FROM tastings t WHERE t.wine_id = w.id) AS avg_rating
            FROM wines w ORDER BY w.created_at DESC",
        [],
    )?;
    let bottles = query_json(conn, "SELECT * FROM bottles WHERE status = 'in' ORDER BY id", [])?;
    let tastings = query_json(conn, "SELECT * FROM tastings ORDER BY date DESC, id DESC", [])?;
    Ok(json!({"zones": zones, "wines": wines, "bottles": bottles, "tastings": tastings, "year": current_year()}))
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

/// Vins avec au moins une bouteille en cave, pour l'accord « Ce soir ».
pub struct PairingWine {
    pub id: i64,
    /// Ligne envoyée à Claude.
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

// ---------- Vins ----------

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

/// `clean_wine` : ne garde que les champs connus présents dans le corps, normalisés, dans l'ordre de `WINE_FIELDS`.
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
            v = Value::from(compat::py_int_via_float(&v)?);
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
    let qty = quantity(body)?;
    add_bottles(conn, wid, qty, auto_place(body))?;
    Ok(json!({"id": wid}))
}

pub fn update_wine(conn: &Connection, id: i64, body: &Map<String, Value>) -> Result<Value, ApiError> {
    let w = clean_wine(body)?;
    if !w.is_empty() {
        let sets: Vec<String> = w.iter().map(|(k, _)| format!("{k} = ?")).collect();
        let mut values: Vec<Sql> = w.into_iter().map(|(_, v)| v).collect();
        values.push(Sql::Integer(id));
        conn.execute(
            &format!("UPDATE wines SET {} WHERE id = ?", sets.join(", ")),
            params_from_iter(values),
        )?;
    }
    Ok(ok())
}

pub fn delete_wine(conn: &Connection, id: i64) -> Result<Value, ApiError> {
    conn.execute("DELETE FROM wines WHERE id = ?", [id])?;
    Ok(ok())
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

pub fn add_bottles(conn: &Connection, wine_id: i64, qty: i64, auto_place: bool) -> Result<(), ApiError> {
    let slots = if auto_place {
        free_slots(conn, None)?
    } else {
        Vec::new()
    };
    let mut slots = slots.into_iter();
    let added = now();
    for _ in 0..domain::clamp_quantity(qty) {
        let [z, r, c] = place(slots.next());
        conn.execute(
            "INSERT INTO bottles(wine_id, zone_id, row, col, added_at) VALUES (?,?,?,?,?)",
            params![wine_id, z, r, c, added],
        )?;
    }
    Ok(())
}

/// Places libres, éventuellement limitées à une zone (filtre appliqué tel que reçu, comme en Python).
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

// ---------- Bouteilles ----------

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

/// Entier pour une coordonnée (accepte `3` et `3.0`, comme les comparaisons Python).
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
    let loose: Vec<i64> = conn
        .prepare("SELECT id FROM bottles WHERE status = 'in' AND zone_id IS NULL ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let zone = get(body, "zone_id");
    let filter = if truthy(zone) { Some(to_sql(zone)?) } else { None };
    for (bid, slot) in loose.into_iter().zip(free_slots(conn, filter.as_ref())?) {
        set_place(conn, bid, Some(slot))?;
    }
    Ok(ok())
}

// ---------- Dégustations ----------

/// ⚠ Remplace les 5 colonnes : une clé absente devient NULL (comme le Python).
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
    // ⚠ `int(b.get("sort") or 99)` : un sort à 0 devient 99.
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
    // Bouteilles hors de la nouvelle taille → « à ranger ».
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_database_migrates_to_latest() {
        let conn = Connection::open_in_memory().unwrap();
        // Base créée par la version Python : schéma v1, user_version 0, garde « claude ».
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
