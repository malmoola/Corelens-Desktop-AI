//! Folders the person picked, kept for the Mac App Store edition.
//!
//! The store's sandbox lets the app use a folder chosen in an open panel
//! until it quits. To have the backup folder, the export folder and the
//! company folder again at the next start, the store's build keeps a
//! security-scoped bookmark of each folder when it is picked
//! (`keep_folder_access`), and opens every kept one again at start
//! (`reopen_all`). The direct download is not sandboxed and keeps nothing
//! here.
//!
//! The bookmarks are Apple's (`corelens-macos`), written from its
//! documentation; not yet run on a Mac.

use rusqlite::{params, Connection};
use tauri::State;

use crate::AppState;

/// The table, made by the base schema and by migration 14.
pub fn table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "-- A security-scoped bookmark per folder picked in the Mac App Store's
         -- build, so the sandbox lets the app open it again after a restart.
         -- Empty in every other build.
         CREATE TABLE IF NOT EXISTS folder_access (
             path TEXT PRIMARY KEY,
             bookmark BLOB NOT NULL,
             kept_ms INTEGER NOT NULL
         );",
    )
}

fn put(conn: &Connection, path: &str, bookmark: &[u8], now_ms: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO folder_access (path, bookmark, kept_ms) VALUES (?1, ?2, ?3)
         ON CONFLICT(path) DO UPDATE SET bookmark = excluded.bookmark, kept_ms = excluded.kept_ms",
        params![path, bookmark, now_ms],
    )?;
    Ok(())
}

fn all(conn: &Connection) -> rusqlite::Result<Vec<(String, Vec<u8>)>> {
    conn.prepare("SELECT path, bookmark FROM folder_access ORDER BY path")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Keeps a folder picked just now, in the store's build. False, and nothing
/// kept, in every other build.
pub fn keep(conn: &Connection, path: &str, store: bool) -> Result<bool, String> {
    if !store {
        return Ok(false);
    }
    let path = path.trim();
    if path.is_empty() {
        return Err("No folder to keep.".into());
    }
    let bookmark = corelens_macos::bookmark(std::path::Path::new(path))?;
    put(conn, path, &bookmark, now_ms()).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Opens every kept folder again, for this process's life, and refreshes a
/// bookmark macOS says is stale. Returns a line for each that could not be
/// opened; those are kept, in case the folder comes back (a drive plugged
/// in again).
pub fn reopen_all(conn: &Connection, store: bool) -> Vec<String> {
    if !store {
        return Vec::new();
    }
    let kept = match all(conn) {
        Ok(k) => k,
        Err(e) => return vec![format!("could not read the kept folders: {e}")],
    };
    let mut problems = Vec::new();
    for (path, bookmark) in kept {
        match corelens_macos::reopen(&bookmark) {
            Ok(back) if back.stale => {
                let now = back.path.to_string_lossy().into_owned();
                if let Ok(fresh) = corelens_macos::bookmark(&back.path) {
                    let _ = put(conn, &now, &fresh, now_ms());
                }
            }
            Ok(_) => {}
            Err(e) => problems.push(format!("{path}: {e}")),
        }
    }
    problems
}

/// The page calls this with each folder picked in the open panel.
#[tauri::command(async)]
pub fn keep_folder_access(state: State<'_, AppState>, path: String) -> Result<bool, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    keep(&conn, &path, crate::edition::STORE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        conn
    }

    #[test]
    fn a_fresh_database_has_the_table() {
        assert!(all(&db()).unwrap().is_empty());
    }

    /// A database from before (schema 13) gains the table when it is opened.
    #[test]
    fn a_database_from_before_gains_the_table() {
        let conn = db();
        conn.execute_batch("DROP TABLE folder_access; UPDATE schema_info SET version = 13;").unwrap();
        assert!(all(&conn).is_err());
        crate::db::migrate_for_tests(&conn);
        assert!(all(&conn).unwrap().is_empty());
        let v: i64 = conn.query_row("SELECT version FROM schema_info", [], |r| r.get(0)).unwrap();
        assert_eq!(v, crate::db::SCHEMA_VERSION);
    }

    #[test]
    fn the_direct_download_keeps_nothing() {
        let conn = db();
        assert_eq!(keep(&conn, "/Users/someone/Backups", false), Ok(false));
        assert!(all(&conn).unwrap().is_empty());
        assert!(reopen_all(&conn, false).is_empty());
    }

    #[test]
    fn a_folder_kept_again_replaces_its_bookmark() {
        let conn = db();
        put(&conn, "/Volumes/Share/Projects", b"first", 1).unwrap();
        put(&conn, "/Volumes/Share/Projects", b"second", 2).unwrap();
        put(&conn, "/Users/someone/Backups", b"other", 3).unwrap();
        assert_eq!(all(&conn).unwrap(), vec![("/Users/someone/Backups".to_string(), b"other".to_vec()), ("/Volumes/Share/Projects".to_string(), b"second".to_vec())]);
    }

    /// Where there are no bookmarks (anything but a Mac), the store's build
    /// says so for each kept folder rather than failing to start.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_bookmark_that_cannot_be_opened_is_reported_and_kept() {
        let conn = db();
        put(&conn, "/Volumes/Share/Projects", b"not a bookmark", 1).unwrap();
        let problems = reopen_all(&conn, true);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].starts_with("/Volumes/Share/Projects: "), "{problems:?}");
        assert_eq!(all(&conn).unwrap().len(), 1);
        assert!(keep(&conn, "/tmp", true).is_err());
    }
}
