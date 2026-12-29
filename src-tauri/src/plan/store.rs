//! The plans of a project and the state of the job its chat is on, in the
//! project database.

use rusqlite::{params, Connection, OptionalExtension};

use super::model::{Plan, PlanStatus, StepStatus};

pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS plans (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            created_ms INTEGER NOT NULL,
            status TEXT NOT NULL,
            body TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS plans_time ON plans (project_id, created_ms DESC);
        CREATE TABLE IF NOT EXISTS job_state (
            project_id TEXT PRIMARY KEY,
            updated_ms INTEGER NOT NULL,
            body TEXT NOT NULL
        );",
    )
}

pub fn put(conn: &Connection, p: &Plan) -> rusqlite::Result<()> {
    let body = serde_json::to_string(p).unwrap_or_default();
    conn.execute(
        "INSERT INTO plans (id, project_id, created_ms, status, body) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET status = excluded.status, body = excluded.body",
        params![p.id, p.project_id, p.created_ms, p.status.as_str(), body],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<Plan>> {
    let body: Option<String> = conn
        .query_row("SELECT body FROM plans WHERE id = ?1", [id], |r| r.get(0))
        .optional()?;
    Ok(body.and_then(|b| serde_json::from_str(&b).ok()))
}

/// A project's plans, newest first.
pub fn list(conn: &Connection, project_id: &str, limit: i64) -> rusqlite::Result<Vec<Plan>> {
    let mut st = conn.prepare(
        "SELECT body FROM plans WHERE project_id = ?1 ORDER BY created_ms DESC LIMIT ?2",
    )?;
    let rows = st.query_map(params![project_id, limit], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|b| serde_json::from_str(&b).ok())
        .collect())
}

/// Plans open when the application last closed: nobody waits for one that
/// was pending, and the secrets typed for one on its way are gone.
pub fn close_interrupted(conn: &Connection) -> rusqlite::Result<usize> {
    let open: Vec<String> = {
        let mut st = conn.prepare(
            "SELECT body FROM plans WHERE status IN ('pending', 'running', 'review', 'stopped', 'repair')",
        )?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.filter_map(Result::ok).collect()
    };
    let mut n = 0;
    for body in open {
        let Ok(mut p) = serde_json::from_str::<Plan>(&body) else {
            continue;
        };
        p.status = PlanStatus::Interrupted;
        p.note = "Corelens closed before this plan ended. What was done is below; the step that was running may have been carried out in part, so read that device before anything else.".into();
        for s in &mut p.steps {
            match s.status {
                StepStatus::Running => {
                    s.status = StepStatus::Failed;
                    // Its change can have been made without a word of it here.
                    s.sent = s.sent || !s.change_id.is_empty();
                    s.message = "Corelens closed while this step was running.".into();
                }
                StepStatus::Pending => s.status = StepStatus::NotRun,
                _ => {}
            }
        }
        put(conn, &p)?;
        n += 1;
    }
    Ok(n)
}
