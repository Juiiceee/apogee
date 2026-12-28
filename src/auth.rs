//! Local accounts: argon2 passwords, HttpOnly cookie sessions.
//!
//! The session token is only stored in the database as a SHA-256 hash:
//! a copy of the database does not let anyone sign in.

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
/// Session lifetime: one year (app installed on the phone, nobody wants to sign in again).
pub const SESSION_DAYS: i64 = 365;
const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);
/// Failures older than this are forgotten.
const FORGET_AFTER: Duration = Duration::from_secs(3600);
/// Tracked user names at most: past it, stale entries are dropped first, then unlocked ones.
const MAX_TRACKED: usize = 10_000;
/// Longest password accepted: Argon2 reads the whole input, a huge one would only cost CPU.
pub const MAX_PASSWORD: usize = 1024;
/// Longest user name (also checked at sign-in, before anything is stored).
pub const MAX_USERNAME: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthMode {
    /// Local accounts (default).
    Local,
    /// No authentication (trusted network: Tailscale, VPN…).
    None,
    /// User provided in this header by an authentication proxy (Authelia, Authentik…).
    Proxy { header: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// `None` outside local mode (no account in the database).
    pub id: Option<i64>,
    pub username: String,
    pub is_admin: bool,
    /// Account photo (file name in `photos/`), local mode only.
    pub avatar: Option<String>,
}

impl User {
    pub fn json(&self) -> Value {
        json!({"id": self.id, "username": self.username, "is_admin": self.is_admin, "avatar": self.avatar})
    }
}

// ---------- Passwords and tokens ----------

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

/// New session token (256 random bits, hex).
pub fn new_token() -> Result<String, ApiError> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|e| ApiError::Internal(format!("aléa indisponible : {e}")))?;
    Ok(hex(&buf))
}

pub fn token_hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

/// Value of the session cookie in the `Cookie` header.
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
    if name.is_empty() || name.chars().count() > MAX_USERNAME {
        return Err(ApiError::bad("nom d'utilisateur requis (40 caractères max)"));
    }
    Ok(name.to_owned())
}

pub fn clean_password(v: &Value) -> Result<String, ApiError> {
    let pw = v.as_str().unwrap_or_default();
    if pw.chars().count() < 8 {
        return Err(ApiError::bad("mot de passe trop court (8 caractères minimum)"));
    }
    if pw.len() > MAX_PASSWORD {
        return Err(ApiError::bad("mot de passe trop long (1024 caractères maximum)"));
    }
    Ok(pw.to_owned())
}

// ---------- Brute-force protection ----------

/// Locks a user name for one minute after 5 consecutive failures.
/// Bounded: at most `MAX_TRACKED` names, failures forgotten after an hour.
#[derive(Default)]
pub struct Throttle(Mutex<HashMap<String, Failures>>);

struct Failures {
    count: u32,
    last: Instant,
    until: Option<Instant>,
}

impl Throttle {
    /// Counts a failure before the password is checked, so that attempts sent together cannot all get through:
    /// the right password then calls `forget`. Refused while the name is locked.
    pub fn attempt(&self, username: &str) -> Result<(), ApiError> {
        let mut map = self
            .0
            .lock()
            .map_err(|_| ApiError::Internal("verrou empoisonné".into()))?;
        let key = username.to_lowercase();
        let now = Instant::now();
        if map.get(&key).and_then(|f| f.until).is_some_and(|until| now < until) {
            return Err(ApiError::TooManyRequests(
                "Trop de tentatives, réessaie dans une minute.".into(),
            ));
        }
        if map.len() >= MAX_TRACKED && !map.contains_key(&key) {
            let locked = |f: &Failures| f.until.is_some_and(|u| now < u);
            map.retain(|_, f| locked(f) || now.duration_since(f.last) < FORGET_AFTER);
            if map.len() >= MAX_TRACKED {
                map.retain(|_, f| locked(f));
            }
        }
        let entry = map.entry(key).or_insert(Failures {
            count: 0,
            last: now,
            until: None,
        });
        let lock_over = entry.until.is_some_and(|until| now >= until);
        if lock_over || now.duration_since(entry.last) >= FORGET_AFTER {
            *entry = Failures {
                count: 0,
                last: now,
                until: None,
            };
        }
        entry.count += 1;
        entry.last = now;
        if entry.count >= MAX_FAILURES {
            entry.until = Some(now + LOCKOUT);
        }
        Ok(())
    }

    /// Signed in: the failures before that no longer count.
    pub fn forget(&self, username: &str) {
        if let Ok(mut map) = self.0.lock() {
            map.remove(&username.to_lowercase());
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().map(|m| m.len()).unwrap_or(0)
    }
}

// ---------- Database ----------

fn user_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: Some(r.get(0)?),
        username: r.get(1)?,
        is_admin: r.get(2)?,
        avatar: r.get(3)?,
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
        avatar: None,
    })
}

/// User and their password hash.
pub fn find_for_login(c: &Connection, username: &str) -> Result<Option<(User, String)>, ApiError> {
    Ok(c.query_row(
        "SELECT id, username, is_admin, avatar, password_hash FROM users WHERE username = ?1 COLLATE NOCASE",
        [username],
        |r| Ok((user_row(r)?, r.get(4)?)),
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

/// Sets or clears (`None`) a user's account photo.
pub fn set_avatar(c: &Connection, id: i64, avatar: Option<&str>) -> Result<(), ApiError> {
    c.execute("UPDATE users SET avatar = ?1 WHERE id = ?2", params![avatar, id])?;
    Ok(())
}

pub fn list_users(c: &Connection) -> Result<Value, ApiError> {
    let mut stmt = c.prepare("SELECT id, username, is_admin, avatar FROM users ORDER BY id")?;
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

/// User of a valid session (expired sessions are purged on the way).
pub fn session_user(c: &Connection, token: &str) -> Result<Option<User>, ApiError> {
    c.execute("DELETE FROM sessions WHERE expires_at <= datetime('now')", [])?;
    Ok(c.query_row(
        "SELECT u.id, u.username, u.is_admin, u.avatar FROM sessions s JOIN users u ON u.id = s.user_id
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

/// Signs out every other session of a user (after a password change).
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
        for _ in 0..5 {
            assert!(t.attempt("Bob").is_ok());
        }
        assert!(matches!(t.attempt("BOB"), Err(ApiError::TooManyRequests(_))));
        assert!(t.attempt("alice").is_ok());
    }

    #[test]
    fn signing_in_clears_the_failures() {
        let t = Throttle::default();
        for _ in 0..20 {
            assert!(t.attempt("bob").is_ok());
            t.forget("Bob");
        }
    }

    #[test]
    fn throttle_stays_bounded() {
        let t = Throttle::default();
        for _ in 0..5 {
            assert!(t.attempt("victim").is_ok());
        }
        // A flood of made-up names: the map never grows past its cap, and the locked name stays locked.
        for i in 0..(MAX_TRACKED + 500) {
            assert!(t.attempt(&format!("u{i}")).is_ok());
        }
        assert!(t.len() <= MAX_TRACKED);
        assert!(matches!(t.attempt("victim"), Err(ApiError::TooManyRequests(_))));
    }

    #[test]
    fn validation() {
        assert_eq!(clean_username(&json!("  Lou  ")).unwrap(), "Lou");
        assert!(clean_username(&json!("")).is_err());
        assert!(clean_username(&json!(3)).is_err());
        assert!(clean_password(&json!("1234567")).is_err());
        assert!(clean_password(&json!("12345678")).is_ok());
        assert!(clean_password(&json!("x".repeat(MAX_PASSWORD))).is_ok());
        assert!(clean_password(&json!("x".repeat(MAX_PASSWORD + 1))).is_err());
    }
}
