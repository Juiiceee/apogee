//! Sauvegarde quotidienne : `backups/apogee-AAAA-MM-JJ.tar` (base + photos), 7 jours gardés.
//!
//! La base est copiée avec `VACUUM INTO` (instantané cohérent, même pendant l'utilisation).
//! Pour restaurer : arrêter Apogee, extraire l'archive dans le dossier de données, relancer.

use std::fs::File;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::photos;

/// Nombre de sauvegardes gardées.
pub const KEEP: usize = 7;
const PREFIX: &str = "apogee-";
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

/// Fait la sauvegarde du jour `date` (AAAA-MM-JJ) si elle n'existe pas encore, puis fait la rotation.
/// Renvoie le chemin de l'archive créée, `None` si elle existait déjà.
pub fn run(conn: &Connection, data_dir: &Path, date: &str) -> Result<Option<PathBuf>, BackupError> {
    let dir = backups_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(format!("{PREFIX}{date}{SUFFIX}"));
    if target.exists() {
        return Ok(None);
    }
    let snapshot = dir.join(".snapshot.db");
    let partial = dir.join(".partial.tar");
    let _ = std::fs::remove_file(&snapshot);
    conn.execute("VACUUM INTO ?1", [snapshot.to_string_lossy()])?;

    let result = write_archive(&snapshot, &data_dir.join("photos"), &partial);
    let _ = std::fs::remove_file(&snapshot);
    result?;
    std::fs::rename(&partial, &target)?;
    rotate(&dir)?;
    Ok(Some(target))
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

/// Garde les `KEEP` archives les plus récentes (le nom contient la date, l'ordre alphabétique suffit).
fn rotate(dir: &Path) -> Result<(), BackupError> {
    let mut archives: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(PREFIX) && n.ends_with(SUFFIX))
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

        let first = run(&conn, data, "2026-12-01").unwrap().unwrap();
        assert_eq!(entries(&first), vec!["cave.db".to_string(), format!("photos/{photo}")]);
        // Même jour : rien de plus.
        assert!(run(&conn, data, "2026-12-01").unwrap().is_none());

        // L'instantané est une vraie base, avec les données.
        let mut t = tar::Archive::new(File::open(&first).unwrap());
        let out = dir.path().join("restore");
        t.unpack(&out).unwrap();
        let restored = Connection::open(out.join("cave.db")).unwrap();
        let zones: i64 = restored
            .query_row("SELECT COUNT(*) FROM zones", [], |r| r.get(0))
            .unwrap();
        assert_eq!(zones, 2); // zone par défaut + Test

        for d in 2..=9 {
            run(&conn, data, &format!("2026-12-{d:02}")).unwrap();
        }
        let mut left: Vec<String> = std::fs::read_dir(backups_dir(data))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left.len(), KEEP);
        assert_eq!(left.first().map(String::as_str), Some("apogee-2026-12-03.tar"));
        assert_eq!(left.last().map(String::as_str), Some("apogee-2026-12-09.tar"));
    }
}
