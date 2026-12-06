//! The ledger as the Audit page lists it, at three scopes: the
//! application's chain, one project's chain, or a workspace, which is its
//! projects' chains and the application's records that name them, shown as
//! a workspace's export shows them ([`super::ledger_bundle`]): another
//! workspace's records are left out and another workspace's names
//! replaced. Records are filtered by kind, by device and by time, newest
//! first, and can be saved as CSV. Bodies were through the gate before they
//! were kept; nothing is added here that the ledger does not hold.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::Value;

use super::ledger::{self, APP_CHAIN};
use super::ledger_bundle;
use super::ledger_file::Shown;

/// Which records are listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    App,
    Workspace(String),
    Project(String),
}

impl Scope {
    /// The scope the page names, `app`, `workspace` or `project`, with its
    /// id, or the open project's (or its workspace) where none is given.
    pub fn named(
        kind: &str,
        id: Option<String>,
        open_project: Option<String>,
        open_workspace: Option<String>,
    ) -> Result<Scope, String> {
        let id = id.filter(|s| !s.trim().is_empty());
        match kind {
            "app" => Ok(Scope::App),
            "workspace" => id
                .or(open_workspace)
                .map(Scope::Workspace)
                .ok_or_else(|| "Choose the workspace whose records you want.".into()),
            "project" => id
                .or(open_project)
                .map(Scope::Project)
                .ok_or_else(|| "Open the project whose records you want first.".into()),
            other => Err(format!(
                "The scope is app, workspace or project, not {other:?}."
            )),
        }
    }
}

/// What is narrowed to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// One kind, exactly; or a family of kinds, given with a trailing dot
    /// (`change.`).
    pub kind: Option<String>,
    /// Part of a device's name or address, in any case.
    pub device: Option<String>,
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
}

/// One record as listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub chain: String,
    /// The project the chain is of, with its name; none on the
    /// application's chain.
    pub project_id: Option<String>,
    pub project: Option<String>,
    pub seq: i64,
    pub at_ms: i64,
    pub kind: String,
    pub actor: String,
    /// The devices and addresses the record names.
    pub devices: Vec<String>,
    /// The content as kept; null where it was erased or does not read as
    /// JSON.
    pub body: Value,
    /// Why the content was erased.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub erased: Option<String>,
    /// Another workspace's name was replaced in what is shown.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub redacted: bool,
}

/// The records of a scope that match a filter.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// Newest first, at most the limit asked for.
    pub records: Vec<Row>,
    /// How many match, the limit aside.
    pub matching: usize,
    /// How many the scope holds, whatever the filter.
    pub total: usize,
    /// Every kind and every device in the scope, for the filters.
    pub kinds: Vec<String>,
    pub devices: Vec<String>,
}

/// Keys whose values name a device or an address.
const DEVICE_KEYS: [&str; 6] = ["device", "devices", "target", "targets", "address", "host"];

/// Every device and address a body names, in order, once each.
fn devices_in(body: &Value) -> Vec<String> {
    fn walk(v: &Value, under_key: bool, out: &mut Vec<String>) {
        match v {
            Value::String(s) if under_key && !s.trim().is_empty() => {
                if !out.contains(s) {
                    out.push(s.clone());
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, under_key, out)),
            Value::Object(m) => m
                .iter()
                .for_each(|(k, x)| walk(x, DEVICE_KEYS.contains(&k.as_str()), out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(body, false, &mut out);
    out
}

/// Every record of a scope, oldest first, as the page may see it.
pub fn rows(conn: &Connection, scope: &Scope) -> Result<Vec<Row>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let names: HashMap<String, String> = {
        let mut q = conn.prepare("SELECT id, name FROM projects").map_err(err)?;
        let rows = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)?
    };
    let bundle = match scope {
        Scope::Workspace(id) => Some(ledger_bundle::scope(conn, id)?),
        _ => None,
    };
    let chains: Vec<String> = match (scope, &bundle) {
        (Scope::App, _) => vec![APP_CHAIN.to_string()],
        (Scope::Project(id), _) => {
            if !names.contains_key(id) {
                return Err("That project no longer exists.".into());
            }
            vec![ledger::project_chain(id)]
        }
        (Scope::Workspace(_), Some(b)) => b.chains(),
        (Scope::Workspace(_), None) => unreachable!("a workspace's scope is read above"),
    };
    let mut out = Vec::new();
    let mut q = conn
        .prepare(
            "SELECT l.seq, l.at_ms, l.kind, l.actor, b.body, b.erased
             FROM ledger l LEFT JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq
             WHERE l.chain = ?1 ORDER BY l.seq",
        )
        .map_err(err)?;
    for chain in &chains {
        let project_id = chain.strip_prefix("project:").map(str::to_string);
        let project = project_id.as_ref().and_then(|p| names.get(p)).cloned();
        let mut rows = q.query(params![chain]).map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            let seq: i64 = r.get(0).map_err(err)?;
            let kind: String = r.get(2).map_err(err)?;
            let text: Option<String> = r.get(4).map_err(err)?;
            let erased: Option<String> = r.get(5).map_err(err)?;
            let parsed = if erased.is_some() {
                None
            } else {
                text.as_deref()
                    .and_then(|t| serde_json::from_str::<Value>(t).ok())
            };
            let (body, redacted) = match &bundle {
                Some(b) if erased.is_none() => {
                    match ledger_bundle::shown(b, chain, &kind, parsed.as_ref()) {
                        Shown::Withheld => continue,
                        Shown::Redacted(v) => (v, true),
                        Shown::Whole => (parsed.unwrap_or(Value::Null), false),
                    }
                }
                _ => (parsed.unwrap_or(Value::Null), false),
            };
            out.push(Row {
                chain: chain.clone(),
                project_id: project_id.clone(),
                project: project.clone(),
                seq,
                at_ms: r.get(1).map_err(err)?,
                kind,
                actor: r.get(3).map_err(err)?,
                devices: devices_in(&body),
                body,
                erased,
                redacted,
            });
        }
    }
    Ok(out)
}

/// Whether a row passes the filter.
fn matches(row: &Row, f: &Filter) -> bool {
    let kind = f.kind.as_deref().map(str::trim).filter(|k| !k.is_empty());
    let kind_ok = match kind {
        None => true,
        Some(k) if k.ends_with('.') => row.kind.starts_with(k),
        Some(k) => row.kind == k,
    };
    let device = f
        .device
        .as_deref()
        .map(|d| d.trim().to_lowercase())
        .filter(|d| !d.is_empty());
    let device_ok =
        device.is_none_or(|d| row.devices.iter().any(|x| x.to_lowercase().contains(&d)));
    kind_ok
        && device_ok
        && f.from_ms.is_none_or(|t| row.at_ms >= t)
        && f.to_ms.is_none_or(|t| row.at_ms <= t)
}

/// The records of a scope matching `filter`, newest first, at most
/// `limit` of them.
pub fn list(
    conn: &Connection,
    scope: &Scope,
    filter: &Filter,
    limit: usize,
) -> Result<Listing, String> {
    let all = rows(conn, scope)?;
    let kinds: BTreeSet<String> = all.iter().map(|r| r.kind.clone()).collect();
    let devices: BTreeSet<String> = all.iter().flat_map(|r| r.devices.iter().cloned()).collect();
    let total = all.len();
    let mut found: Vec<Row> = all.into_iter().filter(|r| matches(r, filter)).collect();
    found.sort_by(|a, b| {
        b.at_ms
            .cmp(&a.at_ms)
            .then_with(|| b.chain.cmp(&a.chain))
            .then_with(|| b.seq.cmp(&a.seq))
    });
    let matching = found.len();
    found.truncate(limit);
    Ok(Listing {
        records: found,
        matching,
        total,
        kinds: kinds.into_iter().collect(),
        devices: devices.into_iter().take(1000).collect(),
    })
}

/// The records of a scope matching `filter`, oldest first, as CSV with a
/// header row: when, the chain and its project, the record's number, kind,
/// who acted, the devices it names, whether its content was erased or
/// redacted, and the content as JSON.
pub fn csv(conn: &Connection, scope: &Scope, filter: &Filter) -> Result<String, String> {
    let mut found: Vec<Row> = rows(conn, scope)?
        .into_iter()
        .filter(|r| matches(r, filter))
        .collect();
    found.sort_by(|a, b| {
        a.at_ms
            .cmp(&b.at_ms)
            .then_with(|| a.chain.cmp(&b.chain))
            .then_with(|| a.seq.cmp(&b.seq))
    });
    let mut table: Vec<Vec<String>> = vec![[
        "time", "at_ms", "chain", "project", "seq", "kind", "actor", "devices", "erased",
        "redacted", "body",
    ]
    .iter()
    .map(|c| c.to_string())
    .collect()];
    for r in found {
        table.push(vec![
            crate::tabular::iso_utc(r.at_ms),
            r.at_ms.to_string(),
            r.chain,
            r.project.unwrap_or_default(),
            r.seq.to_string(),
            r.kind,
            r.actor,
            r.devices.join("; "),
            r.erased.unwrap_or_default(),
            if r.redacted {
                "yes".into()
            } else {
                String::new()
            },
            if r.body.is_null() {
                String::new()
            } else {
                ledger::canonical(&r.body)
            },
        ]);
    }
    Ok(crate::tabular::to_csv(&table))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::commands::AppState;
    use crate::mcp::redact::Secrets;

    fn project(conn: &Connection, id: &str, name: &str, workspace: &str) {
        let package: crate::db::ProjectPackage = serde_json::from_value(json!({
            "meta": { "id": id, "name": name, "customer": "", "site": "", "created_at": 1, "updated_at": 1 },
            "document_version": 1,
            "document": { "nodes": [], "edges": [] }
        }))
        .unwrap();
        crate::db::upsert_project(conn, &package).unwrap();
        crate::workspaces::move_project(conn, id, workspace).unwrap();
    }

    /// Workspace A holds p1 and p2, B holds p3. Invented names only.
    fn rig() -> (AppState, String, String) {
        let state = crate::mcp::roundtrip::app_state();
        let (a, b) = {
            let conn = state.db.lock().unwrap();
            let a = crate::workspaces::create(&conn, "Example Corp A")
                .unwrap()
                .id;
            let b = crate::workspaces::create(&conn, "Example Corp B")
                .unwrap()
                .id;
            crate::workspaces::move_project(&conn, "p1", &a).unwrap();
            project(&conn, "p2", "Branch refresh", &a);
            project(&conn, "p3", "Wireless survey", &b);
            (a, b)
        };
        let note = |p: Option<&str>, kind: &str, body: Value| {
            ledger::note(&state, &Secrets::default(), p, kind, "test", body).unwrap();
        };
        note(
            Some("p1"),
            "tool.call",
            json!({ "device": "SW-EXAMPLE-1", "command": "show version" }),
        );
        note(
            Some("p1"),
            "change.proposed",
            json!({ "targets": [{ "device": "SW-EXAMPLE-2", "address": "192.0.2.2" }] }),
        );
        note(
            Some("p1"),
            "local_only",
            json!({ "workspace": b, "note": "moved from Example Corp B" }),
        );
        note(
            Some("p2"),
            "tool.call",
            json!({ "device": "RTR-EXAMPLE-1", "command": "=cmd|' /C calc'!A0" }),
        );
        note(Some("p3"), "tool.call", json!({ "device": "SW-OTHER-1" }));
        note(None, "local_only", json!({ "workspace": a, "on": true }));
        note(None, "local_only", json!({ "workspace": b, "on": true }));
        (state, a, b)
    }

    fn kinds(l: &Listing) -> Vec<(String, i64)> {
        l.records.iter().map(|r| (r.chain.clone(), r.seq)).collect()
    }

    #[test]
    fn a_workspace_lists_its_projects_and_the_applications_records_that_name_it_and_nothing_of_another(
    ) {
        let (state, a, b) = rig();
        let conn = state.db.lock().unwrap();
        let l = list(&conn, &Scope::Workspace(a.clone()), &Filter::default(), 500).unwrap();
        let text = serde_json::to_string(&l).unwrap();
        for absent in [
            "SW-OTHER-1",
            "Example Corp B",
            b.as_str(),
            "project:p3",
            "Wireless survey",
        ] {
            assert!(!text.contains(absent), "{absent:?} is listed: {text}");
        }
        assert_eq!(l.total, 5, "{:?}", kinds(&l));
        let moved = l
            .records
            .iter()
            .find(|r| r.chain == "project:p1" && r.seq == 3)
            .unwrap();
        assert!(moved.redacted);
        assert_eq!(moved.body["note"], "moved from [another workspace]");
        assert_eq!(moved.project.as_deref(), Some("Example project"));
        assert!(l
            .records
            .iter()
            .any(|r| r.chain == "app" && r.body["workspace"] == json!(a)));
        // Newest first.
        assert!(l.records.windows(2).all(|w| w[0].at_ms >= w[1].at_ms));
        assert_eq!(
            l.devices,
            ["192.0.2.2", "RTR-EXAMPLE-1", "SW-EXAMPLE-1", "SW-EXAMPLE-2"]
        );
    }

    #[test]
    fn records_are_filtered_by_kind_device_and_time() {
        let (state, a, _) = rig();
        let conn = state.db.lock().unwrap();
        let ws = Scope::Workspace(a);
        let by = |f: Filter| list(&conn, &ws, &f, 500).unwrap();
        assert_eq!(
            kinds(&by(Filter {
                kind: Some("tool.call".into()),
                ..Default::default()
            }))
            .len(),
            2
        );
        assert_eq!(
            kinds(&by(Filter {
                kind: Some("change.".into()),
                ..Default::default()
            })),
            [("project:p1".to_string(), 2)]
        );
        assert_eq!(
            kinds(&by(Filter {
                device: Some("sw-example-2".into()),
                ..Default::default()
            })),
            [("project:p1".to_string(), 2)]
        );
        assert_eq!(
            kinds(&by(Filter {
                device: Some("192.0.2".into()),
                ..Default::default()
            })),
            [("project:p1".to_string(), 2)]
        );
        let all = by(Filter::default());
        let newest = all.records[0].at_ms;
        let oldest = all.records.last().unwrap().at_ms;
        assert_eq!(
            by(Filter {
                from_ms: Some(newest + 1),
                ..Default::default()
            })
            .matching,
            0
        );
        assert_eq!(
            by(Filter {
                to_ms: Some(oldest - 1),
                ..Default::default()
            })
            .matching,
            0
        );
        assert_eq!(
            by(Filter {
                from_ms: Some(oldest),
                to_ms: Some(newest),
                ..Default::default()
            })
            .matching,
            all.matching
        );
        // The limit keeps the newest and says how many matched.
        let two = list(&conn, &ws, &Filter::default(), 2).unwrap();
        assert_eq!((two.records.len(), two.matching), (2, 5));
    }

    #[test]
    fn the_application_and_a_project_list_their_own_chain() {
        let (state, a, b) = rig();
        let conn = state.db.lock().unwrap();
        let app = list(&conn, &Scope::App, &Filter::default(), 500).unwrap();
        assert!(app
            .records
            .iter()
            .all(|r| r.chain == "app" && r.project.is_none()));
        assert_eq!(
            app.records
                .iter()
                .filter(|r| r.kind == "local_only")
                .count(),
            2,
            "both switches: the application's own view"
        );
        let p2 = list(&conn, &Scope::Project("p2".into()), &Filter::default(), 500).unwrap();
        assert_eq!(kinds(&p2), [("project:p2".to_string(), 1)]);
        assert!(list(
            &conn,
            &Scope::Project("nope".into()),
            &Filter::default(),
            500
        )
        .is_err());
        assert!(list(
            &conn,
            &Scope::Workspace("nope".into()),
            &Filter::default(),
            500
        )
        .is_err());
        let _ = (a, b);
    }

    #[test]
    fn the_csv_is_oldest_first_with_nothing_of_another_workspace() {
        let (state, a, _) = rig();
        let conn = state.db.lock().unwrap();
        let text = csv(&conn, &Scope::Workspace(a), &Filter::default()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with(
                "time,at_ms,chain,project,seq,kind,actor,devices,erased,redacted,body"
            ),
            "{}",
            lines[0]
        );
        assert!(!text.contains("SW-OTHER-1"));
        assert!(text.contains("[another workspace]"));
        let at = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {text}"))
        };
        assert!(at("SW-EXAMPLE-1") < at("RTR-EXAMPLE-1"), "oldest first");
    }

    #[test]
    fn a_scope_is_named_or_taken_from_what_is_open() {
        assert_eq!(Scope::named("app", None, None, None), Ok(Scope::App));
        assert_eq!(
            Scope::named("project", None, Some("p1".into()), None),
            Ok(Scope::Project("p1".into()))
        );
        assert_eq!(
            Scope::named("workspace", Some("w".into()), None, Some("x".into())),
            Ok(Scope::Workspace("w".into()))
        );
        assert!(Scope::named("workspace", None, None, None).is_err());
        assert!(Scope::named("project", Some(" ".into()), None, None).is_err());
        assert!(Scope::named("everything", None, None, None).is_err());
    }
}
