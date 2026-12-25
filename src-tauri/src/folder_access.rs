//! The `folder_access` table, as the schema steps make it.
//!
//! The table once held a bookmark for each folder picked in a sandboxed
//! build that was never released. Nothing reads or writes it any more; it
//! is still made by the base schema and by steps 14 and 30, so that every
//! database, those written by earlier versions included, keeps opening and
//! migrating exactly as it did.

use rusqlite::{params, Connection, OptionalExtension};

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

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        conn
    }

    /// Every row with its owner.
    fn all(conn: &Connection) -> rusqlite::Result<Vec<(String, String, Vec<u8>)>> {
        conn.prepare(
            "SELECT workspace_id, path, bookmark FROM folder_access ORDER BY workspace_id, path",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect()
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
