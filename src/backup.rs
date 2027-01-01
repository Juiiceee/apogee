//! Daily backup: `backups/kve-YYYY-MM-DD.tar` (database + photos), 7 days kept.
//!
//! The database is copied with `VACUUM INTO` (consistent snapshot, even while in use).
//! To restore: stop Kve, extract the archive into the data folder, start again.
//!
//! The same daily pass deletes photos that no wine and no account refers to any more (wine
//! deleted, photo replaced, form abandoned after a scan) once they are older than `KEEP` days: by then every
//! kept archive still holds them, so a mistake can be undone from a backup.

use std::fs::File;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::photos;

/// Number of backups kept.
pub const KEEP: usize = 7;
const PREFIX: &str = "kve-";
/// Archives made before the change of name: still counted, and deleted in their turn.
const OLD_PREFIX: &str = "apogee-";
const SUFFIX: &str = ".tar";

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("sauvegarde : {0}")]
    Io(#[from] std::io::Error),
    #[error("sauvegarde de la base : {0}")]
    Sqlite(#[from] rusqlite::Error),
}

pub fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

/// Makes the backup for `date` (YYYY-MM-DD) if it does not exist yet, then rotates.
/// Returns the path of the new archive, `None` if it already existed.
pub fn run(conn: &Connection, data_dir: &Path, date: &str) -> Result<Option<PathBuf>, BackupError> {
    let dir = backups_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    crate::db::keep_private(&dir, 0o700);
    let target = dir.join(format!("{PREFIX}{date}{SUFFIX}"));
    if target.exists() {
        return Ok(None);
    }
    let snapshot = dir.join(".snapshot.db");
    let partial = dir.join(".partial.tar");
    let _ = std::fs::remove_file(&snapshot);
    conn.execute("VACUUM INTO ?1", [snapshot.to_string_lossy()])?;
    // No sessions in the archive: restoring it must not sign anyone back in.
    Connection::open(&snapshot)?.execute("DELETE FROM sessions", [])?;

    let result = write_archive(&snapshot, &data_dir.join("photos"), &partial);
    let _ = std::fs::remove_file(&snapshot);
    result?;
    std::fs::rename(&partial, &target)?;
    rotate(&dir)?;
    let removed = prune_orphan_photos(conn, &data_dir.join("photos"), std::time::SystemTime::now())?;
    if removed > 0 {
        tracing::info!("{removed} photo(s) sans vin supprimée(s)");
    }
    Ok(Some(target))
}

/// Deletes the photos that no wine and no account photo refers to and that were last written more than `KEEP` days
/// before `now`. Returns how many were deleted.
fn prune_orphan_photos(conn: &Connection, photos_dir: &Path, now: std::time::SystemTime) -> Result<usize, BackupError> {
    let mut stmt = conn.prepare(
        "SELECT photo FROM wines WHERE photo IS NOT NULL UNION SELECT avatar FROM users WHERE avatar IS NOT NULL",
    )?;
    let used: std::collections::HashSet<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    let age = std::time::Duration::from_secs(KEEP as u64 * 86_400);
    let Ok(entries) = std::fs::read_dir(photos_dir) else {
        return Ok(0);
    };
    let mut removed = 0;
    for entry in entries.filter_map(Result::ok) {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !photos::is_photo_name(&name) || used.contains(&name) {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| now.duration_since(t).is_ok_and(|d| d > age));
        if old && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

fn write_archive(db: &Path, photos_dir: &Path, out: &Path) -> Result<(), BackupError> {
    let mut tar = tar::Builder::new(File::create(out)?);
    tar.append_path_with_name(db, "cave.db")?;
    if let Ok(entries) = std::fs::read_dir(photos_dir) {
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| photos::is_photo_name(n))
            .collect();
        names.sort();
        for name in names {
            tar.append_path_with_name(photos_dir.join(&name), format!("photos/{name}"))?;
        }
    }
    tar.into_inner()?.sync_all()?;
    Ok(())
}

/// Keeps the `KEEP` most recent archives (the name holds the date, and the old prefix comes first, so alphabetical order works).
fn rotate(dir: &Path) -> Result<(), BackupError> {
    let mut archives: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| (n.starts_with(PREFIX) || n.starts_with(OLD_PREFIX)) && n.ends_with(SUFFIX))
        })
        .collect();
    archives.sort();
    let excess = archives.len().saturating_sub(KEEP);
    for old in &archives[..excess] {
        std::fs::remove_file(old)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(archive: &Path) -> Vec<String> {
        let mut t = tar::Archive::new(File::open(archive).unwrap());
        t.entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().display().to_string())
            .collect()
    }

    #[test]
    fn daily_archive_and_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        std::fs::create_dir(data.join("photos")).unwrap();
        let photo = "0123456789abcdef0123456789abcdef.jpg";
        std::fs::write(data.join("photos").join(photo), [0xFF, 0xD8]).unwrap();
        std::fs::write(data.join("photos").join("autre.txt"), "x").unwrap();
        let conn = crate::db::open(&data.join("cave.db")).unwrap();
        conn.execute("INSERT INTO zones (name, rows, cols) VALUES ('Test', 1, 1)", [])
            .unwrap();
        conn.execute_batch(
            "INSERT INTO users(id, username, password_hash, created_at) VALUES (1, 'lou', 'x', '2026');
             INSERT INTO sessions(token_hash, user_id, created_at, expires_at) VALUES ('h', 1, '2026', '2099');",
        )
        .unwrap();

        let first = run(&conn, data, "2026-12-01").unwrap().unwrap();
        assert_eq!(entries(&first), vec!["cave.db".to_string(), format!("photos/{photo}")]);
        // Same day: nothing more.
        assert!(run(&conn, data, "2026-12-01").unwrap().is_none());

        // The snapshot is a real database, with the data.
        let mut t = tar::Archive::new(File::open(&first).unwrap());
        let out = dir.path().join("restore");
        t.unpack(&out).unwrap();
        let restored = Connection::open(out.join("cave.db")).unwrap();
        let zones: i64 = restored
            .query_row("SELECT COUNT(*) FROM zones", [], |r| r.get(0))
            .unwrap();
        assert_eq!(zones, 2); // default zone + Test
        // The accounts are kept, not the open sessions; the live database is not touched.
        let count = |c: &Connection, t: &str| -> i64 {
            c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!((count(&restored, "users"), count(&restored, "sessions")), (1, 0));
        assert_eq!(count(&conn, "sessions"), 1);

        std::fs::write(backups_dir(data).join("apogee-2026-11-30.tar"), "").unwrap();
        for d in 2..=9 {
            run(&conn, data, &format!("2026-12-{d:02}")).unwrap();
        }
        let mut left: Vec<String> = std::fs::read_dir(backups_dir(data))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left.len(), KEEP);
        assert_eq!(left.first().map(String::as_str), Some("kve-2026-12-03.tar"));
        assert_eq!(left.last().map(String::as_str), Some("kve-2026-12-09.tar"));
    }

    #[test]
    fn orphan_photos_go_after_a_week() {
        let dir = tempfile::tempdir().unwrap();
        let photos = dir.path().join("photos");
        std::fs::create_dir(&photos).unwrap();
        let conn = crate::db::open(&dir.path().join("cave.db")).unwrap();
        let name = |c: char| format!("{}.jpg", c.to_string().repeat(32));
        let (kept, orphan, fresh, avatar) = (name('a'), name('b'), name('c'), name('d'));
        for n in [&kept, &orphan, &fresh, &avatar] {
            std::fs::write(photos.join(n), [0xFF, 0xD8]).unwrap();
        }
        std::fs::write(photos.join("notes.txt"), "x").unwrap();
        conn.execute(
            "INSERT INTO wines (producer, photo, created_at) VALUES ('X', ?1, '2026-01-01')",
            [&kept],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO users (username, password_hash, created_at, avatar) VALUES ('lou', 'x', '2026-01-01', ?1)",
            [&avatar],
        )
        .unwrap();
        let now = std::time::SystemTime::now();
        let old = now - std::time::Duration::from_secs(8 * 86_400);
        for n in [&kept, &orphan, &avatar, "notes.txt"] {
            File::options()
                .write(true)
                .open(photos.join(n))
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        assert_eq!(prune_orphan_photos(&conn, &photos, now).unwrap(), 1);
        let mut left: Vec<String> = std::fs::read_dir(&photos)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        // Used by a wine or an account, too recent, or not a photo name: all stay.
        assert_eq!(left, vec![kept, fresh, avatar, "notes.txt".to_string()]);
    }
}
