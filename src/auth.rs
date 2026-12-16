//! Comptes locaux : mots de passe argon2, sessions par cookie HttpOnly.
//!
//! Le jeton de session n'est stocké en base que sous forme d'empreinte SHA-256 :
//! une copie de la base ne permet pas de se connecter.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::error::ApiError;

pub const COOKIE: &str = "apogee_session";
/// Durée d'une session : un an (appli installée sur le téléphone, on ne veut pas se reconnecter).
pub const SESSION_DAYS: i64 = 365;
const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthMode {
    /// Comptes locaux (par défaut).
    Local,
    /// Pas d'authentification (réseau de confiance : Tailscale, VPN…).
    None,
    /// Utilisateur fourni par un proxy d'authentification (Authelia, Authentik…) dans cet en-tête.
    Proxy { header: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// `None` hors mode local (pas de compte en base).
    pub id: Option<i64>,
    pub username: String,
    pub is_admin: bool,
}

impl User {
    pub fn json(&self) -> Value {
        json!({"id": self.id, "username": self.username, "is_admin": self.is_admin})
    }
}

// ---------- Mots de passe et jetons ----------

pub fn hash_password(password: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| ApiError::Internal(format!("hachage du mot de passe : {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Nouveau jeton de session (256 bits aléatoires, en hexadécimal).
pub fn new_token() -> Result<String, ApiError> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|e| ApiError::Internal(format!("aléa indisponible : {e}")))?;
    Ok(hex(&buf))
}

pub fn token_hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

/// Valeur du cookie de session dans l'en-tête `Cookie`.
pub fn token_from_cookie(header: &str) -> Option<&str> {
    header
        .split(';')
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
}

pub fn set_cookie(token: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        SESSION_DAYS * 86_400
    )
}

pub fn clear_cookie(secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}")
}

// ---------- Validation ----------

pub fn clean_username(v: &Value) -> Result<String, ApiError> {
    let name = v.as_str().map(str::trim).unwrap_or_default();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(ApiError::bad("nom d'utilisateur requis (40 caractères max)"));
    }
    Ok(name.to_owned())
}

pub fn clean_password(v: &Value) -> Result<String, ApiError> {
    let pw = v.as_str().unwrap_or_default();
    if pw.chars().count() < 8 {
        return Err(ApiError::bad("mot de passe trop court (8 caractères minimum)"));
    }
    Ok(pw.to_owned())
}

// ---------- Anti force brute ----------

/// Bloque un nom d'utilisateur une minute après 5 échecs consécutifs.
#[derive(Default)]
pub struct Throttle(Mutex<HashMap<String, (u32, Option<Instant>)>>);

impl Throttle {
    pub fn check(&self, username: &str) -> Result<(), ApiError> {
        let map = self
            .0
            .lock()
            .map_err(|_| ApiError::Internal("verrou empoisonné".into()))?;
        match map.get(&username.to_lowercase()) {
            Some((_, Some(until))) if Instant::now() < *until => Err(ApiError::TooManyRequests(
                "Trop de tentatives, réessaie dans une minute.".into(),
            )),
            _ => Ok(()),
        }
    }

    pub fn record(&self, username: &str, success: bool) {
        let Ok(mut map) = self.0.lock() else { return };
        let key = username.to_lowercase();
        if success {
            map.remove(&key);
            return;
        }
        let entry = map.entry(key).or_insert((0, None));
        if entry.1.is_some_and(|until| Instant::now() >= until) {
            *entry = (0, None);
        }
        entry.0 += 1;
        if entry.0 >= MAX_FAILURES {
            entry.1 = Some(Instant::now() + LOCKOUT);
        }
    }
}

// ---------- Base ----------

fn user_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: Some(r.get(0)?),
        username: r.get(1)?,
        is_admin: r.get(2)?,
    })
}

pub fn user_count(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?)
}

pub fn create_user(c: &Connection, username: &str, password_hash: &str, is_admin: bool) -> Result<User, ApiError> {
    let taken: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE username = ?1 COLLATE NOCASE)",
        [username],
        |r| r.get(0),
    )?;
    if taken {
        return Err(ApiError::bad("ce nom d'utilisateur existe déjà"));
    }
    c.execute(
        "INSERT INTO users (username, password_hash, is_admin, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![username, password_hash, is_admin, crate::db::now()],
    )?;
    Ok(User {
        id: Some(c.last_insert_rowid()),
        username: username.to_owned(),
        is_admin,
    })
}

/// Utilisateur et empreinte de son mot de passe.
pub fn find_for_login(c: &Connection, username: &str) -> Result<Option<(User, String)>, ApiError> {
    Ok(c.query_row(
        "SELECT id, username, is_admin, password_hash FROM users WHERE username = ?1 COLLATE NOCASE",
        [username],
        |r| Ok((user_row(r)?, r.get(3)?)),
    )
    .optional()?)
}

pub fn password_hash_of(c: &Connection, id: i64) -> Result<Option<String>, ApiError> {
    Ok(
        c.query_row("SELECT password_hash FROM users WHERE id = ?1", [id], |r| r.get(0))
            .optional()?,
    )
}

pub fn set_password(c: &Connection, id: i64, password_hash: &str) -> Result<(), ApiError> {
    c.execute(
        "UPDATE users SET password_hash = ?1 WHERE id = ?2",
        params![password_hash, id],
    )?;
    Ok(())
}

pub fn list_users(c: &Connection) -> Result<Value, ApiError> {
    let mut stmt = c.prepare("SELECT id, username, is_admin FROM users ORDER BY id")?;
    let users = stmt
        .query_map([], user_row)?
        .map(|u| u.map(|u| u.json()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Value::Array(users))
}

pub fn delete_user(c: &Connection, id: i64) -> Result<bool, ApiError> {
    Ok(c.execute("DELETE FROM users WHERE id = ?1", [id])? > 0)
}

pub fn create_session(c: &Connection, user_id: i64, token: &str) -> Result<(), ApiError> {
    c.execute(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at)
         VALUES (?1, ?2, datetime('now'), datetime('now', ?3))",
        params![token_hash(token), user_id, format!("+{SESSION_DAYS} days")],
    )?;
    Ok(())
}

/// Utilisateur d'une session valide (les sessions expirées sont purgées au passage).
pub fn session_user(c: &Connection, token: &str) -> Result<Option<User>, ApiError> {
    c.execute("DELETE FROM sessions WHERE expires_at <= datetime('now')", [])?;
    Ok(c.query_row(
        "SELECT u.id, u.username, u.is_admin FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ?1",
        [token_hash(token)],
        user_row,
    )
    .optional()?)
}

pub fn delete_session(c: &Connection, token: &str) -> Result<(), ApiError> {
    c.execute("DELETE FROM sessions WHERE token_hash = ?1", [token_hash(token)])?;
    Ok(())
}

/// Déconnecte toutes les autres sessions d'un utilisateur (après un changement de mot de passe).
pub fn delete_other_sessions(c: &Connection, user_id: i64, keep_token: &str) -> Result<(), ApiError> {
    c.execute(
        "DELETE FROM sessions WHERE user_id = ?1 AND token_hash != ?2",
        params![user_id, token_hash(keep_token)],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_roundtrip() {
        let h = hash_password("correct horse").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password("correct horse", &h));
        assert!(!verify_password("wrong horse", &h));
        assert!(!verify_password("x", "pas un hash"));
    }

    #[test]
    fn tokens_and_cookies() {
        let t = new_token().unwrap();
        assert_eq!(t.len(), 64);
        assert_ne!(t, new_token().unwrap());
        assert_eq!(token_hash("abc").len(), 64);
        assert_eq!(token_from_cookie("a=1; apogee_session=xyz; b=2"), Some("xyz"));
        assert_eq!(token_from_cookie("apogee_session="), None);
        assert_eq!(token_from_cookie("other=1"), None);
        assert!(set_cookie("t", true).ends_with("; Secure"));
        assert!(set_cookie("t", false).contains("HttpOnly; SameSite=Lax"));
    }

    #[test]
    fn throttle_locks_after_five_failures() {
        let t = Throttle::default();
        for _ in 0..4 {
            t.record("Bob", false);
        }
        assert!(t.check("bob").is_ok());
        t.record("bob", false);
        assert!(matches!(t.check("BOB"), Err(ApiError::TooManyRequests(_))));
        assert!(t.check("alice").is_ok());
    }

    #[test]
    fn validation() {
        assert_eq!(clean_username(&json!("  Lou  ")).unwrap(), "Lou");
        assert!(clean_username(&json!("")).is_err());
        assert!(clean_username(&json!(3)).is_err());
        assert!(clean_password(&json!("1234567")).is_err());
        assert!(clean_password(&json!("12345678")).is_ok());
    }
}
