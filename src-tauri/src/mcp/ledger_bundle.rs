//! One workspace's ledger in one file: the chain of every project in the
//! workspace, whole, and the application's chain with the content of only
//! the records that name the workspace or one of its projects, or that
//! checking the chains needs (a signing key made or destroyed, a pruning's
//! anchor, an erasure, a checkpoint owed).
//!
//! **What is left out, and how it still verifies.** Every record of the
//! application's chain is in the file with its number, time, kind, actor
//! and hashes, so the chain links from its first record to the checkpoints
//! that sign it; a record that names no project of this workspace comes
//! without its content (`withheld`), which its hash stands for. A record
//! that names another workspace or another workspace's project, such as a
//! project's record from before it was moved here, or a switch turned while
//! another workspace was open, comes with that name replaced
//! (`redactedBody`), and the header signs a SHA-256 of what is shown,
//! since that can no longer be checked against the chain. The header lists
//! both, per chain, and is signed with the checkpoints' key, so a body
//! left out, or a redacted one changed, after the export is named.
//!
//! **What it holds.** Output read from devices is in the projects' records,
//! and the header says so, so the file is kept as their configurations
//! are. Names of other workspaces and of their projects, and their ids, are
//! replaced wherever they appear in a body shown; a name that is also one
//! of this workspace's is left, since the two cannot be told apart.

use rusqlite::Connection;
use serde_json::{json, Value};

use ed25519_dalek::SigningKey;

use super::ledger::{self, APP_CHAIN};
use super::ledger_file::{self, Shown, SHAPED_VERSION};
use super::ledger_sign;
use crate::commands::AppState;

/// What another workspace's name or id is replaced with.
pub const ANOTHER_WORKSPACE: &str = "[another workspace]";

/// What another workspace's project's name or id is replaced with.
pub const ANOTHER_PROJECT: &str = "[another project]";

/// What the header says about the device output the file holds.
pub const DEVICE_OUTPUT: &str = "This export holds output read from devices, such as commands and the replies to them, as the ledger recorded them with secrets removed. Keep it as you keep the devices' configurations.";

/// What the header says was left out or replaced.
pub const REDACTION: &str = "Records of the application's chain that name no project of this workspace are in this file without their content, their hashes kept. Where a record names another workspace or another workspace's project, that name is replaced, and the header signs what is shown.";

/// The kinds of the application's chain whose content checking the chains
/// needs, which are therefore always shown.
const NEEDED: [&str; 5] = [
    ledger_sign::KEY_KIND,
    ledger_sign::KEY_DESTROYED_KIND,
    ledger_sign::OWED_KIND,
    ledger::PRUNED_KIND,
    ledger::ERASED_KIND,
];

/// One workspace, its projects, and what names anything else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub id: String,
    pub name: String,
    /// Its projects, `(id, name)`, by name.
    pub projects: Vec<(String, String)>,
    /// Ids that name this workspace or one of its projects.
    own_ids: Vec<String>,
    /// Every name and id of this workspace and its projects, which are
    /// never replaced.
    own: Vec<String>,
    /// Names and ids of other workspaces and their projects, each with
    /// what it is replaced by, the longest first.
    foreign: Vec<(String, &'static str)>,
}

impl Scope {
    /// The chains of the workspace's projects, by project name, then the
    /// application's.
    pub fn chains(&self) -> Vec<String> {
        self.projects
            .iter()
            .map(|(id, _)| ledger::project_chain(id))
            .chain([APP_CHAIN.to_string()])
            .collect()
    }
}

/// Reads a workspace and everything else that has a name. An error says
/// the workspace does not exist.
pub fn scope(conn: &Connection, workspace_id: &str) -> Result<Scope, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let mut q = conn
        .prepare("SELECT id, name FROM workspaces")
        .map_err(err)?;
    let workspaces: Vec<(String, String)> = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)?;
    let name = workspaces
        .iter()
        .find(|(id, _)| id == workspace_id)
        .map(|(_, n)| n.clone())
        .ok_or("That workspace no longer exists.")?;
    let mut q = conn
        .prepare("SELECT id, name, workspace_id FROM projects")
        .map_err(err)?;
    let projects: Vec<(String, String, String)> = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)?;
    let mut mine: Vec<(String, String)> = projects
        .iter()
        .filter(|(_, _, w)| w == workspace_id)
        .map(|(id, n, _)| (id.clone(), n.clone()))
        .collect();
    mine.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    let own_ids: Vec<String> = std::iter::once(workspace_id.to_string())
        .chain(mine.iter().map(|(id, _)| id.clone()))
        .collect();
    let own: Vec<String> = own_ids
        .iter()
        .cloned()
        .chain([name.clone()])
        .chain(mine.iter().map(|(_, n)| n.clone()))
        .filter(|t| !t.trim().is_empty())
        .collect();
    let is_own = |t: &str| own.iter().any(|o| o.eq_ignore_ascii_case(t));
    let mut foreign: Vec<(String, &'static str)> = Vec::new();
    for (id, n) in workspaces.iter().filter(|(id, _)| id != workspace_id) {
        foreign.push((id.clone(), ANOTHER_WORKSPACE));
        foreign.push((n.clone(), ANOTHER_WORKSPACE));
    }
    for (id, n, _) in projects.iter().filter(|(_, _, w)| w != workspace_id) {
        foreign.push((id.clone(), ANOTHER_PROJECT));
        foreign.push((n.clone(), ANOTHER_PROJECT));
    }
    foreign.retain(|(t, _)| !t.trim().is_empty() && !is_own(t));
    foreign.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    foreign.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    Ok(Scope {
        id: workspace_id.to_string(),
        name,
        projects: mine,
        own_ids,
        own,
        foreign,
    })
}

/// A character that continues a name or an id, so a match must not have
/// one on either side.
fn continues(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// Where `needle` stands on its own in `text`, ignoring ASCII case, as
/// byte ranges that do not overlap.
fn found(text: &str, needle: &str) -> Vec<(usize, usize)> {
    found_between(text, needle, continues)
}

/// [`found`], with what continues a name given.
fn found_between(text: &str, needle: &str, continues: fn(char) -> bool) -> Vec<(usize, usize)> {
    let (h, n) = (text.as_bytes(), needle.as_bytes());
    let mut out = Vec::new();
    if n.is_empty() || n.len() > h.len() {
        return out;
    }
    let mut i = 0;
    while i + n.len() <= h.len() {
        let j = i + n.len();
        let fits = text.is_char_boundary(i)
            && text.is_char_boundary(j)
            && h[i..j].eq_ignore_ascii_case(n)
            && text[..i].chars().next_back().is_none_or(|c| !continues(c))
            && text[j..].chars().next().is_none_or(|c| !continues(c));
        if fits {
            out.push((i, j));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// `text` with every foreign name and id replaced, never inside one of
/// this workspace's own; `None` when nothing was.
fn redact_text(text: &str, scope: &Scope) -> Option<String> {
    let kept: Vec<(usize, usize)> = scope.own.iter().flat_map(|o| found(text, o)).collect();
    let overlaps = |a: (usize, usize), b: &(usize, usize)| a.0 < b.1 && b.0 < a.1;
    let mut cuts: Vec<(usize, usize, &str)> = Vec::new();
    for (token, mark) in &scope.foreign {
        // A name is often the first part of a longer one, a host's or a
        // ticket's. One of this workspace's own is left whole only where the
        // other lies inside it.
        // A name of two or three characters is too like any other word part
        // for that.
        let ends: fn(char) -> bool = if token.chars().count() > 3 {
            char::is_alphanumeric
        } else {
            continues
        };
        for span in found_between(text, token, ends) {
            if !kept.iter().any(|k| k.0 <= span.0 && span.1 <= k.1)
                && !cuts.iter().any(|c| overlaps(span, &(c.0, c.1)))
            {
                cuts.push((span.0, span.1, mark));
            }
        }
    }
    if cuts.is_empty() {
        return None;
    }
    cuts.sort_by_key(|c| c.0);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (from, to, mark) in cuts {
        out.push_str(&text[at..from]);
        out.push_str(mark);
        at = to;
    }
    out.push_str(&text[at..]);
    Some(out)
}

/// A body with every foreign name replaced, keys included; `None` when
/// nothing was.
fn redact(value: &Value, scope: &Scope) -> Option<Value> {
    fn walk(v: &Value, scope: &Scope, changed: &mut bool) -> Value {
        let text = |s: &str, changed: &mut bool| match redact_text(s, scope) {
            Some(r) => {
                *changed = true;
                r
            }
            None => s.to_string(),
        };
        match v {
            Value::String(s) => Value::String(text(s, changed)),
            Value::Array(a) => Value::Array(a.iter().map(|x| walk(x, scope, changed)).collect()),
            Value::Object(m) => Value::Object(
                m.iter()
                    .map(|(k, x)| (text(k, changed), walk(x, scope, changed)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
    let mut changed = false;
    let out = walk(value, scope, &mut changed);
    changed.then_some(out)
}

/// Whether a body names this workspace or one of its projects by id.
fn names_this(value: &Value, scope: &Scope) -> bool {
    let text = ledger::canonical(value);
    scope.own_ids.iter().any(|id| !found(&text, id).is_empty())
}

/// How a record of `chain` is shown in this workspace's export.
pub(super) fn shown(scope: &Scope, chain: &str, kind_of: &str, body: Option<&Value>) -> Shown {
    let Some(body) = body else {
        // Content that does not read as JSON is shown only where it is
        // this workspace's; on the application's chain nothing says whose.
        return if chain == APP_CHAIN {
            Shown::Withheld
        } else {
            Shown::Whole
        };
    };
    if chain == APP_CHAIN && !NEEDED.contains(&kind_of) && !names_this(body, scope) {
        return Shown::Withheld;
    }
    match redact(body, scope) {
        Some(r) => Shown::Redacted(r),
        None => Shown::Whole,
    }
}

/// The workspace's ledger as JSON lines, its header signed with `key`, or
/// saying why it is not.
pub fn export(
    conn: &Connection,
    scope: &Scope,
    at_ms: i64,
    key: Result<&SigningKey, String>,
    standing: &ledger_sign::Standing,
) -> rusqlite::Result<String> {
    let chains = scope.chains();
    let extra = json!({
        "version": SHAPED_VERSION,
        "scope": "workspace",
        "workspace": { "id": scope.id, "name": scope.name },
        "projects": scope.projects.iter().map(|(id, name)| json!({ "id": id, "name": name, "chain": ledger::project_chain(id) })).collect::<Vec<_>>(),
        "containsDeviceOutput": true,
        "deviceOutput": DEVICE_OUTPUT,
        "redaction": REDACTION,
    });
    ledger_file::export_shaped(
        conn,
        &chains,
        at_ms,
        key,
        extra,
        &|chain, _, kind, body| shown(scope, chain, kind, body),
        standing,
    )
}

/// One project's ledger with the application's, for handing over as the
/// project's record: of the application's chain, only what names the
/// project's own workspace is shown, as in a workspace's export. Takes the
/// vault and then the database, neither held by the caller.
pub fn export_project_signed(
    state: &AppState,
    project_id: &str,
    at_ms: i64,
) -> Result<String, String> {
    let chains = [ledger::project_chain(project_id), APP_CHAIN.to_string()];
    for chain in &chains {
        ledger_sign::checkpoint_logged(state, chain, "export");
    }
    let key = ledger_sign::signing_key(state);
    let standing = ledger_sign::standing(state);
    let conn = state
        .db
        .lock()
        .map_err(|_| "the database could not be read".to_string())?;
    let workspace: String = conn
        .query_row(
            "SELECT workspace_id FROM projects WHERE id = ?1",
            [project_id],
            |r| r.get(0),
        )
        .map_err(|_| "That project no longer exists.".to_string())?;
    let scope = scope(&conn, &workspace)?;
    let extra = json!({
        "version": SHAPED_VERSION,
        "scope": "project",
        "containsDeviceOutput": true,
        "deviceOutput": DEVICE_OUTPUT,
        "redaction": REDACTION,
    });
    ledger_file::export_shaped(
        &conn,
        &chains,
        at_ms,
        key.as_ref().map_err(|e| e.because()),
        extra,
        &|chain, _, kind, body| shown(&scope, chain, kind, body),
        &standing,
    )
    .map_err(|e| e.to_string())
}

/// [`export`] of a workspace by its id, each chain signed first where it
/// can be. Takes the vault and then the database, neither held by the
/// caller.
pub fn export_signed(state: &AppState, workspace_id: &str, at_ms: i64) -> Result<String, String> {
    let chains = {
        let conn = state
            .db
            .lock()
            .map_err(|_| "the database could not be read".to_string())?;
        scope(&conn, workspace_id)?.chains()
    };
    for chain in &chains {
        ledger_sign::checkpoint_logged(state, chain, "export");
    }
    let key = ledger_sign::signing_key(state);
    let standing = ledger_sign::standing(state);
    let conn = state
        .db
        .lock()
        .map_err(|_| "the database could not be read".to_string())?;
    // Read again under the same lock as the export: a project moved in the
    // meantime is in exactly one workspace's file.
    let scope = scope(&conn, workspace_id)?;
    export(
        &conn,
        &scope,
        at_ms,
        key.as_ref().map_err(|e| e.because()),
        &standing,
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
