//! Conversions qui reproduisent la sémantique Python de l'ancienne version
//! (vérité des valeurs, `int()`, `float()`, `str()`), pour garder des réponses identiques.

use rusqlite::types::Value as Sql;
use serde_json::{Map, Number, Value};

use crate::error::ApiError;

/// Vérité Python : `None`, `False`, `0`, `""`, `[]`, `{}` sont faux.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `body.get(key)` : `null` si la clé est absente.
pub fn get<'a>(body: &'a Map<String, Value>, key: &str) -> &'a Value {
    body.get(key).unwrap_or(&Value::Null)
}

/// `body[key]` : 400 « 'key' » si la clé est absente.
pub fn require<'a>(body: &'a Map<String, Value>, key: &str) -> Result<&'a Value, ApiError> {
    body.get(key).ok_or_else(|| ApiError::missing_key(key))
}

/// `float(v)` Python.
pub fn py_float(v: &Value) -> Result<f64, ApiError> {
    match v {
        Value::Bool(b) => Ok(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64().ok_or_else(|| ApiError::bad("nombre invalide")),
        Value::String(s) => s
            .trim()
            .replace('_', "")
            .parse::<f64>()
            .map_err(|_| ApiError::bad(format!("could not convert string to float: '{s}'"))),
        _ => Err(ApiError::bad("float() argument must be a string or a real number")),
    }
}

/// `int(v)` Python (troncature vers zéro pour un flottant, chaîne entière uniquement).
pub fn py_int(v: &Value) -> Result<i64, ApiError> {
    match v {
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Ok(i),
            None => float_to_int(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => s
            .trim()
            .replace('_', "")
            .parse::<i64>()
            .map_err(|_| ApiError::bad(format!("invalid literal for int() with base 10: '{s}'"))),
        _ => Err(ApiError::bad("int() argument must be a string or a real number")),
    }
}

/// `int(float(v))` Python.
pub fn py_int_via_float(v: &Value) -> Result<i64, ApiError> {
    float_to_int(py_float(v)?)
}

fn float_to_int(f: f64) -> Result<i64, ApiError> {
    if f.is_finite() && f.abs() < 9.2e18 {
        // `as` tronque vers zéro, comme `int()` en Python.
        Ok(f.trunc() as i64)
    } else {
        Err(ApiError::bad("cannot convert float to integer"))
    }
}

/// Valeur JSON → valeur SQLite, comme le module `sqlite3` de Python (bool → 0/1).
pub fn to_sql(v: &Value) -> Result<Sql, ApiError> {
    Ok(match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Sql::Integer(i),
            None => Sql::Real(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => Sql::Text(s.clone()),
        Value::Array(_) | Value::Object(_) => return Err(ApiError::bad("type de valeur non supporté")),
    })
}

/// Valeur SQLite → JSON, comme `json.dumps(dict(row))`.
pub fn from_sql(v: Sql) -> Value {
    match v {
        Sql::Null | Sql::Blob(_) => Value::Null,
        Sql::Integer(i) => Value::from(i),
        Sql::Real(f) => Number::from_f64(f).map_or(Value::Null, Value::Number),
        Sql::Text(s) => Value::String(s),
    }
}

/// Vérité Python d'une valeur SQLite.
pub fn sql_truthy(v: &Sql) -> bool {
    match v {
        Sql::Null => false,
        Sql::Integer(i) => *i != 0,
        Sql::Real(f) => *f != 0.0,
        Sql::Text(s) => !s.is_empty(),
        Sql::Blob(b) => !b.is_empty(),
    }
}

/// `str(v)` Python d'une valeur SQLite (`None` pour NULL, `2019.0` pour un flottant entier).
pub fn sql_str(v: &Sql) -> String {
    match v {
        Sql::Null => "None".to_owned(),
        Sql::Integer(i) => i.to_string(),
        Sql::Real(f) => py_float_repr(*f),
        Sql::Text(s) => s.clone(),
        Sql::Blob(_) => "b''".to_owned(),
    }
}

/// `f"{v or default}"` Python.
pub fn sql_or(v: &Sql, default: &str) -> String {
    if sql_truthy(v) { sql_str(v) } else { default.to_owned() }
}

fn py_float_repr(f: f64) -> String {
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e16 {
        format!("{f:.1}")
    } else {
        format!("{f}")
    }
}

/// Valeur SQLite numérique → f64 (les autres types comptent comme absents).
pub fn sql_f64(v: &Sql) -> Option<f64> {
    match v {
        Sql::Integer(i) => Some(*i as f64),
        Sql::Real(f) => Some(*f),
        _ => None,
    }
}

/// `str.strip()` Python, puis troncature à `max` caractères.
pub fn strip_truncate(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truthiness_matches_python() {
        for v in [
            json!(null),
            json!(false),
            json!(0),
            json!(0.0),
            json!(""),
            json!([]),
            json!({}),
        ] {
            assert!(!truthy(&v), "{v}");
        }
        for v in [
            json!(true),
            json!(1),
            json!(-0.5),
            json!("0"),
            json!([0]),
            json!({"a": 1}),
        ] {
            assert!(truthy(&v), "{v}");
        }
    }

    #[test]
    fn int_and_float_conversions() {
        assert_eq!(py_int(&json!(" 8 ")).ok(), Some(8));
        assert_eq!(py_int(&json!(8.9)).ok(), Some(8));
        assert_eq!(py_int(&json!(-8.9)).ok(), Some(-8));
        assert!(py_int(&json!("8.5")).is_err());
        assert!(py_int(&json!(null)).is_err());
        assert_eq!(py_int_via_float(&json!("2019.7")).ok(), Some(2019));
        assert_eq!(py_int_via_float(&json!("1e3")).ok(), Some(1000));
        assert!(py_int_via_float(&json!("abc")).is_err());
        assert!(py_int_via_float(&json!("inf")).is_err());
        assert_eq!(py_float(&json!("12.5")).ok(), Some(12.5));
    }

    #[test]
    fn python_str_of_sql_values() {
        assert_eq!(sql_str(&Sql::Null), "None");
        assert_eq!(sql_str(&Sql::Real(2019.0)), "2019.0");
        assert_eq!(sql_str(&Sql::Real(12.5)), "12.5");
        assert_eq!(sql_or(&Sql::Integer(0), "NM"), "NM");
        assert_eq!(sql_or(&Sql::Text(String::new()), ""), "");
    }
}
