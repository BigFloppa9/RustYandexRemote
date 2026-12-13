//! Consistent SQLite snapshots for a future, explicitly controlled migration.
//! This does not stop or change the running bot.
use rusqlite::{
    backup::{Backup, StepResult},
    Connection, OpenFlags,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BackupError {
    #[error("snapshot filesystem operation failed")]
    Io(#[from] std::io::Error),
    #[error("snapshot database operation failed")]
    Database(#[from] rusqlite::Error),
    #[error("snapshot integrity check failed")]
    Integrity,
    #[error("snapshot timed out")]
    Timeout,
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Snapshot a database including committed WAL pages. Refuses to replace a destination.
/// The caller controls access to the containing directory and verifies restoration.
pub fn snapshot(source: &Path, destination: &Path) -> Result<(), BackupError> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let path = parent.join(format!(".stationbot-snapshot-{}", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&path)?;
    let temporary = Temporary(path);
    drop(file);
    let src = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    src.busy_timeout(Duration::from_secs(5))?;
    let mut dst = Connection::open(&temporary.0)?;
    {
        let backup = Backup::new(&src, &mut dst)?;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if Instant::now() >= deadline {
                return Err(BackupError::Timeout);
            }
            match backup.step(128)? {
                StepResult::Done => break,
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
    let integrity: String = dst.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(BackupError::Integrity);
    }
    dst.close().map_err(|(_, e)| e)?;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&temporary.0)?
        .sync_all()?;
    // hard_link fails if destination exists; unlike rename it cannot overwrite it.
    fs::hard_link(&temporary.0, destination)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_includes_live_wal_and_never_replaces_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.db");
        let dest = dir.path().join("snapshot.db");
        let db = Connection::open(&source).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.execute_batch("CREATE TABLE t(value TEXT); INSERT INTO t VALUES ('committed');")
            .unwrap();
        assert!(source.with_extension("db-wal").exists());
        snapshot(&source, &dest).unwrap();
        let result: String = Connection::open(&dest)
            .unwrap()
            .query_row("SELECT value FROM t", [], |r| r.get(0))
            .unwrap();
        assert_eq!(result, "committed");
        assert!(snapshot(&source, &dest).is_err());
        let result: String = Connection::open(&dest)
            .unwrap()
            .query_row("SELECT value FROM t", [], |r| r.get(0))
            .unwrap();
        assert_eq!(result, "committed");
        assert_eq!(
            fs::read_dir(dir.path())
                .unwrap()
                .filter_map(Result::ok)
                .filter(|e| e
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".stationbot-snapshot-"))
                .count(),
            0
        );
    }

    #[test]
    fn missing_source_does_not_create_destination() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.db");
        assert!(snapshot(&dir.path().join("missing.db"), &dest).is_err());
        assert!(!dest.exists());
    }
}
