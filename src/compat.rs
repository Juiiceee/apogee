//! Conversions that reproduce the old version's Python semantics
//! (truthiness, `int()`, `float()`, `str()`), to keep identical responses.

use rusqlite::types::Value as Sql;
use serde_json::{Map, Number, Value};

use crate::error::ApiError;

/// Python truthiness: `None`, `False`, `0`, `""`, `[]`, `{}` are false.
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

/// `body.get(key)`: `null` if the key is missing.
pub fn get<'a>(body: &'a Map<String, Value>, key: &str) -> &'a Value {
    body.get(key).unwrap_or(&Value::Null)
}

/// `body[key]`: 400 « 'key' » if the key is missing.
pub fn require<'a>(body: &'a Map<String, Value>, key: &str) -> Result<&'a Value, ApiError> {
    body.get(key).ok_or_else(|| ApiError::missing_key(key))
}

/// Python `float(v)`.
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

/// Python `int(v)` (truncates a float toward zero, integer strings only).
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

/// Python `int(float(v))`.
pub fn py_int_via_float(v: &Value) -> Result<i64, ApiError> {
    float_to_int(py_float(v)?)
}

fn float_to_int(f: f64) -> Result<i64, ApiError> {
    if f.is_finite() && f.abs() < 9.2e18 {
        // `as` truncates toward zero, like Python's `int()`.
        Ok(f.trunc() as i64)
    } else {
        Err(ApiError::bad("cannot convert float to integer"))
    }
}

/// JSON value → SQLite value, like Python's `sqlite3` module (bool → 0/1).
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

/// SQLite value → JSON, like `json.dumps(dict(row))`.
pub fn from_sql(v: Sql) -> Value {
    match v {
        Sql::Null | Sql::Blob(_) => Value::Null,
        Sql::Integer(i) => Value::from(i),
        Sql::Real(f) => Number::from_f64(f).map_or(Value::Null, Value::Number),
        Sql::Text(s) => Value::String(s),
    }
}

/// Python truthiness of a SQLite value.
pub fn sql_truthy(v: &Sql) -> bool {
    match v {
        Sql::Null => false,
        Sql::Integer(i) => *i != 0,
        Sql::Real(f) => *f != 0.0,
        Sql::Text(s) => !s.is_empty(),
        Sql::Blob(b) => !b.is_empty(),
    }
}

/// Python `str(v)` of a SQLite value (`None` for NULL, `2019.0` for an integral float).
pub fn sql_str(v: &Sql) -> String {
    match v {
        Sql::Null => "None".to_owned(),
        Sql::Integer(i) => i.to_string(),
        Sql::Real(f) => py_float_repr(*f),
        Sql::Text(s) => s.clone(),
        Sql::Blob(_) => "b''".to_owned(),
    }
}

/// Python `f"{v or default}"`.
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

/// Numeric SQLite value → f64 (other types count as missing).
pub fn sql_f64(v: &Sql) -> Option<f64> {
    match v {
        Sql::Integer(i) => Some(*i as f64),
        Sql::Real(f) => Some(*f),
        _ => None,
    }
}

/// Python `str.strip()`, then truncation to `max` characters.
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
