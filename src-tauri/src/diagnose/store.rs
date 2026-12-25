//! Diagnoses as the project keeps them: one row per run, its whole report
//! as JSON, every text in it already through the redaction gate. The
//! previous run of the same scope is what the next one is compared with.
//! Deleted with the project; pruned with the AI audit record's retention.

use corelens_diagnose::model::Report;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// Schema 11.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS diagnostic_runs (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            scope_key TEXT NOT NULL,
            started_ms INTEGER NOT NULL,
            source TEXT NOT NULL,
            body TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS diagnostic_runs_scope ON diagnostic_runs (project_id, scope_key, started_ms DESC);",
    )
}

pub fn put(conn: &Connection, project_id: &str, source: &str, r: &Report) -> rusqlite::Result<()> {
    let body = serde_json::to_string(r).unwrap_or_default();
    conn.execute(
        "INSERT INTO diagnostic_runs (id, project_id, scope_key, started_ms, source, body) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        params![r.id, project_id, r.scope.key(), r.started_ms, source, body],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<(String, Report)>> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT project_id, body FROM diagnostic_runs WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(p, b)| serde_json::from_str(&b).ok().map(|r| (p, r))))
}

/// The newest run of this scope before `before_ms` that can be compared
/// with: one that went to its end and read a device. A run that was
/// stopped, or that reached nothing, saw only a part of the network or
/// none: compared with it, every fault would be new.
pub fn previous(
    conn: &Connection,
    project_id: &str,
    scope_key: &str,
    before_ms: i64,
) -> rusqlite::Result<Option<Report>> {
    let mut stmt = conn.prepare("SELECT body FROM diagnostic_runs WHERE project_id = ?1 AND scope_key = ?2 AND started_ms < ?3 ORDER BY started_ms DESC")?;
    let mut rows = stmt.query(params![project_id, scope_key, before_ms])?;
    while let Some(row) = rows.next()? {
        let body: String = row.get(0)?;
        let whole = serde_json::from_str::<Report>(&body)
            .ok()
            .filter(|r| !r.cancelled && r.devices.iter().any(|d| d.reached));
        if whole.is_some() {
            return Ok(whole);
        }
    }
    Ok(None)
}

/// The project's newest diagnoses, whatever their scope, newest first: up
/// to `limit` of them.
pub fn newest(conn: &Connection, project_id: &str, limit: i64) -> rusqlite::Result<Vec<Report>> {
    let mut stmt = conn.prepare(
        "SELECT body FROM diagnostic_runs WHERE project_id = ?1 ORDER BY started_ms DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![project_id, limit], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|b| serde_json::from_str::<Report>(&b).ok())
        .collect())
}

/// The newest run of the whole project, for knowing where an address is.
pub fn latest_project(conn: &Connection, project_id: &str) -> rusqlite::Result<Option<Report>> {
    previous(conn, project_id, "project", i64::MAX)
}

/// One line of the list the page shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub scope: String,
    pub started_ms: i64,
    pub source: String,
    pub critical: usize,
    pub warning: usize,
    pub top_cause: Option<String>,
    pub cancelled: bool,
}

pub fn list(conn: &Connection, project_id: &str, limit: i64) -> rusqlite::Result<Vec<Summary>> {
    let mut stmt = conn.prepare("SELECT source, body FROM diagnostic_runs WHERE project_id = ?1 ORDER BY started_ms DESC LIMIT ?2")?;
    let rows = stmt.query_map(params![project_id, limit], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|(source, b)| serde_json::from_str::<Report>(&b).ok().map(|r| (source, r)))
        .map(|(source, r)| {
            use corelens_diagnose::playbook::Severity;
            Summary {
                id: r.id.clone(),
                scope: r.scope.describe(),
                started_ms: r.started_ms,
                source,
                critical: r
                    .findings
                    .iter()
                    .filter(|f| f.severity == Severity::Critical)
                    .count(),
                warning: r
                    .findings
                    .iter()
                    .filter(|f| f.severity == Severity::Warning)
                    .count(),
                top_cause: r.top_cause().map(|c| c.title.clone()),
                cancelled: r.cancelled,
            }
        })
        .collect())
}

/// The reports of a project's diagnoses run inside investigation
/// `investigation_id` that started at or after `since_ms`, oldest first.
pub fn inside(
    conn: &Connection,
    project_id: &str,
    investigation_id: &str,
    since_ms: i64,
) -> rusqlite::Result<Vec<Report>> {
    if investigation_id.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare("SELECT body FROM diagnostic_runs WHERE project_id = ?1 AND started_ms >= ?2 ORDER BY started_ms, id")?;
    let rows = stmt.query_map(params![project_id, since_ms], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|b| serde_json::from_str::<Report>(&b).ok())
        .filter(|r| r.inside.as_deref() == Some(investigation_id))
        .collect())
}

pub fn clear(conn: &Connection, project_id: Option<&str>) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM diagnostic_runs WHERE (?1 IS NULL OR project_id = ?1)",
        params![project_id],
    )
}

/// Runs older than the retention.
pub fn prune(conn: &Connection, now_ms: i64, days: i64) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM diagnostic_runs WHERE started_ms < ?1",
        params![now_ms - days * 86_400_000],
    )
}

pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    // A saved pattern outlives its project as general knowledge (what kind
    // of complaint, what kind of cause); that customer's words and
    // commands go with the project, and so does the project's id, so that
    // a project brought back under the same id is not shown them.
    conn.execute("UPDATE diagnose_patterns SET project_id = '', symptom = '', commands = '[]' WHERE project_id != '' AND project_id NOT IN (SELECT id FROM projects)", [])?;
    conn.execute(
        "DELETE FROM diagnostic_runs WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )
}

/// A project being deleted: its saved patterns keep their general part
/// and belong to no project from now on, as [`purge_orphans`] leaves them.
pub fn forget_patterns_of(conn: &Connection, project_id: &str) -> rusqlite::Result<usize> {
    if project_id.is_empty() {
        return Ok(0);
    }
    conn.execute("UPDATE diagnose_patterns SET project_id = '', symptom = '', commands = '[]' WHERE project_id = ?1", params![project_id])
}

/// Schema 16: the patterns the engineer saved from verified fixes.
pub fn pattern_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS diagnose_patterns (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            saved_ms INTEGER NOT NULL,
            project_id TEXT NOT NULL,
            playbook TEXT NOT NULL,
            cause TEXT NOT NULL,
            platform TEXT NOT NULL DEFAULT '',
            symptom TEXT NOT NULL DEFAULT '',
            commands TEXT NOT NULL DEFAULT '[]',
            run_id TEXT NOT NULL DEFAULT '',
            step INTEGER NOT NULL DEFAULT 0,
            UNIQUE (run_id, step)
        );",
    )
}

/// One pattern to keep.
pub struct NewPattern<'a> {
    pub saved_ms: i64,
    pub project_id: &'a str,
    pub playbook: &'a str,
    pub cause: &'a str,
    pub platform: &'a str,
    pub symptom: &'a str,
    pub commands: &'a [String],
    pub run_id: &'a str,
    pub step: u32,
}

/// Keeps a pattern; saving the same step of the same run again keeps one.
pub fn save_pattern(conn: &Connection, p: &NewPattern<'_>) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO diagnose_patterns (saved_ms, project_id, playbook, cause, platform, symptom, commands, run_id, step)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(run_id, step) DO UPDATE SET saved_ms = excluded.saved_ms",
        params![p.saved_ms, p.project_id, p.playbook, p.cause, p.platform, p.symptom, serde_json::to_string(p.commands).unwrap_or_else(|_| "[]".into()), p.run_id, p.step],
    )?;
    conn.query_row(
        "SELECT id FROM diagnose_patterns WHERE run_id = ?1 AND step = ?2",
        params![p.run_id, p.step],
        |r| r.get(0),
    )
}

/// Every saved pattern, newest first, as `project_id` may see it: the
/// complaint's words, the commands and the run only for its own.
pub fn patterns_for(
    conn: &Connection,
    project_id: &str,
) -> rusqlite::Result<Vec<corelens_diagnose::model::PatternIn>> {
    let mut stmt = conn.prepare("SELECT id, saved_ms, project_id, playbook, cause, platform, symptom, commands, run_id FROM diagnose_patterns ORDER BY saved_ms DESC, id DESC")?;
    let rows = stmt.query_map([], |r| {
        let own = r.get::<_, String>(2)? == project_id;
        let commands: String = r.get(7)?;
        Ok(corelens_diagnose::model::PatternIn {
            id: r.get(0)?,
            saved_ms: r.get(1)?,
            playbook: r.get(3)?,
            cause: r.get(4)?,
            platform: r.get(5)?,
            same_project: own,
            symptom: if own { r.get(6)? } else { String::new() },
            commands: if own {
                serde_json::from_str(&commands).unwrap_or_default()
            } else {
                Vec::new()
            },
            run_id: if own { r.get(8)? } else { String::new() },
        })
    })?;
    rows.collect()
}

/// Deletes a pattern kept by `project_id`; one kept by another project, or
/// left by a deleted one, is not touched. Returns the rows deleted.
pub fn delete_pattern(conn: &Connection, id: i64, project_id: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM diagnose_patterns WHERE id = ?1 AND project_id = ?2 AND project_id != ''",
        params![id, project_id],
    )
}
