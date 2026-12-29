//! The change record: every proposal, whoever made it, and everything
//! that happened to it, in the project database.
//!
//! One row per change, its whole record as JSON (the shape the page
//! reads), so a record written by this version reads back whole in the
//! next. Every text in it — snapshots, push output, verification — passed
//! the redaction gate before it was stored. Deleted with its project;
//! pruned by the retention set in Settings → AI.

use rusqlite::{params, Connection, OptionalExtension};

use super::Change;

/// Schema 10.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS config_changes (
            id TEXT PRIMARY KEY,
            project_id TEXT,
            created_ms INTEGER NOT NULL,
            status TEXT NOT NULL,
            body TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS config_changes_time ON config_changes (project_id, created_ms DESC);",
    )
}

pub fn put(conn: &Connection, c: &Change) -> rusqlite::Result<()> {
    let body = serde_json::to_string(c).unwrap_or_default();
    conn.execute(
        "INSERT INTO config_changes (id, project_id, created_ms, status, body) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET status = excluded.status, body = excluded.body",
        params![c.id, c.project_id, c.created_ms, c.status.as_str(), body],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<Change>> {
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM config_changes WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(body
        .and_then(|b| serde_json::from_str(&b).ok())
        .map(in_one_form))
}

/// A record an earlier version made of a PAN-OS change holds the tree the
/// device printed: as `set` lines, as every configuration read since is, or
/// a rollback of it would compare one form with the other. One that cannot
/// be read so is withheld, which offers no comparison.
fn in_one_form(mut c: Change) -> Change {
    use super::platform::{panos_text::as_set_lines, Platform};
    for t in c
        .targets
        .iter_mut()
        .filter(|t| t.platform == Platform::PanOs)
    {
        for text in [&mut t.snapshot, &mut t.after] {
            if text.lines().any(|l| l.trim() == "config {") {
                *text = as_set_lines(text).unwrap_or_else(|_| crate::mcp::redact::WITHHELD.into());
            }
        }
    }
    c
}

/// Newest first; one project's when named.
pub fn list(
    conn: &Connection,
    project_id: Option<&str>,
    limit: i64,
) -> rusqlite::Result<Vec<Change>> {
    let mut stmt = conn.prepare("SELECT body FROM config_changes WHERE (?1 IS NULL OR project_id = ?1) ORDER BY created_ms DESC LIMIT ?2")?;
    let rows = stmt.query_map(params![project_id, limit], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|b| serde_json::from_str(&b).ok())
        .collect())
}

/// The changes with a device at `address` that is still waiting: on the
/// device's confirm timer, or on the engineer's Read it now or Plan rollback
/// after it ([`super::Target::waiting`]). In any project, since an address
/// is one device whichever project names it.
pub fn waiting_at(conn: &Connection, address: &str) -> rusqlite::Result<Vec<Change>> {
    // Only rows that could hold such a device are read and parsed; which of
    // their devices waits is told from the parsed record.
    let mut stmt = conn.prepare(r#"SELECT body FROM config_changes WHERE body LIKE '%"deviceRollingBack"%' OR body GLOB '*"confirmByMs":[0-9]*'"#)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|b| serde_json::from_str::<Change>(&b).ok())
        .filter(|c| {
            c.targets
                .iter()
                .any(|t| t.address == address && t.waiting())
        })
        .collect())
}

/// A change of `project_id` still open: a proposal waiting for its
/// decision, one under way, or one with a device waiting on its confirm
/// timer or on the engineer's Read it now ([`super::Target::waiting`]).
/// While there is one, the project's records are still to be written.
pub fn open_in_project(conn: &Connection, project_id: &str) -> rusqlite::Result<Option<Change>> {
    let mut stmt = conn.prepare("SELECT body FROM config_changes WHERE project_id = ?1")?;
    let rows = stmt.query_map(params![project_id], |r| r.get::<_, String>(0))?;
    let open = rows
        .filter_map(Result::ok)
        .filter_map(|b| serde_json::from_str::<Change>(&b).ok())
        .find(|c| {
            matches!(
                c.status,
                super::ChangeStatus::Pending | super::ChangeStatus::Running
            ) || c.targets.iter().any(super::Target::waiting)
        });
    Ok(open)
}

/// Why a project cannot be deleted yet, where a change of it is still
/// open; deleting it would erase records that change still writes, and
/// forget a device that is held.
pub fn refuse_delete(conn: &Connection, project_id: &str) -> Result<(), String> {
    match open_in_project(conn, project_id).map_err(|e| e.to_string())? {
        None => Ok(()),
        Some(c) => Err(format!(
            "The project cannot be deleted yet: change {} of it is still {}. Decide it, or let its device's timer run out and read it, then delete the project.",
            c.id,
            if c.targets.iter().any(super::Target::waiting) { "waiting on a device's confirm timer or on Read it now" } else { "waiting for a decision or under way" }
        )),
    }
}

/// Changes left waiting or running when the app last closed: no one is
/// waiting for them any more, so they are closed and say why. A read-back
/// the last process had scheduled is not run by this one, so no device
/// says one is due any more; Read it now is what reads it. Returns how
/// many changes were closed.
pub fn close_interrupted(conn: &Connection) -> rusqlite::Result<usize> {
    let open: Vec<String> = {
        let mut stmt =
            conn.prepare("SELECT body FROM config_changes WHERE status IN ('pending', 'running')")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.filter_map(Result::ok).collect()
    };
    let mut n = 0;
    for body in open {
        if let Ok(mut c) = serde_json::from_str::<Change>(&body) {
            c.interrupted();
            put(conn, &c)?;
            n += 1;
        }
    }
    let scheduled: Vec<String> = {
        let mut stmt = conn.prepare(
            r#"SELECT body FROM config_changes WHERE body GLOB '*"readBackAtMs":[0-9]*'"#,
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.filter_map(Result::ok).collect()
    };
    for body in scheduled {
        if let Ok(mut c) = serde_json::from_str::<Change>(&body) {
            for t in &mut c.targets {
                t.read_back_at_ms = None;
            }
            put(conn, &c)?;
        }
    }
    Ok(n)
}

/// Closed changes older than `days`.
pub fn prune(conn: &Connection, now_ms: i64, days: i64) -> rusqlite::Result<usize> {
    let before = now_ms - days.max(1) * 86_400_000;
    let removed = conn.execute(
        "DELETE FROM config_changes WHERE created_ms < ?1 AND status NOT IN ('pending', 'running')",
        params![before],
    )?;
    // A fingerprint is kept while its change is, and goes with it. One
    // younger than the cutoff may belong to a proposal still reading its
    // devices, whose change is not stored yet.
    conn.execute("DELETE FROM change_fingerprints WHERE created_ms < ?1 AND change_id NOT IN (SELECT id FROM config_changes)", params![before])?;
    Ok(removed)
}

pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    let removed = conn.execute("DELETE FROM config_changes WHERE project_id IS NOT NULL AND project_id NOT IN (SELECT id FROM projects)", [])?;
    Ok(removed
        + conn.execute(
            "DELETE FROM change_fingerprints WHERE project_id NOT IN (SELECT id FROM projects)",
            [],
        )?)
}

#[cfg(test)]
mod form_tests {
    use super::*;

    #[test]
    fn a_record_of_the_tree_is_read_as_lines_and_a_broken_one_is_withheld() {
        let kind = crate::mcp::changes::Kind::Change;
        let mut c = crate::mcp::changes::rollback::fixture(kind, "c1", "p1");
        c.targets[0].platform = crate::mcp::changes::platform::Platform::PanOs;
        c.targets[0].snapshot = "config {\n  shared {\n    x y;\n  }\n}\n".into();
        c.targets[0].after = "config {\n  shared {\n    x y;\n".into();
        let c = in_one_form(c);
        assert_eq!(c.targets[0].snapshot, "set shared x y");
        assert_eq!(c.targets[0].after, crate::mcp::redact::WITHHELD);
        let again = in_one_form(c.clone());
        assert_eq!(again.targets[0].snapshot, c.targets[0].snapshot);
    }
}
