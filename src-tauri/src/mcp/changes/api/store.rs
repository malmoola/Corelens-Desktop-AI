//! The record of API changes, in the project database: one row per change,
//! its whole record as JSON, every body in it through the gate.

use rusqlite::{params, Connection, OptionalExtension};

use super::model::{ApiChange, ApiStatus};

pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS api_changes (
            id TEXT PRIMARY KEY,
            project_id TEXT,
            created_ms INTEGER NOT NULL,
            status TEXT NOT NULL,
            body TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS api_changes_time ON api_changes (project_id, created_ms DESC);",
    )
}

pub fn put(conn: &Connection, c: &ApiChange) -> rusqlite::Result<()> {
    let body = serde_json::to_string(c).unwrap_or_default();
    conn.execute(
        "INSERT INTO api_changes (id, project_id, created_ms, status, body) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET status = excluded.status, body = excluded.body",
        params![c.id, c.project_id, c.created_ms, c.status.as_str(), body],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<ApiChange>> {
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM api_changes WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(body.and_then(|b| serde_json::from_str(&b).ok()))
}

/// Newest first; one project's when named.
pub fn list(
    conn: &Connection,
    project_id: Option<&str>,
    limit: i64,
) -> rusqlite::Result<Vec<ApiChange>> {
    let mut stmt = conn.prepare("SELECT body FROM api_changes WHERE (?1 IS NULL OR project_id = ?1) ORDER BY created_ms DESC LIMIT ?2")?;
    let rows = stmt.query_map(params![project_id, limit], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|b| serde_json::from_str(&b).ok())
        .collect())
}

/// Changes running when the app last closed: closed, saying so. A pending
/// one stays pending; its decision is still the engineer's.
pub fn close_interrupted(conn: &Connection) -> rusqlite::Result<usize> {
    let open: Vec<String> = {
        let mut stmt = conn.prepare("SELECT body FROM api_changes WHERE status = 'running'")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.filter_map(Result::ok).collect()
    };
    let mut n = 0;
    for body in open {
        if let Ok(mut c) = serde_json::from_str::<ApiChange>(&body) {
            c.status = ApiStatus::Interrupted;
            c.note = "Corelens closed while this change was being made. Read the state in the vendor's interface; Roll back puts back the state read before it, where that was kept.".into();
            put(conn, &c)?;
            n += 1;
        }
    }
    Ok(n)
}

pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM api_changes WHERE project_id IS NOT NULL AND project_id NOT IN (SELECT id FROM projects)", [])
}
