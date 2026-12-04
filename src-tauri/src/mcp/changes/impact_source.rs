//! The newest collection run of a project, read for a change: what each
//! device it reached can answer (its capabilities, its role, the commands
//! it answered and the ones it refused), and its rows as
//! [`corelens_impact::Run`], each cited by the command and the time of the
//! reply it was read from.
//!
//! Reads the database only. No device is contacted here.

use std::collections::{BTreeMap, BTreeSet};

use corelens_impact::{Cable, Cite, CitedRow, DeviceRows, Run};
use corelens_topology::identity::name_key;

use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::vault_commands::db_err;

/// One device the run reached.
#[derive(Debug, Clone)]
pub(crate) struct RunDevice {
    /// The name the run knows it by, as its links name it.
    pub name: String,
    /// The address it was collected at.
    pub host: String,
    pub role: Option<String>,
    pub caps: Vec<String>,
    /// Names to expand a `foreach` over, by kind (`vrf` → the VRFs the run
    /// asked in).
    pub contexts: BTreeMap<String, Vec<String>>,
    /// The catalog steps it refused or did not answer, and never answered, by id.
    pub refused: BTreeSet<String>,
}

/// A collection run as a change reads it.
#[derive(Debug, Clone)]
pub(crate) struct Source {
    pub id: String,
    /// When the run finished, by this computer's clock.
    pub finished_ms: i64,
    pub devices: Vec<RunDevice>,
    pub run: Run,
}

impl Source {
    /// The device `label` at `address` names: the run's device of that
    /// name, else the one collected at that address.
    pub fn device(&self, label: &str, address: &str) -> Option<&RunDevice> {
        let key = name_key(label);
        self.devices.iter().find(|d| name_key(&d.name) == key).or_else(|| self.devices.iter().find(|d| d.host == address))
    }
}

/// The project's newest collection run that reached a device and is not
/// still running, or `None` when it has none.
pub(crate) fn newest(state: &AppState, project_id: &str) -> Result<Option<Source>, String> {
    let Some(id) = crate::collection::newest_run(state, project_id)? else { return Ok(None) };
    let conn = state.db.lock().map_err(db_err)?;
    load(&conn, &id).map(Some).map_err(db_err)
}

/// Run `run_id` as a change reads it.
pub(crate) fn load(conn: &rusqlite::Connection, run_id: &str) -> rusqlite::Result<Source> {
    let finished_ms = cdb::list_runs(conn, &cdb::run_project(conn, run_id)?.unwrap_or_default())?.into_iter().find(|r| r.id == run_id).and_then(|r| r.finished_ms.or(Some(r.started_ms))).unwrap_or(0);
    let input = cdb::topology_input(conn, run_id)?;
    let times = cdb::run_times(conn, run_id)?;
    let graph = corelens_topology::build(&input);
    let name_of = |device_id: &str| graph.nodes.iter().find(|n| n.device_ids.iter().any(|d| d == device_id)).map(|n| n.name.clone()).unwrap_or_else(|| device_id.to_string());
    let summaries = cdb::list_devices(conn, run_id)?;
    let mut devices = Vec::new();
    let mut rows = Vec::new();
    for d in &input {
        let name = name_of(&d.device_id);
        let summary = summaries.iter().find(|s| s.device_id == d.device_id);
        let log = cdb::list_log(conn, run_id, Some(&d.device_id))?;
        let mut contexts: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if let Some(s) = summary {
            if let Some(kind) = &s.context_kind {
                contexts.insert(kind.clone(), s.contexts.clone());
            }
        }
        for e in &log {
            if let (Some(kind), Some(name)) = (&e.context_kind, &e.context_name) {
                let names = contexts.entry(kind.clone()).or_default();
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
        let answered: BTreeSet<String> = log.iter().filter(|e| e.status == "ok").map(|e| e.step_id.clone()).collect();
        let refused: BTreeSet<String> = log.iter().filter(|e| e.status != "ok" && !answered.contains(&e.step_id)).map(|e| e.step_id.clone()).collect();
        let feeds: BTreeSet<String> = crate::mcp::changes::verify::catalog_of_os(d.os.as_deref()).map(|c| c.commands.iter().flat_map(|c| c.feeds.iter().cloned()).collect()).unwrap_or_default();
        let mut tables: BTreeMap<String, Vec<CitedRow>> = BTreeMap::new();
        for (table, list) in &d.tables {
            for row in list {
                let at = times.get(&(d.device_id.clone(), cdb::reply_of(row)));
                let cite = Cite { device: name.clone(), command: at.map(|a| a.cmd.clone()).unwrap_or_else(|| row.command.clone()), ran_at: at.map(|a| a.at).or(row.at).unwrap_or(0) };
                tables.entry(table.clone()).or_default().push(CitedRow { row: row.clone(), cite });
            }
        }
        rows.push(DeviceRows { name: name.clone(), os: d.os.clone(), feeds, tables });
        devices.push(RunDevice {
            name,
            host: d.host.clone(),
            role: summary.and_then(|s| s.role.clone()).or_else(|| d.role.clone()),
            caps: summary.map(|s| s.caps.clone()).unwrap_or_default(),
            contexts,
            refused,
        });
    }
    let kind = |k: corelens_topology::LinkKind| serde_json::to_value(k).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    let node = |id: &str| graph.node(id).map(|n| n.name.clone()).unwrap_or_else(|| id.to_string());
    let links = graph.links.iter().map(|l| Cable { a_dev: node(&l.a.node), a_if: l.a.port.clone(), b_dev: node(&l.b.node), b_if: l.b.port.clone(), kind: kind(l.kind) }).collect();
    Ok(Source { id: run_id.to_string(), finished_ms, devices, run: Run { id: run_id.to_string(), devices: rows, links } })
}
