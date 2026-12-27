//! Import: wines from a spreadsheet (CellarTracker, Vivino, generic CSV, already converted by the
//! front end) and Apogee's native JSON export (`/api/state`). Everything runs in one transaction:
//! an invalid row cancels the whole import, and the message gives its number.

use std::collections::{HashMap, HashSet};

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::{Map, Value, json};

use crate::compat::{get, py_int};
use crate::db::{self, add_bottles, clean_wine, now};
use crate::domain::Slot;
use crate::error::ApiError;
use crate::shopping;

fn at_line(i: usize, e: ApiError) -> ApiError {
    match e {
        ApiError::BadRequest(msg) => ApiError::BadRequest(format!("ligne {} : {msg}", i + 1)),
        other => other,
    }
}

fn insert_wine_row(conn: &Connection, obj: &Map<String, Value>, created_at: Sql) -> Result<i64, ApiError> {
    let mut w = clean_wine(obj)?;
    w.push(("created_at", created_at));
    let cols: Vec<&str> = w.iter().map(|(k, _)| *k).collect();
    let marks = vec!["?"; w.len()].join(",");
    conn.execute(
        &format!("INSERT INTO wines({}) VALUES ({marks})", cols.join(",")),
        params_from_iter(w.iter().map(|(_, v)| v)),
    )?;
    Ok(conn.last_insert_rowid())
}

/// Rows `{wine fields…, quantity}`. Missing `quantity` = 1, 0 = wine with no bottle in the cellar.
pub fn import_wines(conn: &Connection, rows: &[Value]) -> Result<Value, ApiError> {
    let mut bottles = 0;
    for (i, row) in rows.iter().enumerate() {
        let obj = row
            .as_object()
            .ok_or_else(|| ApiError::bad(format!("ligne {} : objet attendu", i + 1)))?;
        let qty = (|| {
            let q = get(obj, "quantity");
            let q = if q.is_null() { 1 } else { py_int(q)?.clamp(0, 120) };
            let wid = insert_wine_row(conn, obj, Sql::Text(now()))?;
            if q > 0 {
                add_bottles(conn, wid, q, &[], true)?;
            }
            Ok(q)
        })()
        .map_err(|e| at_line(i, e))?;
        bottles += qty;
    }
    Ok(json!({"wines": rows.len(), "bottles": bottles}))
}

fn int(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))
}

/// Native export (`/api/state`) added to the existing cellar: zones (reused if same name),
/// wines, bottles in the cellar (in their slot if it is free), tastings, taste preferences and shopping lists.
/// Photos missing from the folder are ignored (`photo_exists`).
pub fn import_native(
    conn: &Connection,
    data: &Map<String, Value>,
    photo_exists: impl Fn(&str) -> bool,
) -> Result<Value, ApiError> {
    let list = |k: &str| get(data, k).as_array().cloned().unwrap_or_default();
    let (zones, wines, bottles, tastings) = (list("zones"), list("wines"), list("bottles"), list("tastings"));
    if wines.is_empty() && zones.is_empty() {
        return Err(ApiError::bad("fichier vide ou qui n'est pas un export Apogee"));
    }

    // Zones: same name → same zone.
    let mut zone_map: HashMap<i64, (i64, i64, i64)> = HashMap::new();
    for (i, z) in zones.iter().enumerate() {
        let z = z
            .as_object()
            .ok_or_else(|| ApiError::bad(format!("zone {} invalide", i + 1)))?;
        let name = get(z, "name").as_str().unwrap_or_default().trim().to_owned();
        let existing: Option<(i64, i64, i64)> = conn
            .query_row("SELECT id, rows, cols FROM zones WHERE name = ?", [&name], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let target = match existing {
            Some(t) => t,
            None => {
                db::insert_zone(conn, z).map_err(|e| at_line(i, e))?;
                let id = conn.last_insert_rowid();
                conn.query_row("SELECT id, rows, cols FROM zones WHERE id = ?", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
            }
        };
        if let Some(old) = int(get(z, "id")) {
            zone_map.insert(old, target);
        }
    }

    let mut wine_map: HashMap<i64, i64> = HashMap::new();
    for (i, w) in wines.iter().enumerate() {
        let mut w = w
            .as_object()
            .cloned()
            .ok_or_else(|| ApiError::bad(format!("vin {} invalide", i + 1)))?;
        if !w.get("photo").and_then(Value::as_str).is_some_and(&photo_exists) {
            w.remove("photo");
        }
        let created = match get(&w, "created_at") {
            Value::String(s) if !s.is_empty() => Sql::Text(s.clone()),
            _ => Sql::Text(now()),
        };
        let new_id = insert_wine_row(conn, &w, created).map_err(|e| at_line(i, e))?;
        if let Some(old) = int(get(&w, "id")) {
            wine_map.insert(old, new_id);
        }
    }

    let mut used: HashSet<Slot> = conn
        .prepare("SELECT zone_id, row, col FROM bottles WHERE status = 'in' AND zone_id IS NOT NULL")?
        .query_map([], |r| {
            Ok(Slot {
                zone_id: r.get(0)?,
                row: r.get(1)?,
                col: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut placed_bottles = 0;
    for b in bottles.iter().filter_map(Value::as_object) {
        let Some(&wine_id) = int(get(b, "wine_id")).and_then(|w| wine_map.get(&w)) else {
            continue;
        };
        let slot = int(get(b, "zone_id"))
            .and_then(|z| zone_map.get(&z))
            .zip(int(get(b, "row")).zip(int(get(b, "col"))))
            .map(|(&(zone_id, rows, cols), (row, col))| (Slot { zone_id, row, col }, rows, cols))
            .filter(|(s, rows, cols)| s.row >= 0 && s.col >= 0 && s.row < *rows && s.col < *cols && !used.contains(s))
            .map(|(s, _, _)| s);
        if let Some(s) = slot {
            used.insert(s);
        }
        let added = get(b, "added_at").as_str().map_or_else(now, str::to_owned);
        conn.execute(
            "INSERT INTO bottles(wine_id, zone_id, row, col, added_at) VALUES (?,?,?,?,?)",
            params![
                wine_id,
                slot.map(|s| s.zone_id),
                slot.map(|s| s.row),
                slot.map(|s| s.col),
                added
            ],
        )?;
        placed_bottles += 1;
    }

    let mut tasting_count = 0;
    for t in tastings.iter().filter_map(Value::as_object) {
        let Some(&wine_id) = int(get(t, "wine_id")).and_then(|w| wine_map.get(&w)) else {
            continue;
        };
        let Some(date) = get(t, "date").as_str().filter(|d| !d.is_empty()) else {
            continue;
        };
        let text = |k: &str| get(t, k).as_str().map(str::to_owned);
        conn.execute(
            "INSERT INTO tastings(wine_id, date, rating, notes, occasion, food) VALUES (?,?,?,?,?,?)",
            params![
                wine_id,
                date,
                get(t, "rating").as_f64(),
                text("notes"),
                text("occasion"),
                text("food")
            ],
        )?;
        tasting_count += 1;
    }
    // Taste preferences: taken from the export only if none are set here (never overwritten).
    if let Some(prefs) = data
        .get("taste")
        .and_then(|t| t.get("prefs"))
        .and_then(Value::as_object)
    {
        let empty: bool = conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM taste_prefs)", [], |r| r.get(0))?;
        if empty {
            // A malformed block in the file is not worth failing the whole import: it is skipped.
            let _skipped = crate::db::save_taste_prefs(conn, prefs);
        }
    }
    // Shopping lists, oldest first so they keep their order; bought items stay linked to their wine.
    let mut lists = list("shopping");
    lists.reverse();
    for l in lists.iter().filter_map(Value::as_object) {
        let Some(mode) = get(l, "mode").as_str().and_then(shopping::Mode::parse) else {
            continue;
        };
        let items: Vec<(shopping::Item, String, Option<i64>)> = get(l, "items")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_object)
            .filter_map(|o| {
                let item = shopping::clean_item(o, mode)?;
                let status = match get(o, "status").as_str() {
                    Some(s @ ("todo" | "bought" | "no")) => s.to_owned(),
                    _ => "todo".to_owned(),
                };
                let wine = int(get(o, "wine_id")).and_then(|w| wine_map.get(&w).copied());
                Some((item, status, wine))
            })
            .collect();
        if items.is_empty() {
            continue;
        }
        let created = get(l, "created_at").as_str().map_or_else(now, str::to_owned);
        conn.execute(
            "INSERT INTO shopping_lists(created_at, mode, distance, novelties, model) VALUES (?, ?, ?, ?, ?)",
            params![
                created,
                mode.as_str(),
                int(get(l, "distance")).map(|d| d.clamp(1, 3)),
                crate::compat::truthy(get(l, "novelties")),
                get(l, "model").as_str()
            ],
        )?;
        let list_id = conn.last_insert_rowid();
        for (i, (it, status, wine)) in items.iter().enumerate() {
            crate::db::insert_shopping_item(conn, list_id, i as i64, it)?;
            let item_id = conn.last_insert_rowid();
            let wine = wine.filter(|_| status == "bought");
            conn.execute(
                "UPDATE shopping_items SET status = ?, wine_id = ? WHERE id = ?",
                params![status, wine, item_id],
            )?;
        }
    }
    Ok(json!({"wines": wines.len(), "bottles": placed_bottles, "tastings": tasting_count}))
}
