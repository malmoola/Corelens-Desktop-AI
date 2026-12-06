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

use rusqlite::{params, Connection, OptionalExtension};
use tauri::State;

use crate::AppState;

/// The owner of a folder that belongs to no workspace: the computer's own
/// (the backup, export and company folders).
pub const APP: &str = "";

/// The table, made by the base schema and by migration 14.
pub fn table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "-- A security-scoped bookmark per folder picked in the Mac App Store's
         -- build, so the sandbox lets the app open it again after a restart.
         -- Kept per owner: a workspace's documents folder is its own, and the
         -- computer's folders have the empty owner. Empty in every other build.
         CREATE TABLE IF NOT EXISTS folder_access (
             workspace_id TEXT NOT NULL DEFAULT '',
             path TEXT NOT NULL,
             bookmark BLOB NOT NULL,
             kept_ms INTEGER NOT NULL,
             PRIMARY KEY (workspace_id, path)
         );",
    )
}

/// Schema 30: bookmarks are kept per workspace, and the documents folder
/// that was one setting for the whole computer is given to every workspace
/// that exists, with its bookmark.
pub fn schema_30(conn: &Connection) -> rusqlite::Result<()> {
    let has_owner = conn
        .prepare("SELECT 1 FROM pragma_table_info('folder_access') WHERE name = 'workspace_id'")?
        .exists([])?;
    if !has_owner {
        conn.execute_batch(
            "ALTER TABLE folder_access RENAME TO folder_access_old;
             CREATE TABLE folder_access (
                 workspace_id TEXT NOT NULL DEFAULT '',
                 path TEXT NOT NULL,
                 bookmark BLOB NOT NULL,
                 kept_ms INTEGER NOT NULL,
                 PRIMARY KEY (workspace_id, path)
             );
             INSERT INTO folder_access (workspace_id, path, bookmark, kept_ms) SELECT '', path, bookmark, kept_ms FROM folder_access_old;
             DROP TABLE folder_access_old;",
        )?;
    }
    let key = crate::workspace_settings::LIBRARY_FOLDER;
    let folder: Option<String> = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?
        .filter(|v: &String| !v.trim().is_empty());
    if let Some(folder) = folder {
        conn.execute("INSERT OR IGNORE INTO workspace_settings (workspace_id, key, value) SELECT id, ?1, ?2 FROM workspaces", params![key, folder])?;
        conn.execute(
            "INSERT OR IGNORE INTO folder_access (workspace_id, path, bookmark, kept_ms)
             SELECT w.id, f.path, f.bookmark, f.kept_ms FROM workspaces w, folder_access f WHERE f.workspace_id = '' AND f.path = ?1",
            params![folder],
        )?;
    }
    conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?;
    Ok(())
}

fn put(
    conn: &Connection,
    owner: &str,
    path: &str,
    bookmark: &[u8],
    now_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO folder_access (workspace_id, path, bookmark, kept_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(workspace_id, path) DO UPDATE SET bookmark = excluded.bookmark, kept_ms = excluded.kept_ms",
        params![owner, path, bookmark, now_ms],
    )?;
    Ok(())
}

/// Every kept folder with its owner.
fn all(conn: &Connection) -> rusqlite::Result<Vec<(String, String, Vec<u8>)>> {
    conn.prepare(
        "SELECT workspace_id, path, bookmark FROM folder_access ORDER BY workspace_id, path",
    )?
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
    .collect()
}

/// Lets go of one folder an owner kept, or of all of them (a workspace
/// that is deleted).
pub fn forget(conn: &Connection, owner: &str, path: Option<&str>) -> rusqlite::Result<usize> {
    match path {
        Some(p) => conn.execute(
            "DELETE FROM folder_access WHERE workspace_id = ?1 AND path = ?2",
            params![owner, p],
        ),
        None => conn.execute(
            "DELETE FROM folder_access WHERE workspace_id = ?1",
            params![owner],
        ),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Keeps a folder picked just now, in the store's build. False, and nothing
/// kept, in every other build.
pub fn keep(conn: &Connection, owner: &str, path: &str, store: bool) -> Result<bool, String> {
    if !store {
        return Ok(false);
    }
    let path = path.trim();
    if path.is_empty() {
        return Err("No folder to keep.".into());
    }
    let bookmark = corelens_macos::bookmark(std::path::Path::new(path))?;
    put(conn, owner, path, &bookmark, now_ms()).map_err(|e| e.to_string())?;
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
    for (owner, path, bookmark) in kept {
        match corelens_macos::reopen(&bookmark) {
            Ok(back) if back.stale => {
                let now = back.path.to_string_lossy().into_owned();
                if let Ok(fresh) = corelens_macos::bookmark(&back.path) {
                    let _ = put(conn, &owner, &now, &fresh, now_ms());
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
    keep(&conn, APP, &path, crate::edition::STORE)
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
        conn.execute_batch("DROP TABLE folder_access; UPDATE schema_info SET version = 13;")
            .unwrap();
        assert!(all(&conn).is_err());
        crate::db::migrate_for_tests(&conn);
        assert!(all(&conn).unwrap().is_empty());
        let v: i64 = conn
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, crate::db::SCHEMA_VERSION);
    }

    #[test]
    fn the_direct_download_keeps_nothing() {
        let conn = db();
        assert_eq!(keep(&conn, APP, "/Users/someone/Backups", false), Ok(false));
        assert!(all(&conn).unwrap().is_empty());
        assert!(reopen_all(&conn, false).is_empty());
    }

    #[test]
    fn a_folder_kept_again_replaces_its_bookmark() {
        let conn = db();
        put(&conn, APP, "/Volumes/Share/Projects", b"first", 1).unwrap();
        put(&conn, APP, "/Volumes/Share/Projects", b"second", 2).unwrap();
        put(&conn, APP, "/Users/someone/Backups", b"other", 3).unwrap();
        assert_eq!(
            all(&conn).unwrap(),
            vec![
                (
                    String::new(),
                    "/Users/someone/Backups".to_string(),
                    b"other".to_vec()
                ),
                (
                    String::new(),
                    "/Volumes/Share/Projects".to_string(),
                    b"second".to_vec()
                )
            ]
        );
    }

    /// Where there are no bookmarks (anything but a Mac), the store's build
    /// says so for each kept folder rather than failing to start.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_bookmark_that_cannot_be_opened_is_reported_and_kept() {
        let conn = db();
        put(&conn, APP, "/Volumes/Share/Projects", b"not a bookmark", 1).unwrap();
        let problems = reopen_all(&conn, true);
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].starts_with("/Volumes/Share/Projects: "),
            "{problems:?}"
        );
        assert_eq!(all(&conn).unwrap().len(), 1);
        assert!(keep(&conn, APP, "/tmp", true).is_err());
    }

    /// Two workspaces keep the same path under their own owner, and one is
    /// let go without the other; a deleted workspace takes all of its own.
    #[test]
    fn bookmarks_are_kept_per_workspace() {
        let conn = db();
        put(&conn, "ws-a", "/Volumes/Docs", b"a", 1).unwrap();
        put(&conn, "ws-b", "/Volumes/Docs", b"b", 2).unwrap();
        put(&conn, "ws-b", "/Volumes/More", b"c", 3).unwrap();
        put(&conn, APP, "/Volumes/Docs", b"app", 4).unwrap();
        assert_eq!(all(&conn).unwrap().len(), 4);
        assert_eq!(forget(&conn, "ws-a", Some("/Volumes/Docs")).unwrap(), 1);
        assert_eq!(
            all(&conn)
                .unwrap()
                .iter()
                .filter(|r| r.1 == "/Volumes/Docs")
                .count(),
            2
        );
        assert_eq!(forget(&conn, "ws-b", None).unwrap(), 2);
        assert_eq!(
            all(&conn).unwrap(),
            vec![(String::new(), "/Volumes/Docs".to_string(), b"app".to_vec())]
        );
    }

    /// A database from before the owner column keeps every bookmark as the
    /// computer's, and the documents folder it had is given, with its
    /// bookmark, to each workspace; the computer's own setting is gone.
    #[test]
    fn schema_30_moves_the_documents_folder_into_every_workspace() {
        let conn = db();
        let w = crate::workspaces::create(&conn, "Customer A").unwrap();
        conn.execute_batch(
            "DROP TABLE folder_access;
             CREATE TABLE folder_access (path TEXT PRIMARY KEY, bookmark BLOB NOT NULL, kept_ms INTEGER NOT NULL);
             INSERT INTO folder_access VALUES ('/Volumes/Docs', x'01', 5), ('/Volumes/Backups', x'02', 6);
             INSERT INTO app_settings (key, value) VALUES ('aiLibraryFolder', '/Volumes/Docs');
             UPDATE schema_info SET version = 29;",
        )
        .unwrap();
        crate::db::migrate_for_tests(&conn);
        let v: i64 = conn
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, crate::db::SCHEMA_VERSION);
        let rows = all(&conn).unwrap();
        assert!(rows.contains(&(String::new(), "/Volumes/Backups".into(), vec![2])));
        assert!(rows.contains(&(String::new(), "/Volumes/Docs".into(), vec![1])));
        for ws in [w.id.as_str(), crate::workspaces::UNASSIGNED] {
            assert!(
                rows.contains(&(ws.to_string(), "/Volumes/Docs".into(), vec![1])),
                "{ws}"
            );
            assert!(
                !rows.iter().any(|r| r.0 == ws && r.1 == "/Volumes/Backups"),
                "{ws}"
            );
            assert_eq!(
                crate::workspace_settings::value_of(
                    &conn,
                    ws,
                    crate::workspace_settings::LIBRARY_FOLDER
                )
                .unwrap()
                .as_deref(),
                Some("/Volumes/Docs")
            );
        }
        let left: i64 = conn
            .query_row(
                "SELECT count(*) FROM app_settings WHERE key = 'aiLibraryFolder'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }
}
