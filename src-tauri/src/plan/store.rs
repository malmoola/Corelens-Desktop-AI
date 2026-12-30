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
    let bodies: Vec<String> = rows.filter_map(Result::ok).collect();
    let plans: Vec<Plan> = bodies
        .iter()
        .filter_map(|b| serde_json::from_str(b).ok())
        .collect();
    let unread = bodies.len() - plans.len();
    if unread > 0 {
        crate::applog::warn(
            "plan",
            &format!(
                "{unread} of {} plans kept for this project are not listed: this version cannot read them",
                bodies.len()
            ),
        );
    }
    Ok(plans)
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
    let mut unread = 0;
    for body in open {
        let Ok(mut p) = serde_json::from_str::<Plan>(&body) else {
            unread += 1;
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
    // One this version cannot read is no more open than the others: it is
    // closed by its status alone, its body left as it was written.
    if unread > 0 {
        n += conn.execute(
            "UPDATE plans SET status = 'interrupted'
             WHERE status IN ('pending', 'running', 'review', 'stopped', 'repair')",
            [],
        )?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(conn: &Connection, id: &str, status: &str, body: &str) {
        conn.execute(
            "INSERT INTO plans (id, project_id, created_ms, status, body) VALUES (?1, 'p1', 1, ?2, ?3)",
            params![id, status, body],
        )
        .unwrap();
    }

    fn status(conn: &Connection, id: &str) -> String {
        conn.query_row("SELECT status FROM plans WHERE id = ?1", [id], |r| r.get(0))
            .unwrap()
    }

    /// A firewall plan as a build that also knew other steps kept it: each
    /// step with keys this version has no use for.
    const EARLIER: &str = r#"{"id":"plan-old","projectId":"p1","proposer":"chat","title":"Example job","reason":"asked for","status":"done","createdMs":1,"deadlineMs":2,"steps":[{"target":"FW-1","title":"Make the profile","kind":"config","commands":["set a 1"],"check":["show config running"],"expect":["a"],"undo":[],"undo_note":"","login":"","source":"guide.md, Step 1","status":"done","partNo":0,"warnings":[],"transport":"","sent":true,"repair":false,"before":"","output":"","message":"","changeId":"c1"}],"constraints":[],"decisions":[],"pause":false,"slots":[],"note":""}"#;

    #[test]
    fn a_plan_kept_by_an_earlier_build_still_loads_and_lists() {
        let conn = Connection::open_in_memory().unwrap();
        tables(&conn).unwrap();
        kept(&conn, "plan-old", "done", EARLIER);
        let p = get(&conn, "plan-old").unwrap().expect("it is read");
        assert_eq!(p.steps.len(), 1);
        assert_eq!(p.steps[0].step.commands, ["set a 1"]);
        assert!(p.steps[0].sent);
        assert_eq!(list(&conn, "p1", 10).unwrap().len(), 1);
    }

    /// A plan this version cannot read is not listed, and is not left open
    /// either: closed by its status, with its body as it was.
    #[test]
    fn a_plan_that_cannot_be_read_is_closed_with_the_others() {
        let conn = Connection::open_in_memory().unwrap();
        tables(&conn).unwrap();
        let other = EARLIER
            .replace("plan-old", "plan-other")
            .replace(r#""kind":"config""#, r#""kind":"windows""#);
        assert!(serde_json::from_str::<Plan>(&other).is_err());
        kept(&conn, "plan-other", "running", &other);
        kept(
            &conn,
            "plan-ended",
            "done",
            &other.replace("plan-other", "plan-ended"),
        );
        kept(
            &conn,
            "plan-open",
            "running",
            &EARLIER.replace("plan-old", "plan-open").replace(
                r#""status":"done","createdMs""#,
                r#""status":"running","createdMs""#,
            ),
        );
        assert_eq!(close_interrupted(&conn).unwrap(), 2);
        assert_eq!(status(&conn, "plan-other"), "interrupted");
        assert_eq!(status(&conn, "plan-ended"), "done");
        assert_eq!(status(&conn, "plan-open"), "interrupted");
        let body: String = conn
            .query_row("SELECT body FROM plans WHERE id = 'plan-other'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(body, other, "its body is as it was written");
        let listed = list(&conn, "p1", 10).unwrap();
        assert_eq!(listed.len(), 1, "only what can be read is listed");
        assert_eq!(listed[0].id, "plan-open");
        assert_eq!(close_interrupted(&conn).unwrap(), 0);
    }
}
