//! Where the job a project's chat is on stands.
//!
//! A model remembers a long job only as far as its context goes, and past a
//! few dozen steps contradicts what it did at the start. So the job is
//! written down apart from the conversation: its goal, what is done, what is
//! under way, what is next, what must hold and what was decided. The chat
//! writes it after every step (`update_job_state`), an approved plan writes
//! it by itself, and every question is sent with it, so it is what the
//! model reads first.
//!
//! The job is done in parts of a few steps. A part that ends is a
//! checkpoint: the engineer is given a summary and reviews it, and the next
//! question starts a fresh conversation that holds this state and nothing
//! older. The older messages stay in the panel and in the record; they are
//! only no longer sent.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;

use crate::commands::{open_project, AppState};
use crate::mcp::{self, redact, tools};
use crate::plan::model::{Plan, PlanStatus};
use crate::vault_commands::db_err;

pub const TOOL: &str = "update_job_state";

/// What begins the state where it is sent with a question.
pub const HEADING: &str = "[Where the job stands, kept by Corelens. Read it first: it is right where the conversation differs.]";

/// The most entries a list holds and the longest one: a state document that
/// grows without end is the context it is there to save.
const MOST: usize = 60;
const LONGEST: usize = 400;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub goal: String,
    pub completed: Vec<String>,
    pub in_progress: Vec<String>,
    pub next: Vec<String>,
    pub constraints: Vec<String>,
    pub decisions: Vec<String>,
    /// The whole job is done: nothing is sent with the next question.
    pub done: bool,
    /// The parts that ended so far.
    pub part: u32,
    /// The last message of the conversation when a part ended: it and what
    /// is before it are sent no more.
    pub after_message: i64,
    pub updated_ms: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    goal: String,
    #[serde(default)]
    completed: Vec<String>,
    #[serde(default)]
    in_progress: Vec<String>,
    #[serde(default)]
    next: Vec<String>,
    #[serde(default)]
    constraints: Vec<String>,
    #[serde(default)]
    decisions: Vec<String>,
    #[serde(default)]
    part_done: bool,
    #[serde(default)]
    job_done: bool,
}

pub fn get(conn: &Connection, project_id: &str) -> Option<Job> {
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM job_state WHERE project_id = ?1",
            [project_id],
            |r| r.get(0),
        )
        .optional()
        .ok()?;
    body.and_then(|b| serde_json::from_str(&b).ok())
}

fn put(conn: &Connection, project_id: &str, j: &Job) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO job_state (project_id, updated_ms, body) VALUES (?1, ?2, ?3)
         ON CONFLICT(project_id) DO UPDATE SET updated_ms = excluded.updated_ms, body = excluded.body",
        params![project_id, j.updated_ms, serde_json::to_string(j).unwrap_or_default()],
    )?;
    Ok(())
}

pub fn clear(conn: &Connection, project_id: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM job_state WHERE project_id = ?1", [project_id])?;
    Ok(())
}

/// The newest message of the project's conversation.
fn last_message(conn: &Connection, project_id: &str) -> i64 {
    super::transcript::last_id(conn, project_id).unwrap_or(0)
}

/// `new` after `old`, without what is there already, the newest kept where
/// there are too many: a step done or a decision taken earlier is not lost
/// because the model left it out this time.
fn joined(old: &[String], new: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in old.iter().chain(new) {
        let i = redact::cut(i.trim(), LONGEST);
        if !i.is_empty() && !out.contains(&i) {
            out.push(i);
        }
    }
    let over = out.len().saturating_sub(MOST);
    out.drain(..over);
    out
}

/// The state as the model and the engineer read it.
pub fn document(j: &Job) -> String {
    let list = |title: &str, items: &[String]| {
        if items.is_empty() {
            format!("## {title}\nnone\n")
        } else {
            format!("## {title}\n- {}\n", items.join("\n- "))
        }
    };
    format!(
        "# {}\nParts ended so far: {}\n{}{}{}{}{}",
        j.goal,
        j.part,
        list("Completed", &j.completed),
        list("In progress", &j.in_progress),
        list("Next", &j.next),
        list("Constraints", &j.constraints),
        list("Decisions", &j.decisions),
    )
}

/// What goes before a question while a job is open.
pub fn before_question(conn: &Connection, project_id: &str) -> Option<String> {
    get(conn, project_id)
        .filter(|j| !j.done)
        .map(|j| format!("{HEADING}\n{}", document(&j)))
}

/// The id after which messages are sent: nought, or the last message of the
/// part that ended.
pub fn sent_after(conn: &Connection, project_id: &str) -> i64 {
    get(conn, project_id).map_or(0, |j| j.after_message)
}

/// `update_job_state`.
pub fn update(state: &AppState, project_id: &str, arguments: &Value) -> Result<String, String> {
    let a: Args = tools::args(TOOL, arguments)?;
    if a.goal.trim().is_empty() {
        return Err("update_job_state: give the goal of the job.".into());
    }
    let secrets = mcp::vault_secrets(state);
    let clean = |l: &[String]| -> Vec<String> {
        l.iter()
            .map(|i| redact::gate(i, &secrets).unwrap_or_else(|_| redact::MARK.to_string()))
            .collect()
    };
    let conn = state.db.lock().map_err(db_err)?;
    let goal = redact::gate(a.goal.trim(), &secrets).unwrap_or_default();
    // Another goal is another job; one that ended is not carried on either.
    let was = get(&conn, project_id)
        .filter(|j| !j.done && j.goal == redact::cut(&goal, LONGEST))
        .unwrap_or_default();
    let mut j = Job {
        goal: redact::cut(&goal, LONGEST),
        completed: joined(&was.completed, &clean(&a.completed)),
        in_progress: joined(&[], &clean(&a.in_progress)),
        next: joined(&[], &clean(&a.next)),
        constraints: joined(&was.constraints, &clean(&a.constraints)),
        decisions: joined(&was.decisions, &clean(&a.decisions)),
        done: a.job_done,
        updated_ms: mcp::now_ms(),
        ..was
    };
    if a.part_done && !a.job_done {
        j.part += 1;
        // The call itself is the last message kept so far; its result and
        // the summary after it are sent with the next question all the same
        // where the turn is carried on.
        j.after_message = last_message(&conn, project_id);
    }
    put(&conn, project_id, &j).map_err(db_err)?;
    Ok(if a.job_done {
        "Kept. The job is marked done: give the engineer the final report.".into()
    } else if a.part_done {
        format!("Kept, and part {} is closed. Now verify it: say in a few lines what was done, what proved each step and what comes next, then end your turn. The engineer reviews it and says to go on; the next part starts from this state, not from the conversation.", j.part)
    } else {
        "Kept.".into()
    })
}

/// An approved plan's own account of itself, in place of the model's.
pub fn from_plan(conn: &Connection, p: &Plan, now_ms: i64) {
    use crate::plan::model::StepStatus as S;
    let of = |want: &[S]| -> Vec<String> {
        p.steps
            .iter()
            .enumerate()
            .filter(|(_, s)| want.contains(&s.status))
            .map(|(n, s)| format!("{}. {}: {}", n + 1, s.step.device, s.step.title.trim()))
            .collect()
    };
    let was = get(conn, &p.project_id).unwrap_or_default();
    let goal = format!("{} ({})", p.title, p.id);
    let same = was.goal == goal;
    let part = p
        .steps
        .iter()
        .find(|s| s.status != S::Done)
        .map_or(p.steps.last().map_or(0, |s| s.part_no + 1), |s| s.part_no);
    let review = p.status == PlanStatus::Review;
    let mut in_progress = of(&[S::Running]);
    in_progress.extend(
        p.steps
            .iter()
            .enumerate()
            .filter(|(_, s)| s.status == S::Failed)
            .map(|(n, s)| format!("step {} failed: {}", n + 1, s.message)),
    );
    let j = Job {
        goal,
        completed: of(&[S::Done]),
        in_progress,
        next: of(&[S::Pending]),
        constraints: p.constraints.clone(),
        decisions: p.decisions.clone(),
        done: matches!(
            p.status,
            PlanStatus::Done | PlanStatus::Interrupted | PlanStatus::TakenBack
        ),
        part: part as u32,
        after_message: if review {
            last_message(conn, &p.project_id)
        } else if same {
            was.after_message
        } else {
            0
        },
        updated_ms: now_ms,
    };
    let _ = put(conn, &p.project_id, &j);
}

/// Where the open project's job stands, for the chat panel.
#[tauri::command(async)]
pub fn job_state_get(state: State<'_, AppState>) -> Result<Option<Job>, String> {
    let Some(p) = open_project(&state) else {
        return Ok(None);
    };
    let conn = state.db.lock().map_err(db_err)?;
    Ok(get(&conn, &p))
}

/// Closes the job by hand: nothing of it goes with the next question.
#[tauri::command(async)]
pub fn job_state_clear(state: State<'_, AppState>) -> Result<(), String> {
    let p = open_project(&state).ok_or("No project is open.")?;
    let conn = state.db.lock().map_err(db_err)?;
    clear(&conn, &p).map_err(db_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state() -> AppState {
        crate::mcp::roundtrip::app_state_as("SW1", true)
    }

    fn kept(s: &AppState) -> Job {
        get(&s.db.lock().unwrap(), "p1").unwrap()
    }

    #[test]
    fn what_was_done_and_decided_stays_when_a_later_update_leaves_it_out() {
        let s = state();
        update(&s, "p1", &json!({ "goal": "Move the site", "completed": ["VLAN 10 made"], "constraints": ["no outage before 22:00"], "decisions": ["keep the old trunk"], "next": ["VLAN 20"] })).unwrap();
        update(&s, "p1", &json!({ "goal": "Move the site", "completed": ["VLAN 20 made"], "in_progress": ["the trunk"] })).unwrap();
        let j = kept(&s);
        assert_eq!(j.completed, ["VLAN 10 made", "VLAN 20 made"]);
        assert_eq!(j.constraints, ["no outage before 22:00"]);
        assert_eq!(j.decisions, ["keep the old trunk"]);
        assert!(j.next.is_empty(), "what is next is as last said");
        let sent = before_question(&s.db.lock().unwrap(), "p1").unwrap();
        assert!(sent.starts_with(HEADING) && sent.contains("VLAN 10 made"));
        // Another goal is another job.
        update(&s, "p1", &json!({ "goal": "Something else" })).unwrap();
        assert!(kept(&s).completed.is_empty());
    }

    #[test]
    fn a_part_that_ends_asks_for_a_review_and_a_job_that_ends_is_sent_no_more() {
        let s = state();
        let said = update(&s, "p1", &json!({ "goal": "g", "part_done": true })).unwrap();
        assert!(said.contains("end your turn"), "{said}");
        assert_eq!(kept(&s).part, 1);
        update(&s, "p1", &json!({ "goal": "g", "job_done": true })).unwrap();
        assert!(before_question(&s.db.lock().unwrap(), "p1").is_none());
    }
}
