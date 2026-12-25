//! Two collection runs compared, with where each side of a fact came from.
//!
//! The comparison itself is the topology crate's (`diff::diff`); this adds
//! what an engineer needs to trust it:
//!
//! - each fact change names, on each side, the command whose reply its
//!   table's rows were read from and when that reply arrived. The cite is
//!   to the command, not to the row (`citedTo: "command"`);
//! - a device one run did not visit (an address it left out, with the
//!   reason, or a device it could not collect) is "not visited", never
//!   "lost" or "new", and so is what only that device reported. A run
//!   that was stopped did not visit what it does not have; and one that was
//!   pointed elsewhere says a device is gone only where it read the devices
//!   it was cabled to. A device read in part has lost nothing of a table
//!   that was not read from it;
//! - where one side holds nothing for a device's table, its coverage says
//!   why: the command ran and found none (`noneFound`), or the table was
//!   not collected (`notCollected`) because it failed, was not asked, or no
//!   command feeds it on that platform.
//!
//! What it returns has been through `redact::gate_sections`, one device or
//! one change at a time, so a value that still looks like a secret
//! withholds that part and not the whole comparison.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use corelens_topology::diff::{Change, ColumnChange, Count, FactChange, Side};

use crate::cite::{coverage, AtKind, Coverage};
use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::mcp::redact;

/// One run of the comparison.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunRef {
    pub id: String,
    /// `live` or `import`, as the run was opened.
    pub source: String,
    /// What the times of this run's cites mean.
    pub at_kind: AtKind,
}

/// The command a side of a fact was read from.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommandCite {
    pub run: String,
    pub device_id: String,
    pub command: String,
    /// Its line in the run's command log.
    pub seq: i64,
    /// When the reply arrived by Corelens's clock, or, for an import, when
    /// the files were imported (`atKind` of the run).
    pub at: Option<i64>,
}

/// One fact change, with its sources.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourcedFact {
    pub device: String,
    pub table: String,
    pub key: String,
    /// `new`, `lost` or `changed`, as the comparison found; or, where the
    /// side without the fact holds nothing in that table, `noneFound` (its
    /// command ran and found none) or `notCollected`.
    pub change: String,
    pub columns: Vec<ColumnChange>,
    pub before_cite: Vec<CommandCite>,
    pub after_cite: Vec<CommandCite>,
}

/// A device one run did not visit, which the other run did.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NotVisited {
    pub device: String,
    /// The run that did not visit it.
    pub run: String,
    /// `before` or `after`.
    pub side: String,
    /// The address that run had for it.
    pub address: String,
    pub reason: String,
}

/// Why one side of a device's table holds nothing.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TableCoverage {
    pub device: String,
    pub table: String,
    pub before: Coverage,
    pub after: Coverage,
}

/// Two runs compared, every fact with its sources.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourcedDiff {
    pub before: RunRef,
    pub after: RunRef,
    /// Always `command`: a cite names the command a table's rows came
    /// from, not the row a fact was read from.
    pub cited_to: String,
    /// The comparison's changes; a change about a device is `notVisited`
    /// where the run without it did not visit that device.
    pub changes: Vec<Change>,
    /// New, lost and changed per kind, not counting what was not visited,
    /// counting what was withheld.
    pub counts: Vec<Count>,
    pub facts: Vec<SourcedFact>,
    pub not_visited: Vec<NotVisited>,
    pub coverage: Vec<TableCoverage>,
    /// One line per part withheld because it still looked as if it held a secret.
    pub withheld: Vec<String>,
    /// Every device either run collected, by the name the comparison gives
    /// it, so a name asked about can be told from one that is not there.
    #[serde(skip)]
    pub known: Vec<String>,
}

fn run_ref(conn: &Connection, id: &str) -> Result<Option<(String, RunRef)>, String> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT project_id, source FROM collection_runs WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(row.map(|(project, source)| {
        let at_kind = if source == "import" {
            AtKind::Import
        } else {
            AtKind::Reply
        };
        (
            project,
            RunRef {
                id: id.to_string(),
                source,
                at_kind,
            },
        )
    }))
}

/// The project both runs belong to, or why they cannot be compared.
pub fn same_project(conn: &Connection, before: &str, after: &str) -> Result<String, String> {
    let (bp, _) = run_ref(conn, before.trim())?.ok_or("The earlier run no longer exists.")?;
    let (ap, _) = run_ref(conn, after.trim())?.ok_or("That run no longer exists.")?;
    if bp != ap {
        return Err("Those two runs belong to different projects.".into());
    }
    Ok(ap)
}

/// The commands `device_id`'s rows of `table` in `run` were read from.
fn cites(
    conn: &Connection,
    run: &str,
    device_id: &str,
    table: &str,
) -> Result<Vec<CommandCite>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    if !cdb::TABLES.iter().any(|(t, _)| *t == table) {
        return Ok(Vec::new());
    }
    let seqs: Vec<Option<i64>> = conn
        .prepare(&format!("SELECT DISTINCT command_seq FROM d_{table} WHERE run_id = ?1 AND device_id = ?2 ORDER BY command_seq"))
        .and_then(|mut s| s.query_map(params![run, device_id], |r| r.get(0)).and_then(|rows| rows.collect()))
        .map_err(err)?;
    let log = cdb::list_log(conn, run, Some(device_id)).map_err(err)?;
    let cite = |l: &cdb::LogEntry| CommandCite {
        run: run.into(),
        device_id: device_id.into(),
        command: l.cmd.clone(),
        seq: l.seq,
        at: l.ran_at,
    };
    let mut out: Vec<CommandCite> = seqs
        .iter()
        .flatten()
        .filter_map(|seq| log.iter().find(|l| l.seq == *seq))
        .map(cite)
        .collect();
    if out.is_empty() {
        // Rows written before each kept its log line: the steps that fed
        // the table and were answered.
        out = log
            .iter()
            .filter(|l| l.kind != "probe" && l.status == "ok" && l.feeds.iter().any(|f| f == table))
            .map(cite)
            .collect();
    }
    Ok(out)
}

fn rows_in(devices: &[corelens_topology::DeviceIn], ids: &[String], table: &str) -> usize {
    devices
        .iter()
        .filter(|d| ids.contains(&d.device_id))
        .map(|d| d.rows(table).len())
        .sum()
}

/// A side's coverage of a device's table: its first id that says more
/// than that nothing feeds it.
fn coverage_of(
    conn: &Connection,
    run: &str,
    ids: &[String],
    table: &str,
    catalogs: &[corelens_catalog::Catalog],
) -> Result<Coverage, String> {
    let mut found = Coverage::NotPlanned;
    for id in ids {
        found = coverage(conn, run, id, table, catalogs)?;
        if found != Coverage::NotPlanned {
            break;
        }
    }
    Ok(found)
}

/// Every address a side knows a device by.
fn addresses_of(
    graph: &corelens_topology::Graph,
    devices: &[corelens_topology::DeviceIn],
    ids: &[String],
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for d in devices.iter().filter(|d| ids.contains(&d.device_id)) {
        out.insert(d.host.clone());
    }
    for n in graph
        .nodes
        .iter()
        .filter(|n| n.device_ids.iter().any(|d| ids.contains(d)))
    {
        out.extend(n.mgmt_ip.iter().cloned());
        out.extend(n.addresses.iter().map(|(ip, ..)| ip.clone()));
    }
    out.retain(|a| !a.trim().is_empty());
    out
}

/// What a run did not visit: each address it left out or could not
/// collect, with the reason.
fn unvisited(conn: &Connection, run: &str) -> Result<BTreeMap<String, String>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let mut out: BTreeMap<String, String> = cdb::left_out(conn, run)
        .map_err(err)?
        .not_followed
        .into_iter()
        .map(|n| (n.address, n.reason))
        .collect();
    // The devices the topology leaves out for the same reason: the ones
    // that failed with nothing answered.
    let answered = cdb::answered_devices(conn, run).map_err(err)?;
    for d in cdb::list_devices(conn, run).map_err(err)? {
        if let (Some(failure), false) = (&d.failure, answered.contains(&d.device_id)) {
            out.entry(d.host.clone())
                .or_insert_with(|| format!("it could not be collected: {failure}"));
        }
    }
    Ok(out)
}

fn counts(changes: &[Change]) -> Vec<Count> {
    [
        "device",
        "link",
        "neighbor",
        "routing_neighbor",
        "route",
        "overlay",
    ]
    .into_iter()
    .map(|kind| {
        let of = |c: &str| {
            changes
                .iter()
                .filter(|x| x.kind == kind && x.change == c)
                .count()
        };
        Count {
            kind: kind.into(),
            new: of("new"),
            lost: of("lost"),
            changed: of("changed"),
        }
    })
    .collect()
}

/// One run of a comparison as the database holds it: when it was read,
/// its devices' tables and what it did not visit.
pub(crate) struct RunRead {
    run: String,
    project: String,
    at: RunRef,
    devices: Vec<corelens_topology::DeviceIn>,
    unvisited: BTreeMap<String, String>,
    /// What the run was pointed at, as it was typed.
    seed: String,
    /// It did not run to its end: what it does not have, it may only not
    /// have got to.
    cut: bool,
    /// The devices it did not read to their end, by their id in the run.
    partial: BTreeSet<String>,
}

impl RunRead {
    /// Whether every one of these devices was read to its end, and there
    /// is one.
    fn read_whole(&self, ids: &[String]) -> bool {
        !ids.is_empty() && !ids.iter().any(|d| self.partial.contains(d))
    }

    /// Whether a device was read in part, and `table` is not among what
    /// was read of it.
    fn not_read(&self, ids: &[String], table: &str) -> bool {
        ids.iter().any(|d| self.partial.contains(d)) && rows_in(&self.devices, ids, table) == 0
    }
}

/// A run read, with its graph built from what was read.
pub(crate) struct RunBuilt {
    read: RunRead,
    graph: corelens_topology::Graph,
}

impl RunBuilt {
    fn side(&self) -> Side<'_> {
        Side {
            graph: &self.graph,
            devices: &self.read.devices,
        }
    }
}

/// Two runs' graphs compared, before any of it is cited.
pub(crate) struct Compared {
    ids: BTreeMap<String, (Vec<String>, Vec<String>)>,
    base: corelens_topology::diff::RunDiff,
}

/// Whether a run that ended was stopped or broke off, by the status it was
/// closed with: it holds what it had read by then.
pub(crate) fn cut_short(status: &str) -> bool {
    matches!(status, "cancelled" | "aborted" | "failed")
}

/// What a comparison needs of `run`, read from the database. `gone` is
/// what to say where the run is no longer there.
pub(crate) fn read_run(conn: &Connection, run: &str, gone: &str) -> Result<RunRead, String> {
    let run = run.trim();
    let (project, at) = run_ref(conn, run)?.ok_or(gone)?;
    let (seed, status): (String, String) = conn
        .query_row(
            "SELECT seed, status FROM collection_runs WHERE id = ?1",
            params![run],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    let partial = cdb::list_devices(conn, run)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|d| d.failure.is_some())
        .map(|d| d.device_id)
        .collect();
    Ok(RunRead {
        seed,
        cut: cut_short(&status),
        partial,
        run: run.to_string(),
        project,
        at,
        devices: cdb::topology_input(conn, run).map_err(|e| e.to_string())?,
        unvisited: unvisited(conn, run)?,
    })
}

impl RunRead {
    /// The run's graph, built with the project's own link options, so the
    /// links its settings add or drop are compared as its screens draw
    /// them. Most of the work of a comparison, and it needs no database.
    pub(crate) fn build(self, options: &corelens_topology::BuildOptions) -> RunBuilt {
        let graph = corelens_topology::build_with(&self.devices, options);
        RunBuilt { read: self, graph }
    }
}

/// Two built runs compared. Needs no database either.
pub(crate) fn compare(before: &RunBuilt, after: &RunBuilt) -> Compared {
    Compared {
        ids: corelens_topology::diff::device_ids(&before.side(), &after.side()),
        base: corelens_topology::diff::diff(before.side(), after.side()),
    }
}

/// `before` and `after` compared, with sources, not-visited devices and
/// coverage. Both runs must belong to one project.
///
/// The database is held throughout, so it is asked over a connection of its
/// own (`db::reading`). Something that compares many pairs reads, builds
/// and cites in steps (`read_run`, `RunRead::build`, `compare`, `cited`),
/// and holds the database only for the reading and the citing.
pub fn sourced_diff(
    conn: &Connection,
    before: &str,
    after: &str,
    catalogs: &[corelens_catalog::Catalog],
) -> Result<SourcedDiff, String> {
    let project = same_project(conn, before, after)?;
    let before = read_run(conn, before, "The earlier run no longer exists.")?;
    let after = read_run(conn, after, "That run no longer exists.")?;
    let opts = crate::collection::topology_options(conn, &project);
    let (before, after) = (before.build(&opts), after.build(&opts));
    let compared = compare(&before, &after);
    cited(conn, &before, &after, compared, catalogs)
}

/// Why `missing` devices, which `has` holds and `lacks` does not, are not
/// known to be absent from what `lacks` read: each with the reason. A run
/// that was stopped may not have got to any of them. One that ran to its
/// end speaks for a device through the devices it is cabled to: where one
/// of those was not read to its end, or is itself one that may be there,
/// the device may be. So may one beside devices that could not have named
/// it: a firewall that speaks neither CDP nor LLDP names nobody, and the
/// two ends of a /30 are known to be joined only where both are read. One
/// cabled to nothing is known by being pointed at.
fn may_be_there(
    has: &RunBuilt,
    lacks: &RunBuilt,
    missing: &BTreeSet<String>,
    ids_of: impl Fn(&str) -> (Vec<String>, Vec<String>),
) -> BTreeMap<String, String> {
    if lacks.read.cut {
        return missing
            .iter()
            .map(|d| {
                (
                    d.clone(),
                    "the run was stopped before it reached it".to_string(),
                )
            })
            .collect();
    }
    // Each device of the run that has it, by the name the comparison gives it.
    let named: BTreeMap<&str, &str> = has
        .graph
        .nodes
        .iter()
        .filter(|n| !n.device_ids.is_empty())
        .filter_map(|n| {
            missing
                .iter()
                .find(|m| ids_of(m).0.iter().any(|d| n.device_ids.contains(d)))
                .map(|m| (n.id.as_str(), m.as_str()))
        })
        .collect();
    // What each device is joined to, and whether by a cable: a subnet two
    // devices share says nothing once one of them is not read. A link a
    // person entered is no word of either run's.
    let mut cabled: BTreeMap<&str, BTreeMap<&str, bool>> = BTreeMap::new();
    let cables = has
        .graph
        .links
        .iter()
        .filter(|l| l.kind.is_cable() && l.kind != corelens_topology::LinkKind::Manual)
        .map(|l| (l.a.node.as_str(), l.b.node.as_str(), true));
    let subnets = has
        .graph
        .l3
        .iter()
        .filter(|l| corelens_topology::l3::is_point_to_point(&l.subnet))
        .map(|l| (l.a.as_str(), l.b.as_str(), false));
    for (a, b, cable) in cables.chain(subnets).filter(|(a, b, _)| a != b) {
        for (x, y) in [(a, b), (b, a)] {
            *cabled.entry(x).or_default().entry(y).or_default() |= cable;
        }
    }
    let collected = |id: &str| {
        has.graph
            .node(id)
            .filter(|n| n.kind == corelens_topology::NodeKind::Collected)
    };
    let whole = |id: &str| {
        collected(id).is_some_and(|n| {
            lacks.graph.nodes.iter().any(|x| {
                corelens_topology::identity::name_key(&x.name)
                    == corelens_topology::identity::name_key(&n.name)
                    && lacks.read.read_whole(&x.device_ids)
            })
        })
    };
    // One that names its neighbours, in this run or in the one that has the
    // device: that it names it no more is word of it.
    let names = |id: &str| {
        whole(id)
            && has.graph.node(id).is_some_and(|n| {
                has.graph.names_neighbours(n)
                    || lacks.graph.nodes.iter().any(|x| {
                        corelens_topology::identity::name_key(&x.name)
                            == corelens_topology::identity::name_key(&n.name)
                            && lacks.graph.names_neighbours(x)
                    })
            })
    };
    // Whether such a device stands behind the word that `id` is gone,
    // reached over cables between devices that are all missing.
    let vouched_for = |id: &str| {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut walk = vec![id];
        while let Some(at) = walk.pop() {
            for (x, _) in cabled.get(at).into_iter().flatten().filter(|(_, c)| **c) {
                if !named.contains_key(x) {
                    if names(x) {
                        return true;
                    }
                } else if seen.insert(x) {
                    walk.push(x);
                }
            }
        }
        false
    };
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut walk: Vec<&str> = Vec::new();
    for (id, name) in &named {
        let beside: Vec<&str> = cabled
            .get(id)
            .into_iter()
            .flat_map(|m| m.keys())
            .copied()
            .filter(|x| collected(x).is_some())
            .collect();
        let named_there = lacks.graph.nodes.iter().any(|x| {
            corelens_topology::identity::name_key(&x.name)
                == corelens_topology::identity::name_key(name)
        });
        let why = if named_there {
            Some("another device names it, and the run did not read it")
        } else if beside.is_empty() {
            let hosts = |read: &RunRead, ids: &[String]| -> bool {
                let asked = crate::collection::split_targets(&read.seed);
                has.read
                    .devices
                    .iter()
                    .any(|d| ids.contains(&d.device_id) && asked.contains(&d.host))
            };
            let ids = ids_of(name).0;
            (hosts(&has.read, &ids) && !hosts(&lacks.read, &ids))
                .then_some("it was not among what the run was pointed at")
        } else if beside.iter().any(|x| !named.contains_key(x) && !whole(x)) {
            Some("the devices it is cabled to were not all read")
        } else {
            (!vouched_for(id)).then_some("the devices beside it that were read name no neighbours")
        };
        if let Some(why) = why {
            out.insert(name.to_string(), why.into());
            walk.push(id);
        }
    }
    // What hangs off a device that may be there may be there as well.
    while let Some(id) = walk.pop() {
        for x in cabled.get(id).into_iter().flat_map(|m| m.keys()) {
            if let Some(name) = named.get(x).filter(|n| !out.contains_key(**n)) {
                out.insert(
                    name.to_string(),
                    "the devices it is cabled to were not all read".into(),
                );
                walk.push(x);
            }
        }
    }
    out
}

/// A comparison with where each side of a fact came from, the devices a
/// run did not visit, and why a side holds nothing for a device's table.
pub(crate) fn cited(
    conn: &Connection,
    earlier: &RunBuilt,
    later: &RunBuilt,
    compared: Compared,
    catalogs: &[corelens_catalog::Catalog],
) -> Result<SourcedDiff, String> {
    if earlier.read.project != later.read.project {
        return Err("Those two runs belong to different projects.".into());
    }
    let Compared { ids, base } = compared;
    let (before, after) = (earlier.read.run.as_str(), later.read.run.as_str());
    let (b_ref, a_ref) = (earlier.read.at.clone(), later.read.at.clone());
    let (bi, ai) = (&earlier.read.devices, &later.read.devices);
    let (gb, ga) = (&earlier.graph, &later.graph);

    // Devices one run has and the other did not visit.
    let (b_unvisited, a_unvisited) = (&earlier.read.unvisited, &later.read.unvisited);
    let mut not_visited = Vec::new();
    let mut changes = base.changes;
    let without = |change: &str| -> BTreeSet<String> {
        changes
            .iter()
            .filter(|c| c.kind == "device" && c.change == change)
            .map(|c| c.subject.clone())
            .collect()
    };
    let of = |name: &str| ids.get(name).cloned().unwrap_or_default();
    let maybe_after = may_be_there(earlier, later, &without("lost"), of);
    let maybe_before = may_be_there(later, earlier, &without("new"), |name| {
        let (b, a) = of(name);
        (a, b)
    });
    for c in changes
        .iter_mut()
        .filter(|c| c.kind == "device" && (c.change == "lost" || c.change == "new"))
    {
        let none = (Vec::new(), Vec::new());
        let (bids, aids) = ids.get(&c.subject).unwrap_or(&none);
        let (run, side, known, left, maybe) = if c.change == "lost" {
            (
                after,
                "after",
                addresses_of(gb, bi, bids),
                a_unvisited,
                &maybe_after,
            )
        } else {
            (
                before,
                "before",
                addresses_of(ga, ai, aids),
                b_unvisited,
                &maybe_before,
            )
        };
        let left_out = known
            .iter()
            .find_map(|a| left.get(a).map(|r| (a.clone(), r.clone())));
        // The address the run that has it reached it on.
        let reached = || {
            let (devices, ids) = if side == "after" {
                (bi, bids)
            } else {
                (ai, aids)
            };
            devices
                .iter()
                .find(|d| ids.contains(&d.device_id))
                .map(|d| d.host.clone())
                .unwrap_or_default()
        };
        if let Some((address, reason)) =
            left_out.or_else(|| maybe.get(&c.subject).map(|r| (reached(), r.clone())))
        {
            not_visited.push(NotVisited {
                device: c.subject.clone(),
                run: run.into(),
                side: side.into(),
                address,
                reason,
            });
            c.change = "notVisited".into();
        }
    }
    // What a device not visited reported, or what only it could have
    // reported, is not visited with it: its neighbours, routing
    // neighbours, routes, and the links and overlays it is an end of.
    let unvisited_on = |side: &str| -> BTreeSet<&str> {
        not_visited
            .iter()
            .filter(|n| n.side == side)
            .map(|n| n.device.as_str())
            .collect()
    };
    let (gone_after, gone_before) = (unvisited_on("after"), unvisited_on("before"));
    for c in changes.iter_mut() {
        let on = match c.change.as_str() {
            "lost" => &gone_after,
            "new" => &gone_before,
            _ => continue,
        };
        if c.devices.iter().any(|d| on.contains(d.as_str())) {
            c.change = "notVisited".into();
            continue;
        }
        // Nor is anything lost or new of a table a run did not read from a
        // device it read in part.
        let table = match c.kind.as_str() {
            "neighbor" | "link" => "neighbor",
            "routing_neighbor" | "route" => &c.kind,
            _ => continue,
        };
        let lost = c.change == "lost";
        let unread = c.devices.iter().any(|d| {
            let (bids, aids) = ids.get(d).cloned().unwrap_or_default();
            if lost {
                later.read.not_read(&aids, table)
            } else {
                earlier.read.not_read(&bids, table)
            }
        });
        if unread {
            c.change = "notVisited".into();
        }
    }

    // Each fact with the commands on each side, and why a side is empty.
    let mut cite_cache: BTreeMap<(bool, String, String), Vec<CommandCite>> = BTreeMap::new();
    let mut cover: BTreeMap<(String, String), TableCoverage> = BTreeMap::new();
    let mut facts = Vec::with_capacity(base.facts.len());
    for FactChange {
        device,
        table,
        key,
        change,
        columns,
    } in base.facts
    {
        let none = (Vec::new(), Vec::new());
        let (bids, aids) = ids.get(&device).unwrap_or(&none);
        let (b_rows, a_rows) = (rows_in(bi, bids, &table), rows_in(ai, aids, &table));
        let mut change = change;
        if b_rows == 0 || a_rows == 0 {
            let k = (device.clone(), table.clone());
            if !cover.contains_key(&k) {
                let side = |run: &str, ids: &[String], rows: usize| -> Result<Coverage, String> {
                    if rows > 0 {
                        Ok(Coverage::Collected { rows: rows as i64 })
                    } else {
                        coverage_of(conn, run, ids, &table, catalogs)
                    }
                };
                cover.insert(
                    k.clone(),
                    TableCoverage {
                        device: device.clone(),
                        table: table.clone(),
                        before: side(before, bids, b_rows)?,
                        after: side(after, aids, a_rows)?,
                    },
                );
            }
            let tc = &cover[&k];
            let empty = if change == "lost" && a_rows == 0 {
                Some(&tc.after)
            } else if change == "new" && b_rows == 0 {
                Some(&tc.before)
            } else {
                None
            };
            change = match empty {
                Some(Coverage::RanEmpty { .. }) if change == "lost" => "noneFound".into(),
                // A fact the earlier run's command looked for and did not find is new.
                Some(Coverage::RanEmpty { .. } | Coverage::Collected { .. }) | None => change,
                Some(_) => "notCollected".into(),
            };
        }
        let mut cited = |is_after: bool,
                         run: &str,
                         ids: &[String],
                         rows: usize|
         -> Result<Vec<CommandCite>, String> {
            if rows == 0 {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            for id in ids {
                let k = (is_after, id.clone(), table.clone());
                if !cite_cache.contains_key(&k) {
                    cite_cache.insert(k.clone(), cites(conn, run, id, &table)?);
                }
                out.extend(cite_cache[&k].iter().cloned());
            }
            Ok(out)
        };
        let before_cite = cited(false, before, bids, b_rows)?;
        let after_cite = cited(true, after, aids, a_rows)?;
        facts.push(SourcedFact {
            device,
            table,
            key,
            change,
            columns,
            before_cite,
            after_cite,
        });
    }

    Ok(SourcedDiff {
        before: b_ref,
        after: a_ref,
        cited_to: "command".into(),
        counts: counts(&changes),
        changes,
        facts,
        not_visited,
        coverage: cover.into_values().collect(),
        withheld: Vec::new(),
        known: ids.into_keys().collect(),
    })
}

/// A part's label as it may be shown: cleaned, or `fallback` where it
/// cannot be made safe on its own.
fn safe_label(label: &str, fallback: &str, secrets: &redact::Secrets) -> String {
    match redact::gate_sections(&[("", label)], secrets).pop() {
        Some(s) if !s.withheld => s.text,
        _ => fallback.to_string(),
    }
}

/// Every string of one part made safe together: `Some` with them
/// cleaned, or `None` with the part's withheld line, when any of them
/// still looks as if it holds a secret. The line names the part by its
/// label made safe, or by `fallback`.
fn clean(
    label: &str,
    fallback: &str,
    strings: Vec<&mut String>,
    secrets: &redact::Secrets,
) -> Option<String> {
    let texts: Vec<String> = strings.iter().map(|s| s.to_string()).collect();
    let parts: Vec<(&str, &str)> = texts.iter().map(|t| (label, t.as_str())).collect();
    let out = redact::gate_sections(&parts, secrets);
    if out.iter().any(|s| s.withheld) {
        return Some(format!(
            "withheld: {} held something that looks like a secret",
            safe_label(label, fallback, secrets)
        ));
    }
    for (s, safe) in strings.into_iter().zip(out) {
        if s.as_str() != safe.text {
            *s = safe.text;
        }
    }
    None
}

fn coverage_strings(c: &mut Coverage) -> Vec<&mut String> {
    match c {
        Coverage::Collected { .. } | Coverage::NotPlanned => Vec::new(),
        Coverage::RanEmpty { command, .. } => vec![command],
        Coverage::Failed {
            command,
            status,
            error,
        } => [Some(command), Some(status), error.as_mut()]
            .into_iter()
            .flatten()
            .collect(),
        Coverage::NotRun {
            command,
            status,
            reason,
        } => [command.as_mut(), Some(status), reason.as_mut()]
            .into_iter()
            .flatten()
            .collect(),
    }
}

/// The comparison made safe to hand on: each device's facts and coverage,
/// its name among them, as one part, each change and each device not
/// visited as one part. A part that cannot be made safe is left out and
/// said so in `withheld`; the counts still count it. What is assembled
/// then passes the gate whole, and is refused unless it passes unchanged.
pub fn gated(mut d: SourcedDiff, secrets: &redact::Secrets) -> Result<SourcedDiff, String> {
    let mut withheld = Vec::new();
    let devices: BTreeSet<String> = d
        .facts
        .iter()
        .map(|f| f.device.clone())
        .chain(d.coverage.iter().map(|c| c.device.clone()))
        .collect();
    let mut dropped: BTreeSet<String> = BTreeSet::new();
    for device in devices {
        let mut strings: Vec<&mut String> = Vec::new();
        for f in d.facts.iter_mut().filter(|f| f.device == device) {
            strings.extend([&mut f.device, &mut f.key]);
            for c in &mut f.columns {
                strings.extend([&mut c.column, &mut c.before, &mut c.after]);
            }
            for c in f.before_cite.iter_mut().chain(f.after_cite.iter_mut()) {
                strings.push(&mut c.command);
            }
        }
        for c in d.coverage.iter_mut().filter(|c| c.device == device) {
            strings.push(&mut c.device);
            strings.extend(coverage_strings(&mut c.before));
            strings.extend(coverage_strings(&mut c.after));
        }
        if let Some(line) = clean(&device, "a device", strings, secrets) {
            withheld.push(line);
            dropped.insert(device);
        }
    }
    d.facts.retain(|f| !dropped.contains(&f.device));
    d.coverage.retain(|c| !dropped.contains(&c.device));
    d.changes.retain_mut(|c| {
        match clean(
            &c.subject.clone(),
            "a change",
            vec![&mut c.subject, &mut c.before, &mut c.after],
            secrets,
        ) {
            Some(line) => {
                withheld.push(line);
                false
            }
            None => true,
        }
    });
    d.not_visited.retain_mut(|n| {
        match clean(
            &n.device.clone(),
            "a device not visited",
            vec![&mut n.device, &mut n.address, &mut n.reason],
            secrets,
        ) {
            Some(line) => {
                withheld.push(line);
                false
            }
            None => true,
        }
    });
    d.withheld = withheld;
    let whole = serde_json::to_string(&d).map_err(|e| e.to_string())?;
    match redact::gate(&whole, secrets) {
        Ok(safe) if safe == whole => Ok(d),
        _ => Err("The comparison was withheld: after removing passwords, keys and community strings it still looked as if it held one.".into()),
    }
}

/// Two runs of the open project compared, each fact with the command and
/// time behind each side of it.
#[tauri::command]
pub async fn run_diff(
    app: tauri::AppHandle,
    before: String,
    after: String,
) -> Result<SourcedDiff, String> {
    crate::commands::aside(app, move |app, state| {
        let catalogs = crate::collection::catalogs_in(&crate::collection::catalog_dir(app)?)?;
        // Read before the database is held: it holds the database itself.
        let secrets = crate::mcp::vault_secrets(state);
        let diff = crate::db::reading(&state.db, |conn| {
            let project = same_project(conn, &before, &after)?;
            crate::commands::not_another_project(state, &project)?;
            sourced_diff(conn, &before, &after, catalogs.as_slice())
        })?;
        gated(diff, &secrets)
    })
    .await
}

/// What changed between a run and the one before it, counted.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChangeCounts {
    /// The run this one is compared with: the newest older run that ran to
    /// its end, collected something and was pointed at the same scope;
    /// where there is none, the newest that did the first two.
    pub previous: String,
    /// Whether that run was pointed at the same scope (`same`) or at
    /// another (`other`); absent where one of the two kept none (an import,
    /// a run from before it was kept).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<ScopeMatch>,
    /// New, lost and changed per kind, as `run_diff` counts them.
    pub counts: Vec<Count>,
    /// How many facts changed, by how they changed (`new`, `lost`,
    /// `changed`, `noneFound`, `notCollected`).
    pub facts: BTreeMap<String, usize>,
}

/// How the scopes of two runs compare.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ScopeMatch {
    Same,
    Other,
}

/// One run on the timeline.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineRun {
    pub id: String,
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
    pub status: String,
    /// `live` or `import`.
    pub source: String,
    pub plan_only: bool,
    /// The devices it read anything from.
    pub devices: i64,
    /// The devices read to their end, the ones that failed and the ones
    /// the run was stopped on: every device of the run once.
    pub read: i64,
    pub failed: i64,
    pub stopped: i64,
    /// What the engineer marked it, if anything.
    pub mark: Option<cdb::RunMark>,
    /// Against the run before it that ran to its end and collected
    /// something; none where there is no such run, and for a run that only
    /// planned its commands or found no device.
    pub changes: Option<ChangeCounts>,
    /// Its changes are still to be counted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
}

/// A project's runs, newest first, with their marks and what changed.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub runs: Vec<TimelineRun>,
    /// Runs pinned now, of at most `max_pinned`.
    pub pinned: usize,
    pub max_pinned: usize,
    /// How many of the newest runs keep their replies without a pin.
    pub kept_runs: usize,
}

/// Change counts already worked out, by (previous run, run), each with a
/// hash of the project's link options it was counted under: a changed
/// pattern or hand-entered link counts the pair again and replaces the
/// entry, so the memo holds one entry per pair however often the options
/// change. Only pairs of finished runs are kept: a run still collecting
/// can still change.
#[derive(Default)]
#[allow(clippy::type_complexity)]
pub struct CountsMemo(
    std::sync::Mutex<std::collections::HashMap<(String, String), (u64, ChangeCounts)>>,
);

/// A hash of the link options' JSON, to tell whether a remembered count was
/// made under the options in force now.
fn options_hash(options: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    options.hash(&mut h);
    h.finish()
}

/// Where a run was pointed and how far, written one way, as the page's
/// `scopeKey` (collectAgain.ts) does: the targets, the port, the platform
/// and role given, light commands only, how far neighbours are followed and
/// inside which subnets, the subnets scanned and the kinds of device logged
/// in to. Order, spelling and the login do not count, nor does a platform
/// that has no catalog any more. None for a run that kept no scope.
fn scope_key(
    scope: Option<&serde_json::Value>,
    catalogs: &[corelens_catalog::Catalog],
) -> Option<serde_json::Value> {
    use serde_json::{json, Value};
    let scope = scope.filter(|s| s.is_object())?;
    let split = |v: &Value| -> Vec<String> {
        v.as_str()
            .unwrap_or_default()
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let words = |v: &Value| -> BTreeSet<String> {
        match v.as_array() {
            Some(list) => list.iter().flat_map(split).collect(),
            None => split(v).into_iter().collect(),
        }
    };
    let os = scope["osHint"].as_str().unwrap_or_default();
    let offered = catalogs.is_empty() || os == "hosts" || catalogs.iter().any(|c| c.os == os);
    let follow = &scope["follow"];
    Some(json!({
        "targets": words(&scope["targets"]),
        "port": scope["port"],
        "os": if offered { os } else { "" },
        "role": scope["roleOverride"].as_str().unwrap_or_default(),
        "light": scope["lightOnly"].as_bool().unwrap_or(false),
        "follow": if follow.is_object() { json!({
            "hops": follow["maxHops"],
            "devices": follow["maxDevices"],
            "within": words(&follow["subnetLimit"]),
            "anywhere": follow["followAnywhere"].as_bool().unwrap_or(false),
        }) } else { Value::Null },
        "scan": words(&scope["scanSubnets"]),
        "classes": words(&scope["loginClasses"]),
    }))
}

/// The run each of `runs` (newest first) is counted against, and how its
/// scope compares. A run that only planned, or that found no device (failed
/// at its start, cancelled before one), has no changes; and only one that
/// ran to its end is a baseline. The newest such run of the same scope is
/// taken before a newer one of another: a run of two devices after one of
/// seven has not lost five, and the next run of seven has not found them.
fn baselines(
    runs: &[cdb::RunSummary],
    catalogs: &[corelens_catalog::Catalog],
) -> Vec<Option<(String, Option<ScopeMatch>)>> {
    let collected = |r: &cdb::RunSummary| !r.plan_only && r.devices > 0;
    let scopes: Vec<Option<serde_json::Value>> = runs
        .iter()
        .map(|r| scope_key(r.scope.as_ref(), catalogs))
        .collect();
    (0..runs.len())
        .map(|i| {
            if !collected(&runs[i]) {
                return None;
            }
            let earlier = || {
                (i + 1..runs.len()).filter(|&j| collected(&runs[j]) && runs[j].status == "finished")
            };
            let same = scopes[i]
                .is_some()
                .then(|| earlier().find(|&j| scopes[j] == scopes[i]))
                .flatten();
            let j = same.or_else(|| earlier().next())?;
            let scope = match (&scopes[i], &scopes[j]) {
                (Some(a), Some(b)) if a == b => Some(ScopeMatch::Same),
                (Some(_), Some(_)) => Some(ScopeMatch::Other),
                _ => None,
            };
            Some((runs[j].id.clone(), scope))
        })
        .collect()
}

fn change_counts(previous: &str, scope: Option<ScopeMatch>, d: SourcedDiff) -> ChangeCounts {
    let mut facts = BTreeMap::new();
    for f in &d.facts {
        *facts.entry(f.change.clone()).or_insert(0) += 1;
    }
    ChangeCounts {
        previous: previous.to_string(),
        scope,
        counts: d.counts,
        facts,
    }
}

/// The project's runs with their marks and the changes counted already;
/// a run whose changes are still to be counted is `pending`. One cheap
/// read, so the rows and their marks never wait for a count.
fn listed(
    conn: &Connection,
    project_id: &str,
    catalogs: &[corelens_catalog::Catalog],
    memo: &CountsMemo,
) -> Result<Listed, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let runs = cdb::list_runs(conn, project_id).map_err(err)?;
    let mut marks = cdb::run_marks(conn, project_id).map_err(err)?;
    let link_options = crate::collection::topology_options(conn, project_id);
    let options = options_hash(&serde_json::to_string(&link_options).unwrap_or_default());
    let pinned = marks.values().filter(|m| m.pinned).count();
    let against = baselines(&runs, catalogs);
    let memo = memo.0.lock().map_err(|e| e.to_string())?;
    let out = runs
        .into_iter()
        .zip(&against)
        .map(|(r, previous)| {
            let changes = previous.as_ref().and_then(|(p, _)| {
                memo.get(&(p.clone(), r.id.clone()))
                    .filter(|(h, _)| *h == options)
                    .map(|(_, c)| c.clone())
            });
            TimelineRun {
                pending: previous.is_some() && changes.is_none(),
                mark: marks.remove(&r.id),
                changes,
                id: r.id,
                started_ms: r.started_ms,
                finished_ms: r.finished_ms,
                status: r.status,
                source: r.source,
                plan_only: r.plan_only,
                devices: r.devices,
                read: r.read,
                failed: r.failed,
                stopped: r.stopped,
            }
        })
        .collect();
    Ok(Listed {
        timeline: Timeline {
            runs: out,
            pinned,
            max_pinned: cdb::MAX_PINNED_RUNS,
            kept_runs: cdb::RAW_KEPT_RUNS,
        },
        against,
        link_options,
        options,
    })
}

/// What [`listed`] read: the timeline as far as it is known, and what a
/// count of the rest needs.
struct Listed {
    timeline: Timeline,
    against: Vec<Option<(String, Option<ScopeMatch>)>>,
    link_options: corelens_topology::BuildOptions,
    options: u64,
}

/// The project's runs with their marks, and each run's changes against
/// the run before it that ran to its end (see [`baselines`]), worked out
/// when asked and remembered in `memo`. A run that was stopped is counted
/// against such a run too, and nothing is counted against it: what it did
/// not get to is no state of the network, and the run after it would be
/// told as having found everything the stopped one had not read.
/// The newest run is counted first, and `told` hears of each as it is
/// counted: a project of many runs takes a minute the first time, and its
/// rows fill in from the top meanwhile.
/// `db` gives the database for one step at a time: the listing, then each
/// run read, then each pair's sources. A run's graph is built and two
/// graphs are compared with the database given back, which is most of the
/// time a first count takes: whatever else needs the database meanwhile (a
/// collection that is starting needs it several times over) gets it
/// between the steps and is not kept waiting for the count. A run is read
/// and built once, as the earlier of a pair and then the later of the next,
/// and no more than two are held at a time.
pub fn timeline<G: std::ops::Deref<Target = Connection>>(
    db: impl Fn() -> Result<G, String>,
    project_id: &str,
    catalogs: &[corelens_catalog::Catalog],
    memo: &CountsMemo,
    told: impl Fn(&TimelineRun),
) -> Result<Timeline, String> {
    let Listed {
        mut timeline,
        against,
        link_options,
        options,
    } = listed(&*db()?, project_id, catalogs, memo)?;
    // One run read and built, with the database held for the reading only.
    let built = |run: &str, gone: &str| -> Result<RunBuilt, String> {
        let read = read_run(&*db()?, run, gone)?;
        Ok(read.build(&link_options))
    };
    // The earlier run of the pair counted last, which the next pair needs
    // again: as its later run, or, after a run that was stopped, as its
    // earlier one once more.
    let mut kept: Option<RunBuilt> = None;
    for (r, previous) in timeline.runs.iter_mut().zip(against) {
        let (true, Some((p, scope))) = (r.pending, previous) else {
            continue;
        };
        let (mut later, mut earlier) = (None, None);
        match kept.take() {
            Some(b) if b.read.run == r.id => later = Some(b),
            Some(b) if b.read.run == p => earlier = Some(b),
            _ => {}
        }
        let later = match later {
            Some(b) => b,
            None => built(&r.id, "That run no longer exists.")?,
        };
        let earlier = match earlier {
            Some(b) => b,
            None => built(&p, "The earlier run no longer exists.")?,
        };
        let compared = compare(&earlier, &later);
        let c = change_counts(
            &p,
            scope,
            cited(&*db()?, &earlier, &later, compared, catalogs)?,
        );
        drop(later);
        kept = Some(earlier);
        // A run still collecting is read again next time.
        if r.finished_ms.is_some() {
            memo.0
                .lock()
                .map_err(|e| e.to_string())?
                .insert((p, r.id.clone()), (options, c.clone()));
        }
        r.changes = Some(c);
        r.pending = false;
        told(r);
    }
    Ok(timeline)
}

/// Marks a run, its note made safe first: what the gate removes is not
/// kept, and a note that still looks as if it holds a secret is refused.
pub fn mark_run(
    conn: &Connection,
    run_id: &str,
    known_good: bool,
    pinned: bool,
    note: &str,
    secrets: &redact::Secrets,
    at: i64,
) -> Result<Option<cdb::RunMark>, String> {
    let note = redact::gate(note, secrets).map_err(|_| "That note still looked as if it held a password, key or community string after removing them, so the run was not marked.".to_string())?;
    cdb::set_run_mark(conn, run_id.trim(), known_good, pinned, &note, at)
}

/// Marks a run of the open project known-good, pinned, or neither, with
/// a note. The window's own command: no assistant's tool reaches it.
#[tauri::command(async)]
pub fn run_mark_set(
    state: State<'_, AppState>,
    run_id: String,
    known_good: bool,
    pinned: bool,
    note: Option<String>,
) -> Result<Option<cdb::RunMark>, String> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    // Read before the database is held: it holds the database itself.
    let secrets = crate::mcp::vault_secrets(&state);
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let project = cdb::run_project(&conn, run_id.trim())
        .map_err(|e| e.to_string())?
        .ok_or("That collection run no longer exists.")?;
    crate::commands::not_another_project(&state, &project)?;
    mark_run(
        &conn,
        &run_id,
        known_good,
        pinned,
        note.as_deref().unwrap_or(""),
        &secrets,
        crate::db::now_ms(),
    )
}

/// Where the page hears of a timeline that is being counted.
const TOLD: &str = "corelens://run-timeline";

/// What it hears: the timeline as far as it is known, or one more run
/// counted.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TimelineTold<'a> {
    project_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeline: Option<&'a Timeline>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<&'a TimelineRun>,
}

/// The open project's runs, their marks, and what changed in each.
///
/// One count goes on at a time: the timeline is drawn again whenever its
/// place in the window is, and each drawing asks. One that asks while
/// another is counting waits for it, without holding a thread, and finds
/// every pair of that count remembered. A count whose project is closed
/// ends at its next step.
///
/// What needs no count is told at once on `corelens://run-timeline`: the
/// rows with their marks and the counts already made; and then each row as
/// it is counted. The answer is the whole of it.
#[tauri::command]
pub async fn run_timeline(app: tauri::AppHandle, project_id: String) -> Result<Timeline, String> {
    static MEMO: std::sync::OnceLock<CountsMemo> = std::sync::OnceLock::new();
    static COUNTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let epoch = crate::commands::project_epoch();
    let first = project_id.trim().to_string();
    crate::commands::aside(app.clone(), move |app, state| {
        crate::commands::not_another_project(state, &first)?;
        let catalogs = crate::collection::catalogs_in(&crate::collection::catalog_dir(app)?)?;
        let reader = crate::db::Reader::new(&state.db)?;
        let memo = MEMO.get_or_init(CountsMemo::default);
        let known = listed(&*reader.take()?, &first, catalogs.as_slice(), memo)?.timeline;
        crate::commands::emit_in(
            app,
            epoch,
            TOLD,
            TimelineTold {
                project_id: &first,
                timeline: Some(&known),
                run: None,
            },
        );
        Ok(())
    })
    .await?;
    let _counting = COUNTING.lock().await;
    crate::commands::aside(app, move |app, state| {
        crate::commands::not_another_project(state, &project_id)?;
        let catalogs = crate::collection::catalogs_in(&crate::collection::catalog_dir(app)?)?;
        let reader = crate::db::Reader::new(&state.db)?;
        timeline(
            || {
                if crate::commands::project_epoch() != epoch {
                    return Err("That project is no longer open.".to_string());
                }
                reader.take()
            },
            project_id.trim(),
            catalogs.as_slice(),
            MEMO.get_or_init(CountsMemo::default),
            |run| {
                crate::commands::emit_in(
                    app,
                    epoch,
                    TOLD,
                    TimelineTold {
                        project_id: project_id.trim(),
                        timeline: None,
                        run: Some(run),
                    },
                )
            },
        )
    })
    .await
}

// ------------------------------------------------------------ history tool

// What an assistant may ask of the project's runs, over MCP or in the
// chat: the runs and their marks, two runs compared, and what changed since
// the network last worked. It reads the database only: it reaches no
// device, starts no session and changes nothing, marks included.

/// The longest answer, in characters, before the least relevant changes
/// are left out; the tool result's own limit is above it.
const ANSWER_BUDGET: usize = 21_000;

/// The runs `list_runs` lists when not told how many.
const RUNS_LISTED: usize = 30;

/// The refusal when no run is marked as working and none is named.
pub const NO_BASELINE: &str = "No run is marked as working; mark one or name it. Corelens does not guess which run was working: \
the engineer marks a run known-good in Corelens, or name the run to compare with as since (list_runs lists the runs, each with its mark).";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryArgs {
    op: String,
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    before: Option<String>,
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    devices: Option<Vec<String>>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

/// One side of an answer: the run, and what its times mean.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistorySide {
    pub run: String,
    pub source: String,
    pub started: String,
    /// What the times of its cites are.
    pub times: String,
    /// For the baseline: `named` (asked for by id) or `knownGood` (the
    /// newest run marked working before the other).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chosen: Option<String>,
    /// The note the engineer marked it with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Where one side of a fact was read: device, command and time.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryCite {
    pub device: String,
    pub command: String,
    pub at: Option<i64>,
    pub when: Option<String>,
}

/// One fact change, cited on each side that holds it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RankedFact {
    pub device: String,
    pub table: String,
    pub key: String,
    pub change: String,
    pub columns: Vec<ColumnChange>,
    pub before: Vec<HistoryCite>,
    pub after: Vec<HistoryCite>,
}

/// Facts and changes of one relevance, labelled.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryGroup {
    /// `onPath`, `nextToPath`, `elsewhere`, `named` or `all`.
    pub rank: String,
    pub label: String,
    pub devices: Vec<String>,
    pub facts: Vec<RankedFact>,
    pub changes: Vec<Change>,
}

/// The path both runs were traced over.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PathScope {
    pub from: String,
    pub to: String,
    /// The devices on the path in either run, in path order: those the
    /// trace routes through, hop by hop, then the switches carrying the
    /// segments at either end.
    pub on_path: Vec<String>,
    pub before_devices: Vec<String>,
    pub after_devices: Vec<String>,
    /// How each run's trace ended, one line per branch.
    pub before_endings: Vec<String>,
    pub after_endings: Vec<String>,
    /// Devices one link (as the runs found their links) from the path.
    pub next_to_path: Vec<String>,
}

/// What changed between two runs, ranked by relevance to what was asked.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryAnswer {
    pub op: String,
    pub before: HistorySide,
    pub after: HistorySide,
    /// `all`, `devices` or `path`.
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathScope>,
    /// Always `command`: a cite names the command a table's rows came
    /// from, not the row.
    pub cited_to: String,
    pub counts: Vec<Count>,
    pub groups: Vec<HistoryGroup>,
    pub not_visited: Vec<NotVisited>,
    pub coverage: Vec<TableCoverage>,
    pub withheld: Vec<String>,
    /// Facts and changes shown, of how many in scope.
    pub shown: usize,
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<String>,
}

pub(crate) fn times_of(at_kind: AtKind) -> String {
    match at_kind {
        AtKind::Reply => "Corelens's clock when each reply arrived".into(),
        AtKind::Import => "when the files were imported, not when the device answered".into(),
    }
}

fn side_of(r: &cdb::RunSummary, chosen: Option<&str>, note: Option<String>) -> HistorySide {
    let at_kind = if r.source == "import" {
        AtKind::Import
    } else {
        AtKind::Reply
    };
    HistorySide {
        run: r.id.clone(),
        source: r.source.clone(),
        started: crate::mcp::audit_time(r.started_ms),
        times: times_of(at_kind),
        chosen: chosen.map(str::to_string),
        note: note.filter(|n| !n.trim().is_empty()),
    }
}

/// A run that collected something and is not still running: one that can
/// be compared.
fn comparable(r: &cdb::RunSummary) -> bool {
    !r.plan_only && r.devices > 0 && r.status != "running"
}

/// Up to ten of `all`, those sharing the longest start with `asked` first.
pub(crate) fn likest_names(asked: &str, all: impl IntoIterator<Item = String>) -> Vec<String> {
    let a = asked.trim().to_ascii_lowercase();
    let mut all: Vec<String> = all.into_iter().collect();
    let shared = |n: &str| {
        a.chars()
            .zip(n.to_ascii_lowercase().chars())
            .take_while(|(x, y)| x == y)
            .count()
    };
    all.sort_by(|x, y| shared(y).cmp(&shared(x)).then_with(|| x.cmp(y)));
    all.dedup();
    all.truncate(10);
    all
}

/// A run of the project by id, or why it cannot be used.
fn run_named<'a>(
    runs: &'a [cdb::RunSummary],
    id: &str,
    what: &str,
) -> Result<&'a cdb::RunSummary, String> {
    let id = id.trim();
    let r = runs.iter().find(|r| r.id == id).ok_or_else(|| {
        let ids: Vec<String> = runs
            .iter()
            .filter(|r| comparable(r))
            .map(|r| r.id.clone())
            .collect();
        format!(
            "{id} is not a collection run of the open project. It could be: {}.",
            likest_names(id, ids).join(", ")
        )
    })?;
    if !comparable(r) {
        return Err(format!(
            "{id} cannot be {what}: it {}.",
            if r.status == "running" {
                "is still running"
            } else if r.plan_only {
                "only planned its commands"
            } else {
                "reached no device"
            }
        ));
    }
    Ok(r)
}

/// The order tables are shown in on one device: what the device was set
/// to carry and how it forwards first, what it learned last.
fn table_weight(table: &str) -> usize {
    const ORDER: &[&str] = &[
        "trunk",
        "vlan",
        "lag",
        "interface",
        "ip_address",
        "stp",
        "fhrp",
        "routing_neighbor",
        "route",
        "fib",
        "vrf",
        "policy_route",
        "acl",
        "nat_rule",
        "fw_policy",
        "fw_zone",
        "fw_binding",
        "fw_object",
        "tunnel",
        "ha_pair",
        "aaa_server",
        "device",
        "ap",
        "neighbor",
    ];
    const LEARNED: &[&str] = &[
        "mac_table",
        "arp",
        "endpoint",
        "poe",
        "port_auth",
        "endpoint_profile",
    ];
    ORDER
        .iter()
        .position(|t| *t == table)
        .or_else(|| LEARNED.iter().position(|t| *t == table).map(|i| 1000 + i))
        .unwrap_or(500)
}

fn ending_text(e: &corelens_path::walk::Ending) -> String {
    use corelens_path::walk::Ending;
    match e {
        Ending::Delivered {
            device: Some(d), ..
        } => format!("delivered at {d}"),
        Ending::Delivered {
            endpoint: Some(p), ..
        } => format!("delivered to {} {}", p.switch, p.port),
        Ending::Delivered { .. } => "delivered".into(),
        Ending::Dropped { at, reason } => format!("dropped at {at}: {reason}"),
        Ending::Denied { at, policy } => format!(
            "denied at {at}{}",
            policy
                .as_ref()
                .map(|p| format!(" by {p}"))
                .unwrap_or_default()
        ),
        Ending::Unmanaged { at, next_hop, .. } => {
            format!("left the collected network at {at} towards {next_hop}")
        }
        Ending::Insufficient { at, reason } => format!(
            "not followed further{}: {reason}",
            at.as_ref().map(|a| format!(" at {a}")).unwrap_or_default()
        ),
        Ending::Loop { at } => format!("looped at {at}"),
    }
}

/// The devices one run's path crosses, in path order, and how it ended:
/// the way there, then the way back; each way the devices it routes
/// through, hop by hop, then the switches carrying the segments at its ends.
fn path_devices(o: &corelens_path::Outcome) -> (Vec<String>, Vec<String>) {
    use corelens_path::walk::Ending;
    let push = |v: &mut Vec<String>, d: &str| {
        if !d.trim().is_empty() && !v.iter().any(|x| x == d) {
            v.push(d.to_string());
        }
    };
    let mut out: Vec<String> = Vec::new();
    let mut endings = Vec::new();
    for (way, t) in
        std::iter::once(("there", &o.forward)).chain(o.reverse.iter().map(|r| ("back", r)))
    {
        let (mut routed, mut segments) = (Vec::new(), Vec::new());
        if let Some(s) = &t.source {
            for d in &s.starts {
                push(&mut routed, d);
            }
            for l in &s.leg {
                push(&mut segments, &l.device);
            }
            if let Some(p) = &s.endpoint {
                push(&mut segments, &p.switch);
            }
        }
        for p in &t.paths {
            for h in &p.hops {
                push(&mut routed, &h.device);
                for l in &h.l2 {
                    push(&mut segments, &l.device);
                }
            }
            match &p.ending {
                Ending::Delivered { device, endpoint } => {
                    if let Some(d) = device {
                        push(&mut routed, d);
                    }
                    if let Some(e) = endpoint {
                        push(&mut segments, &e.switch);
                    }
                }
                Ending::Dropped { at, .. }
                | Ending::Denied { at, .. }
                | Ending::Unmanaged { at, .. }
                | Ending::Loop { at } => push(&mut routed, at),
                Ending::Insufficient { at, .. } => {
                    if let Some(a) = at {
                        push(&mut routed, a);
                    }
                }
            }
            let line = format!("{way}: {}", ending_text(&p.ending));
            if !endings.contains(&line) {
                endings.push(line);
            }
        }
        for d in routed.iter().chain(&segments) {
            push(&mut out, d);
        }
    }
    (out, endings)
}

/// The devices one cable from `on`, by the links each run wrote. The way
/// out is left out: its far end is where a default route leaves the
/// network, a provider's address and no device beside the path.
fn linked_to(conn: &Connection, runs: &[&str], on: &[String]) -> Result<Vec<String>, String> {
    let mut out = BTreeSet::new();
    for run in runs {
        let mut st = conn
            .prepare("SELECT a_dev, b_dev FROM d_link WHERE run_id = ?1 AND kind != ?2")
            .map_err(|e| e.to_string())?;
        let rows: Vec<(String, String)> = st
            .query_map(params![run, crate::cite::WAY_OUT_KIND], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .and_then(|rows| rows.collect())
            .map_err(|e| e.to_string())?;
        for (a, b) in rows {
            if on.contains(&a) && !on.contains(&b) {
                out.insert(b);
            } else if on.contains(&b) && !on.contains(&a) {
                out.insert(a);
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// One end of the path as asked: an address, or a device either run holds.
fn path_end(asked: &str, nets: &[&corelens_path::Net], what: &str) -> Result<String, String> {
    let asked = asked.trim();
    if asked.is_empty() {
        return Err(format!("history: {what} is empty."));
    }
    if asked.len() > 255 {
        return Err(format!("history: {what} is longer than 255 characters."));
    }
    if asked.parse::<std::net::IpAddr>().is_ok() || nets.iter().any(|n| n.find_box(asked).is_some())
    {
        return Ok(asked.to_string());
    }
    let names = nets
        .iter()
        .flat_map(|n| n.boxes.iter().map(|b| b.name.clone()));
    Err(format!(
        "\"{asked}\" ({what}) is neither an address nor a device of either run. It could be: {}.",
        likest_names(asked, names).join(", ")
    ))
}

fn catalogs_for(app: Option<&tauri::AppHandle>) -> std::sync::Arc<Vec<corelens_catalog::Catalog>> {
    let dir = match app {
        Some(app) => crate::collection::catalog_dir(app).ok(),
        None => crate::collection::repo_root()
            .map(|r| r.join("resources/catalog"))
            .filter(|p| p.exists()),
    };
    dir.and_then(|d| crate::collection::catalogs_in(&d).ok())
        .unwrap_or_default()
}

/// The `history` tool: `list_runs`, `diff` or `what_changed` over the open
/// project's collection runs.
pub(crate) fn history_tool(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    project_id: &str,
    arguments: &Value,
) -> Result<String, String> {
    let a: HistoryArgs = crate::mcp::tools::args("history", arguments)?;
    // Read before the database is held: it holds the database itself.
    let secrets = crate::mcp::vault_secrets(state);
    let runs = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        cdb::list_runs(&conn, project_id).map_err(|e| e.to_string())?
    };
    let text = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    match a.op.as_str() {
        "list_runs" => {
            if [&a.since, &a.at, &a.before, &a.after, &a.from, &a.to]
                .iter()
                .any(|v| v.is_some())
                || a.devices.is_some()
            {
                return Err("history: list_runs takes only limit.".into());
            }
            list_runs_text(
                state,
                project_id,
                &runs,
                a.limit.unwrap_or(RUNS_LISTED).clamp(1, 200),
                &secrets,
            )
        }
        "diff" | "what_changed" => {
            if a.limit.is_some() {
                return Err(format!(
                    "history: {} does not take limit; narrow it with devices or from and to.",
                    a.op
                ));
            }
            let (before, after) = if a.op == "diff" {
                if a.since.is_some() || a.at.is_some() {
                    return Err(
                        "history: diff takes before and after; since and at are what_changed's."
                            .into(),
                    );
                }
                let before = text(&a.before).ok_or(
                    "history: diff needs before, the earlier run's id (list_runs lists them).",
                )?;
                let after =
                    text(&a.after).ok_or("history: diff needs after, the later run's id.")?;
                (
                    side_of(run_named(&runs, &before, "compared")?, Some("named"), None),
                    side_of(run_named(&runs, &after, "compared")?, None, None),
                )
            } else {
                if a.before.is_some() || a.after.is_some() {
                    return Err(
                        "history: what_changed takes since and at; before and after are diff's."
                            .into(),
                    );
                }
                baseline(
                    state,
                    project_id,
                    &runs,
                    text(&a.since).as_deref(),
                    text(&a.at).as_deref(),
                    &secrets,
                )?
            };
            let scope = match (a.devices, text(&a.from), text(&a.to)) {
                (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                    return Err("history: name devices, or from and to, not both.".into())
                }
                (Some(d), None, None) if d.is_empty() => {
                    return Err("history: devices is empty; leave it out for every device.".into())
                }
                (Some(d), None, None) => Scope::Devices(d),
                (None, Some(f), Some(t)) => Scope::Path(f, t),
                (None, Some(_), None) | (None, None, Some(_)) => {
                    return Err("history: a path needs both from and to.".into())
                }
                (None, None, None) => Scope::All,
            };
            let answer = compared(
                state,
                app,
                &a.op,
                before,
                after,
                scope,
                &secrets,
                ANSWER_BUDGET,
            )?;
            serde_json::to_string(&answer).map_err(|e| e.to_string())
        }
        other => Err(format!(
            "history: op is list_runs, diff or what_changed, not \"{other}\"."
        )),
    }
}

/// What changed in a run of the open project since the newest earlier run
/// marked working, or since the run named as `since`, for the window. It
/// is the `history` tool's `what_changed` over every device: the same
/// baseline, which is never inferred, the same ranking, cites and
/// redaction. It reads the database only.
#[tauri::command]
pub async fn what_changed(
    app: tauri::AppHandle,
    project_id: String,
    run_id: String,
    since: Option<String>,
) -> Result<HistoryAnswer, String> {
    crate::commands::aside(app, move |app, state| {
        crate::commands::not_another_project(state, &project_id)?;
        what_changed_in(
            state,
            Some(app),
            project_id.trim(),
            run_id.trim(),
            since.as_deref(),
        )
    })
    .await
}

/// `what_changed` for one run, over every device: the baseline chosen as
/// the tool chooses it, then the comparison the tool makes.
pub(crate) fn what_changed_in(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    project_id: &str,
    run_id: &str,
    since: Option<&str>,
) -> Result<HistoryAnswer, String> {
    // Read before the database is held: it holds the database itself.
    let secrets = crate::mcp::vault_secrets(state);
    let runs = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        cdb::list_runs(&conn, project_id).map_err(|e| e.to_string())?
    };
    let since = since.map(str::trim).filter(|s| !s.is_empty());
    let (before, after) = baseline(state, project_id, &runs, since, Some(run_id), &secrets)?;
    compared(
        state,
        app,
        "what_changed",
        before,
        after,
        Scope::All,
        &secrets,
        ANSWER_BUDGET,
    )
}

/// Each group's rank, label and devices, most relevant first.
type Ranked = Vec<(String, String, Vec<String>)>;

enum Scope {
    All,
    Devices(Vec<String>),
    Path(String, String),
}

/// The baseline and the run it explains: the named run, or the newest run
/// marked working that started before the run explained. Never inferred.
fn baseline(
    state: &AppState,
    project_id: &str,
    runs: &[cdb::RunSummary],
    since: Option<&str>,
    at: Option<&str>,
    secrets: &redact::Secrets,
) -> Result<(HistorySide, HistorySide), String> {
    let now = match at {
        Some(id) => run_named(runs, id, "explained")?,
        None => runs.iter().find(|r| comparable(r)).ok_or("The open project has no collection run to compare. The engineer collects first (Discover → Collect).")?,
    };
    let marks = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        cdb::run_marks(&conn, project_id).map_err(|e| e.to_string())?
    };
    let note = |id: &str| {
        marks
            .get(id)
            .and_then(|m| redact::gate(&m.note, secrets).ok())
    };
    let base = match since.unwrap_or("known_good") {
        "known_good" | "known-good" | "knownGood" => {
            let older = runs
                .iter()
                .filter(|r| r.started_ms < now.started_ms && r.id != now.id && comparable(r));
            let found = older
                .into_iter()
                .find(|r| marks.get(&r.id).is_some_and(|m| m.known_good))
                .ok_or(NO_BASELINE)?;
            side_of(found, Some("knownGood"), note(&found.id))
        }
        id => {
            let r = run_named(runs, id, "compared")?;
            if r.id == now.id {
                return Err(format!(
                    "since and the run explained are both {}; name an earlier run.",
                    r.id
                ));
            }
            if r.started_ms > now.started_ms {
                return Err(format!(
                    "{} started after {}, the run explained; since names the earlier run.",
                    r.id, now.id
                ));
            }
            side_of(r, Some("named"), note(&r.id))
        }
    };
    Ok((base, side_of(now, None, note(&now.id))))
}

fn list_runs_text(
    state: &AppState,
    project_id: &str,
    runs: &[cdb::RunSummary],
    limit: usize,
    secrets: &redact::Secrets,
) -> Result<String, String> {
    let marks = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        cdb::run_marks(&conn, project_id).map_err(|e| e.to_string())?
    };
    let listed: Vec<Value> = runs
        .iter()
        .take(limit)
        .map(|r| {
            let m = marks.get(&r.id);
            serde_json::json!({
                "run": r.id,
                "started": crate::mcp::audit_time(r.started_ms),
                "finished": r.finished_ms.map(crate::mcp::audit_time),
                "status": r.status,
                "source": r.source,
                "devices": r.devices,
                "planOnly": r.plan_only,
                "comparable": comparable(r),
                "knownGood": m.is_some_and(|m| m.known_good),
                "pinned": m.is_some_and(|m| m.pinned),
                "note": m.and_then(|m| redact::gate(&m.note, secrets).ok()).filter(|n| !n.trim().is_empty()),
            })
        })
        .collect();
    let more = (runs.len() > limit).then(|| {
        format!(
            "{} older runs not shown: raise limit (at most 200) to see them.",
            runs.len() - limit
        )
    });
    serde_json::to_string(&serde_json::json!({ "op": "list_runs", "runs": listed, "shown": listed.len(), "total": runs.len(), "more": more })).map_err(|e| e.to_string())
}

/// `before` and `after` compared, made safe, kept to the scope and ranked.
#[allow(clippy::too_many_arguments)] // one comparison, asked in full
fn compared(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    op: &str,
    before: HistorySide,
    after: HistorySide,
    scope: Scope,
    secrets: &redact::Secrets,
    budget: usize,
) -> Result<HistoryAnswer, String> {
    let catalogs = catalogs_for(app);
    let diff = crate::db::reading(&state.db, |conn| {
        sourced_diff(conn, &before.run, &after.run, catalogs.as_slice())
    })?;
    let known = diff.known.clone();
    let mut diff = gated(diff, secrets)?;

    // Each group's devices, most relevant first; a device in none is elsewhere.
    let (scope_name, path, ranked): (&str, Option<PathScope>, Ranked) = match scope {
        Scope::All => (
            "all",
            None,
            vec![(
                "all".into(),
                "Every device either run collected".into(),
                Vec::new(),
            )],
        ),
        Scope::Devices(asked) => {
            let mut named = Vec::new();
            for n in &asked {
                let n = n.trim();
                let found = known
                    .iter()
                    .find(|k| k.eq_ignore_ascii_case(n))
                    .ok_or_else(|| {
                        format!(
                            "\"{n}\" is not a device either run collected. It could be: {}.",
                            likest_names(n, known.iter().cloned()).join(", ")
                        )
                    })?;
                // As the comparison shows it: made safe.
                let found = safe_label(found, "a device", secrets);
                if !named.contains(&found) {
                    named.push(found);
                }
            }
            (
                "devices",
                None,
                vec![(
                    "named".into(),
                    format!("The devices asked about: {}", named.join(", ")),
                    named,
                )],
            )
        }
        Scope::Path(from, to) => {
            let (nb, na) = (
                crate::collection::path_model(state, &before.run)?,
                crate::collection::path_model(state, &after.run)?,
            );
            let (from, to) = (
                path_end(&from, &[&nb, &na], "from")?,
                path_end(&to, &[&nb, &na], "to")?,
            );
            let request = corelens_path::Request {
                from: from.clone(),
                to: to.clone(),
                ..Default::default()
            };
            let (bd, be) = path_devices(&corelens_path::run(&nb, &request));
            let (ad, ae) = path_devices(&corelens_path::run(&na, &request));
            let mut on = Vec::new();
            for d in bd.iter().chain(&ad) {
                if !on.contains(d) {
                    on.push(d.clone());
                }
            }
            let next = {
                let conn = state.db.lock().map_err(|e| e.to_string())?;
                linked_to(&conn, &[&before.run, &after.run], &on)?
            };
            // Names are shown as the comparison shows them: made safe.
            let safe = |v: &[String]| -> Vec<String> {
                v.iter()
                    .map(|d| safe_label(d, "a device", secrets))
                    .collect()
            };
            let p = PathScope {
                from: safe_label(&from, "the start", secrets),
                to: safe_label(&to, "the end", secrets),
                on_path: safe(&on),
                before_devices: safe(&bd),
                after_devices: safe(&ad),
                before_endings: safe(&be),
                after_endings: safe(&ae),
                next_to_path: safe(&next),
            };
            let groups = vec![
                (
                    "onPath".into(),
                    format!(
                        "On the path from {} to {} in either run, in path order",
                        p.from, p.to
                    ),
                    p.on_path.clone(),
                ),
                (
                    "nextToPath".into(),
                    "One link from the path".to_string(),
                    p.next_to_path.clone(),
                ),
                ("elsewhere".into(), "Elsewhere".to_string(), Vec::new()),
            ];
            ("path", Some(p), groups)
        }
    };
    let devices_scope = scope_name == "devices";
    let in_group = |device: &str| -> Option<usize> {
        match ranked
            .iter()
            .position(|(_, _, ds)| ds.iter().any(|d| d == device))
        {
            Some(i) => Some(i),
            None if devices_scope => None,
            None => Some(ranked.len() - 1),
        }
    };
    let order_in = |device: &str| -> usize {
        ranked
            .iter()
            .find_map(|(_, _, ds)| ds.iter().position(|d| d == device))
            .unwrap_or(usize::MAX)
    };

    let mut groups: Vec<HistoryGroup> = ranked
        .iter()
        .map(|(rank, label, devices)| HistoryGroup {
            rank: rank.clone(),
            label: label.clone(),
            devices: devices.clone(),
            facts: Vec::new(),
            changes: Vec::new(),
        })
        .collect();
    let cite = |device: &str, c: &CommandCite| HistoryCite {
        device: device.to_string(),
        command: c.command.clone(),
        at: c.at,
        when: c.at.map(crate::mcp::audit_time),
    };
    let mut facts: Vec<(usize, usize, usize, usize, RankedFact)> = Vec::new();
    for (i, f) in diff.facts.drain(..).enumerate() {
        let Some(g) = in_group(&f.device) else {
            continue;
        };
        let rf = RankedFact {
            before: f.before_cite.iter().map(|c| cite(&f.device, c)).collect(),
            after: f.after_cite.iter().map(|c| cite(&f.device, c)).collect(),
            device: f.device,
            table: f.table,
            key: f.key,
            change: f.change,
            columns: f.columns,
        };
        facts.push((g, order_in(&rf.device), table_weight(&rf.table), i, rf));
    }
    facts.sort_by(|a, b| (a.0, a.1, &a.4.device, a.2, a.3).cmp(&(b.0, b.1, &b.4.device, b.2, b.3)));
    let mut changes: Vec<(usize, usize, usize, Change)> = Vec::new();
    for (i, c) in diff.changes.drain(..).enumerate() {
        let best = c
            .devices
            .iter()
            .filter_map(|d| in_group(d).map(|g| (g, order_in(d))))
            .min();
        let best = match best {
            Some(b) => b,
            None if devices_scope => continue,
            None => (groups.len() - 1, usize::MAX),
        };
        changes.push((best.0, best.1, i, c));
    }
    changes.sort_by_key(|c| (c.0, c.1, c.2));
    if devices_scope {
        let named = &groups[0].devices;
        diff.not_visited.retain(|n| named.contains(&n.device));
        diff.coverage.retain(|c| named.contains(&c.device));
    }

    // Kept to the budget, most relevant first: facts before changes within a group.
    let total = facts.len() + changes.len();
    let mut items: Vec<(usize, bool, usize)> = facts
        .iter()
        .enumerate()
        .map(|(i, f)| (f.0, true, i))
        .chain(changes.iter().enumerate().map(|(i, c)| (c.0, false, i)))
        .collect();
    items.sort_by_key(|(g, fact, i)| (*g, !*fact, *i));
    let mut used = serde_json::to_string(&(
        &diff.not_visited,
        &diff.coverage,
        &diff.withheld,
        &path,
        &before,
        &after,
    ))
    .map(|s| s.len())
    .unwrap_or(0)
        + 2_000;
    let mut keep_facts = vec![false; facts.len()];
    let mut keep_changes = vec![false; changes.len()];
    let mut shown = 0;
    for (_, fact, i) in items {
        let size = if fact {
            serde_json::to_string(&facts[i].4)
        } else {
            serde_json::to_string(&changes[i].3)
        }
        .map(|s| s.len() + 1)
        .unwrap_or(0);
        if used + size > budget {
            break;
        }
        used += size;
        shown += 1;
        if fact {
            keep_facts[i] = true;
        } else {
            keep_changes[i] = true;
        }
    }
    for (i, (g, .., f)) in facts.into_iter().enumerate() {
        if keep_facts[i] {
            groups[g].facts.push(f);
        }
    }
    for (i, (g, _, _, c)) in changes.into_iter().enumerate() {
        if keep_changes[i] {
            groups[g].changes.push(c);
        }
    }
    groups.retain(|g| !g.facts.is_empty() || !g.changes.is_empty() || g.rank == "named");
    let more = (shown < total).then(|| {
        format!(
            "{} of {total} facts and changes shown, the most relevant first; {} more not shown. Narrow with devices (names as shown) or with from and to for a path.",
            shown,
            total - shown
        )
    });
    Ok(HistoryAnswer {
        op: op.to_string(),
        before,
        after,
        scope: scope_name.into(),
        path,
        cited_to: "command".into(),
        counts: diff.counts,
        groups,
        not_visited: diff.not_visited,
        coverage: diff.coverage,
        withheld: diff.withheld,
        shown,
        total,
        more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cdb::{
        open_run, set_left_out, write_device, write_log, write_row, LeftOut, LogEntry, NotFollowed,
        Source,
    };
    use corelens_collect::tables::normalise;
    use serde_json::{json, Value};

    struct Db {
        conn: Connection,
        dir: std::path::PathBuf,
    }
    impl Drop for Db {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn db(name: &str) -> Db {
        let dir = std::env::temp_dir().join(format!(
            "cv-timetravel-{name}-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        let conn = crate::db::open(&dir.join("corelens.db")).unwrap();
        for p in ["p1", "p2"] {
            conn.execute(
                "INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, 'P', 0, 0)",
                [p],
            )
            .unwrap();
        }
        Db { conn, dir }
    }

    #[allow(clippy::too_many_arguments)] // one command log line, as written
    fn line(
        device: &str,
        seq: i64,
        step: &str,
        cmd: &str,
        feeds: &[&str],
        status: &str,
        rows: i64,
        at: i64,
        error: Option<&str>,
    ) -> LogEntry {
        LogEntry {
            device_id: device.into(),
            seq,
            step_id: step.into(),
            cmd: cmd.into(),
            kind: "command".into(),
            context_kind: None,
            context_name: None,
            gate: String::new(),
            parser: "textfsm:x".into(),
            feeds: feeds.iter().map(|f| f.to_string()).collect(),
            status: status.into(),
            duration_ms: 5,
            rows,
            raw_ref: None,
            error: error.map(str::to_string),
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: Some(at),
        }
    }

    /// One switch's step: its log line and its rows.
    struct Step<'a> {
        seq: i64,
        step: &'a str,
        cmd: &'a str,
        table: &'a str,
        status: &'a str,
        rows: Vec<Value>,
    }

    fn device(
        c: &Connection,
        run: &str,
        dev: &str,
        host: &str,
        name: &str,
        at: i64,
        steps: &[Step],
    ) {
        write_device(
            c,
            run,
            dev,
            host,
            Some("cisco_ios"),
            Some("switch"),
            &[],
            "",
            &format!("{name}#"),
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        let version = Step {
            seq: 1,
            step: "show_version",
            cmd: "show version",
            table: "device",
            status: "ok",
            rows: vec![json!({"hostname": name, "serial": format!("FAKE-{name}")})],
        };
        for s in std::iter::once(&version).chain(steps) {
            write_log(
                c,
                run,
                dev,
                s.seq,
                &line(
                    dev,
                    s.seq,
                    s.step,
                    s.cmd,
                    &[s.table],
                    s.status,
                    s.rows.len() as i64,
                    at + s.seq,
                    None,
                ),
            )
            .unwrap();
            for v in &s.rows {
                write_row(
                    c,
                    run,
                    dev,
                    Source {
                        step_id: s.step,
                        seq: s.seq,
                        ran_at: Some(at + s.seq),
                    },
                    &normalise(s.table, v),
                )
                .unwrap();
            }
        }
    }

    fn trunk(allowed: &str) -> Value {
        json!({"interface": "Po13", "mode": "on", "encapsulation": "802.1q", "status": "trunking", "native_vlan": "1", "allowed_vlans": allowed})
    }

    fn arp(ip: &str) -> Value {
        json!({"address": ip, "mac": "0200.0000.0050", "interface": "Vlan10"})
    }

    const T1: i64 = 1_796_000_000_000;
    const T2: i64 = 1_796_100_000_000;

    fn facts_of<'a>(d: &'a SourcedDiff, device: &str, table: &str) -> Vec<&'a SourcedFact> {
        d.facts
            .iter()
            .filter(|f| f.device == device && f.table == table)
            .collect()
    }

    /// What is next to a path is a device a cable reaches. Where the
    /// default route of a device on the path leaves the network is no
    /// device beside it.
    #[test]
    fn the_way_out_is_not_a_device_next_to_a_path() {
        let d = db("wayout");
        let c = &d.conn;
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        for (far, kind) in [("SW-B", "cdp"), ("203.0.113.1", "default_route")] {
            c.execute(
                "INSERT INTO d_link (run_id, a_dev, a_if, b_dev, b_if, kind, confidence, both_directions) VALUES ('col-1', 'SW-A', 'Gi1/0/1', ?1, NULL, ?2, 1.0, 0)",
                params![far, kind],
            )
            .unwrap();
        }
        assert_eq!(
            linked_to(c, &["col-1"], &["SW-A".to_string()]).unwrap(),
            ["SW-B"]
        );
    }

    /// A trunk whose allowed VLANs changed is cited to the command on
    /// each side, with the time each reply arrived.
    #[test]
    fn a_changed_fact_cites_its_command_and_time_on_each_side() {
        let d = db("cite");
        let c = &d.conn;
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-1",
            "dev-a",
            "192.0.2.1",
            "DIST-1",
            T1,
            &[Step {
                seq: 4,
                step: "show_interfaces_trunk",
                cmd: "show interfaces trunk",
                table: "trunk",
                status: "ok",
                rows: vec![trunk("10,20,30")],
            }],
        );
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-2",
            "dev-a",
            "192.0.2.1",
            "DIST-1",
            T2,
            &[Step {
                seq: 6,
                step: "show_interfaces_trunk",
                cmd: "show interfaces trunk",
                table: "trunk",
                status: "ok",
                rows: vec![trunk("10,20")],
            }],
        );
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(out.cited_to, "command");
        let f = facts_of(&out, "DIST-1", "trunk");
        assert_eq!(f.len(), 1, "{:?}", out.facts);
        assert_eq!(
            (f[0].key.as_str(), f[0].change.as_str()),
            ("Po13", "changed")
        );
        assert_eq!(
            f[0].before_cite,
            vec![CommandCite {
                run: "col-1".into(),
                device_id: "dev-a".into(),
                command: "show interfaces trunk".into(),
                seq: 4,
                at: Some(T1 + 4)
            }]
        );
        assert_eq!(
            f[0].after_cite,
            vec![CommandCite {
                run: "col-2".into(),
                device_id: "dev-a".into(),
                command: "show interfaces trunk".into(),
                seq: 6,
                at: Some(T2 + 6)
            }]
        );
        assert_eq!(
            (out.before.at_kind, out.after.at_kind),
            (AtKind::Reply, AtKind::Reply)
        );
        assert!(out.coverage.is_empty() && out.not_visited.is_empty());
    }

    /// A device the later run left out, with its reason, is not visited:
    /// no device lost, no fact of it lost.
    #[test]
    fn a_device_the_later_run_left_out_is_not_visited() {
        let d = db("left-out");
        let c = &d.conn;
        let arp_step = |seq, ip: &str| Step {
            seq,
            step: "show_ip_arp",
            cmd: "show ip arp",
            table: "arp",
            status: "ok",
            rows: vec![arp(ip)],
        };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-1",
            "dev-a",
            "192.0.2.1",
            "SW-A",
            T1,
            &[arp_step(3, "192.0.2.50")],
        );
        device(
            c,
            "col-1",
            "dev-b",
            "192.0.2.2",
            "SW-B",
            T1,
            &[arp_step(3, "192.0.2.60")],
        );
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-2",
            "dev-a",
            "192.0.2.1",
            "SW-A",
            T2,
            &[arp_step(3, "192.0.2.50")],
        );
        set_left_out(
            c,
            "col-2",
            &LeftOut {
                device_limit: Some(1),
                not_followed: vec![NotFollowed {
                    address: "192.0.2.2".into(),
                    reason: "the limit of 1 device was reached".into(),
                    host: false,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(
            out.not_visited,
            vec![NotVisited {
                device: "SW-B".into(),
                run: "col-2".into(),
                side: "after".into(),
                address: "192.0.2.2".into(),
                reason: "the limit of 1 device was reached".into()
            }]
        );
        let sw_b: Vec<&Change> = out.changes.iter().filter(|c| c.kind == "device").collect();
        assert_eq!(sw_b.len(), 1);
        assert_eq!(
            (sw_b[0].subject.as_str(), sw_b[0].change.as_str()),
            ("SW-B", "notVisited")
        );
        assert!(out.counts.iter().all(|n| n.lost == 0), "{:?}", out.counts);
        assert!(
            out.facts
                .iter()
                .all(|f| f.change != "lost" && f.device != "SW-B"),
            "{:?}",
            out.facts
        );

        // Without the reason it is lost, as the comparison has it.
        c.execute(
            "UPDATE collection_runs SET left_out = NULL WHERE id = 'col-2'",
            [],
        )
        .unwrap();
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert!(out.not_visited.is_empty());
        assert!(out
            .changes
            .iter()
            .any(|c| c.kind == "device" && c.subject == "SW-B" && c.change == "lost"));

        // A device the earlier run could not collect is not new in the later one.
        open_run(c, "col-3", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-3",
            "dev-a",
            "192.0.2.1",
            "SW-A",
            T1,
            &[arp_step(3, "192.0.2.50")],
        );
        write_device(
            c,
            "col-3",
            "dev-b",
            "192.0.2.2",
            None,
            None,
            &[],
            "",
            "",
            None,
            &[],
            Some("authentication failed"),
            &[],
            None,
        )
        .unwrap();
        let out = sourced_diff(c, "col-3", "col-1", &[]).unwrap();
        assert_eq!(out.not_visited.len(), 1, "{:?}", out.not_visited);
        assert_eq!(
            (
                out.not_visited[0].side.as_str(),
                out.not_visited[0].reason.as_str()
            ),
            ("before", "it could not be collected: authentication failed")
        );
        assert!(out
            .changes
            .iter()
            .any(|c| c.subject == "SW-B" && c.change == "notVisited"));
        assert!(out.counts.iter().all(|n| n.new == 0), "{:?}", out.counts);
    }

    /// A device not visited has none of its own changes lost or new: its
    /// neighbours, its routes and the link only it reported are not
    /// visited either, and none is counted.
    #[test]
    fn a_device_not_visited_has_none_of_its_changes_lost_or_new() {
        let d = db("not-visited-own");
        let c = &d.conn;
        let arp_step = |seq, ip: &str| Step {
            seq,
            step: "show_ip_arp",
            cmd: "show ip arp",
            table: "arp",
            status: "ok",
            rows: vec![arp(ip)],
        };
        // SW-A names its neighbours, so that it no longer names one says so.
        let sw_a_steps = || {
            [
                arp_step(3, "192.0.2.50"),
                Step {
                    seq: 4,
                    step: "show_cdp_neighbors_detail",
                    cmd: "show cdp neighbors detail",
                    table: "neighbor",
                    status: "ok",
                    rows: vec![
                        json!({"local_interface": "GigabitEthernet1/0/9", "neighbor": "SW-X", "neighbor_interface": "GigabitEthernet1/0/1"}),
                    ],
                },
            ]
        };
        let sw_b_steps = || {
            vec![
                arp_step(3, "192.0.2.60"),
                Step {
                    seq: 4,
                    step: "show_cdp_neighbors_detail",
                    cmd: "show cdp neighbors detail",
                    table: "neighbor",
                    status: "ok",
                    rows: vec![
                        json!({"local_interface": "GigabitEthernet1/0/2", "neighbor": "SW-A", "neighbor_interface": "GigabitEthernet1/0/1"}),
                    ],
                },
                Step {
                    seq: 5,
                    step: "show_ip_route",
                    cmd: "show ip route",
                    table: "route",
                    status: "ok",
                    rows: vec![
                        json!({"network": "10.0.0.0", "mask": "8", "protocol": "O", "nexthop_ip": "192.0.2.1", "nexthop_if": "Vlan10"}),
                    ],
                },
            ]
        };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "SW-A", T1, &sw_a_steps());
        device(c, "col-1", "dev-b", "192.0.2.2", "SW-B", T1, &sw_b_steps());
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", "SW-A", T2, &sw_a_steps());

        // Without a reason, the device and what it reported are lost.
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        for kind in ["device", "neighbor", "route", "link"] {
            assert!(
                out.changes
                    .iter()
                    .any(|x| x.kind == kind && x.change == "lost"),
                "no {kind} lost: {:?}",
                out.changes
            );
        }

        // With the reason, none of it is lost and none is counted.
        set_left_out(
            c,
            "col-2",
            &LeftOut {
                device_limit: Some(1),
                not_followed: vec![NotFollowed {
                    address: "192.0.2.2".into(),
                    reason: "the limit of 1 device was reached".into(),
                    host: false,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(out.not_visited.len(), 1, "{:?}", out.not_visited);
        assert!(
            out.changes.iter().all(|x| x.change != "lost"),
            "{:?}",
            out.changes
        );
        for kind in ["device", "neighbor", "route", "link"] {
            assert!(
                out.changes
                    .iter()
                    .any(|x| x.kind == kind && x.change == "notVisited"),
                "no {kind} not visited: {:?}",
                out.changes
            );
        }
        assert!(
            out.counts.iter().all(|n| n.lost == 0 && n.new == 0),
            "{:?}",
            out.counts
        );

        // The other way about: a device the earlier run could not collect.
        open_run(c, "col-3", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-3", "dev-a", "192.0.2.1", "SW-A", T1, &sw_a_steps());
        write_device(
            c,
            "col-3",
            "dev-b",
            "192.0.2.2",
            None,
            None,
            &[],
            "",
            "",
            None,
            &[],
            Some("authentication failed"),
            &[],
            None,
        )
        .unwrap();
        let out = sourced_diff(c, "col-3", "col-1", &[]).unwrap();
        assert!(
            out.changes.iter().all(|x| x.change != "new"),
            "{:?}",
            out.changes
        );
        assert!(
            out.changes
                .iter()
                .any(|x| x.kind == "route" && x.change == "notVisited"),
            "{:?}",
            out.changes
        );
        assert!(
            out.counts.iter().all(|n| n.lost == 0 && n.new == 0),
            "{:?}",
            out.counts
        );
    }

    /// A device is gone only where the devices it was cabled to were read
    /// and no longer name it. A run that was stopped, one pointed at part
    /// of the network and one that failed part-way on a device say nothing
    /// of what they did not read.
    #[test]
    fn what_a_run_did_not_read_is_not_lost() {
        let d = db("not-read");
        let c = &d.conn;
        // SW-A - SW-B - SW-C, each naming its neighbours.
        type Heard<'a> = &'a [(&'a str, &'a str, &'a str)];
        let cdp = |peers: Heard<'_>| {
            Step {
            seq: 4,
            step: "show_cdp_neighbors_detail",
            cmd: "show cdp neighbors detail",
            table: "neighbor",
            status: "ok",
            rows: peers
                .iter()
                .map(|(local, peer, remote)| {
                    json!({"local_interface": local, "neighbor": peer, "neighbor_interface": remote})
                })
                .collect(),
        }
        };
        let a = [("GigabitEthernet1/0/1", "SW-B", "GigabitEthernet1/0/1")];
        let to_a = ("GigabitEthernet1/0/1", "SW-A", "GigabitEthernet1/0/1");
        let to_c = ("GigabitEthernet1/0/2", "SW-C", "GigabitEthernet1/0/1");
        let of_c = [("GigabitEthernet1/0/1", "SW-B", "GigabitEthernet1/0/2")];
        let run = |id: &str, read: &[(&str, Heard<'_>)]| {
            open_run(c, id, "p1", "192.0.2.1", false, None, "live").unwrap();
            for (name, peers) in read {
                let last = name.as_bytes()[3] - b'A' + 1;
                device(
                    c,
                    id,
                    &format!("dev-{last}"),
                    &format!("192.0.2.{last}"),
                    name,
                    T1,
                    &[cdp(peers)],
                );
            }
            crate::collection_db::finish_run(c, id, "finished").unwrap();
        };
        run(
            "col-1",
            &[("SW-A", &a), ("SW-B", &[to_a, to_c]), ("SW-C", &of_c)],
        );
        let told = |after: &str| -> (Vec<String>, Vec<String>) {
            let out = sourced_diff(c, "col-1", after, &[]).unwrap();
            assert_eq!(
                out.changes.iter().filter(|x| x.change == "lost").count(),
                out.counts.iter().map(|n| n.lost).sum::<usize>()
            );
            let lost = out
                .changes
                .iter()
                .filter(|x| x.change == "lost")
                .map(|x| format!("{} {}", x.kind, x.subject))
                .collect();
            let why = out
                .not_visited
                .iter()
                .map(|n| format!("{}: {}", n.device, n.reason))
                .collect();
            (lost, why)
        };
        let not_all = "the devices it is cabled to were not all read";

        // Pointed at SW-A alone, which still names SW-B: that is there, and
        // SW-C behind it may be.
        run("col-2", &[("SW-A", &a)]);
        let (lost, why) = told("col-2");
        assert_eq!(lost, Vec::<String>::new());
        assert_eq!(
            why,
            [
                "SW-B: another device names it, and the run did not read it".to_string(),
                format!("SW-C: {not_all}")
            ]
        );

        // Read whole, SW-B names SW-C no more: it is gone.
        run("col-3", &[("SW-A", &a), ("SW-B", &[to_a])]);
        assert!(told("col-3").0.contains(&"device SW-C".to_string()));

        // SW-B cut short: neither SW-C nor anything of SW-B's own is lost.
        run("col-4", &[("SW-A", &a), ("SW-B", &[])]);
        c.execute(
            "UPDATE collection_devices SET failure = 'connection' WHERE run_id = 'col-4' AND device_id = 'dev-2'",
            [],
        )
        .unwrap();
        let (lost, why) = told("col-4");
        assert_eq!(lost, Vec::<String>::new());
        assert_eq!(why, [format!("SW-C: {not_all}")]);

        // Stopped: what it does not have it did not get to.
        run("col-5", &[("SW-A", &a)]);
        crate::collection_db::finish_run(c, "col-5", "cancelled").unwrap();
        let (lost, why) = told("col-5");
        assert_eq!(lost, Vec::<String>::new());
        assert_eq!(why.len(), 2);
        assert!(
            why.iter()
                .all(|w| w.ends_with("the run was stopped before it reached it")),
            "{why:?}"
        );
    }

    /// A device that names no neighbours is no witness: one that speaks
    /// neither CDP nor LLDP would not name what is beside it. Nor is one
    /// joined to a device by the subnet they share, which is known only
    /// where both ends are read.
    #[test]
    fn a_device_that_could_not_have_named_another_does_not_say_it_is_gone() {
        let d = db("no-witness");
        let c = &d.conn;
        let ports = |rows: Vec<Value>| Step {
            seq: 3,
            step: "show_ip_interface",
            cmd: "show ip interface",
            table: "ip_address",
            status: "ok",
            rows,
        };
        let heard = |rows: Vec<Value>| Step {
            seq: 4,
            step: "show_cdp_neighbors_detail",
            cmd: "show cdp neighbors detail",
            table: "neighbor",
            status: "ok",
            rows,
        };
        let on = |ip: &str| {
            ports(vec![
                json!({"interface": "Ethernet1/1", "ip": ip, "prefixlen": "30"}),
            ])
        };
        let cdp = |local: &str, peer: &str| json!({"local_interface": local, "neighbor": peer, "neighbor_interface": "GigabitEthernet1/0/1"});
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        // FW-A and RT-B share a /30, and neither names a neighbour.
        device(
            c,
            "col-1",
            "dev-1",
            "192.0.2.1",
            "FW-A",
            T1,
            &[on("198.51.100.1")],
        );
        device(
            c,
            "col-1",
            "dev-2",
            "192.0.2.2",
            "RT-B",
            T1,
            &[on("198.51.100.2")],
        );
        // SW-C heard SW-D, which is silent itself.
        let c_heard = heard(vec![cdp("GigabitEthernet1/0/3", "SW-D")]);
        device(c, "col-1", "dev-3", "192.0.2.3", "SW-C", T1, &[c_heard]);
        device(c, "col-1", "dev-4", "192.0.2.4", "SW-D", T1, &[]);
        crate::collection_db::finish_run(c, "col-1", "finished").unwrap();

        // Both that are left were read whole. SW-C names SW-D no more.
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-2",
            "dev-1",
            "192.0.2.1",
            "FW-A",
            T2,
            &[on("198.51.100.1")],
        );
        device(
            c,
            "col-2",
            "dev-3",
            "192.0.2.3",
            "SW-C",
            T2,
            &[heard(vec![])],
        );
        crate::collection_db::finish_run(c, "col-2", "finished").unwrap();
        // The other way about: SW-C is gone, and only SW-D was beside it.
        open_run(c, "col-3", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-3",
            "dev-1",
            "192.0.2.1",
            "FW-A",
            T2,
            &[on("198.51.100.1")],
        );
        device(
            c,
            "col-3",
            "dev-2",
            "192.0.2.2",
            "RT-B",
            T2,
            &[on("198.51.100.2")],
        );
        device(c, "col-3", "dev-4", "192.0.2.4", "SW-D", T2, &[]);
        crate::collection_db::finish_run(c, "col-3", "finished").unwrap();

        let told = |after: &str| {
            let out = sourced_diff(c, "col-1", after, &[]).unwrap();
            let lost: Vec<String> = out
                .changes
                .iter()
                .filter(|x| x.kind == "device" && x.change == "lost")
                .map(|x| x.subject.clone())
                .collect();
            let maybe: Vec<String> = out
                .not_visited
                .iter()
                .map(|n| format!("{}: {}", n.device, n.reason))
                .collect();
            (lost, maybe)
        };
        let nobody = "the devices beside it that were read name no neighbours";
        assert_eq!(
            told("col-2"),
            (vec!["SW-D".to_string()], vec![format!("RT-B: {nobody}")])
        );
        assert_eq!(told("col-3"), (vec![], vec![format!("SW-C: {nobody}")]));
    }

    /// A device's name is cleaned wherever it stands, the same in its
    /// facts, its coverage and its changes; a withheld part's line does not
    /// repeat a secret its label held.
    #[test]
    fn a_name_that_holds_a_secret_is_cleaned_everywhere() {
        let d = db("gate-name");
        let c = &d.conn;
        let vault = "fixture-vault-0003";
        let name = format!("SW-{vault}");
        let trunk_step = |seq, rows: Vec<Value>| Step {
            seq,
            step: "show_interfaces_trunk",
            cmd: "show interfaces trunk",
            table: "trunk",
            status: "ok",
            rows,
        };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-1",
            "dev-a",
            "192.0.2.1",
            &name,
            T1,
            &[trunk_step(4, vec![trunk("10,20")])],
        );
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-2",
            "dev-a",
            "192.0.2.1",
            &name,
            T2,
            &[trunk_step(4, vec![])],
        );
        let raw = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert!(
            raw.facts.iter().any(|f| f.device == name)
                && raw.coverage.iter().any(|x| x.device == name),
            "{:?}",
            raw
        );
        let secrets = || redact::Secrets::new(vec![vault.into()]);
        let out = gated(raw.clone(), &secrets()).unwrap();
        let text = serde_json::to_string(&out).unwrap();
        assert!(!text.contains(vault), "{vault} survived: {text}");
        assert!(!out.facts.is_empty() && !out.coverage.is_empty(), "{text}");
        assert_eq!(out.facts[0].device, out.coverage[0].device);

        // A part withheld under a label that holds a secret.
        let mut held = raw;
        held.facts[0].key = "note $9$ab".into();
        held.changes.push(Change {
            kind: "neighbor".into(),
            change: "lost".into(),
            subject: format!("{name} Gi1/0/2 → SW-B"),
            before: "$9$xy".into(),
            after: String::new(),
            devices: vec![name.clone()],
        });
        let out = gated(held, &secrets()).unwrap();
        assert_eq!(out.withheld.len(), 2, "{:?}", out.withheld);
        for line in &out.withheld {
            assert!(!line.contains(vault), "{line}");
        }
    }

    /// A change withheld is still counted: the counts say what changed,
    /// and `withheld` says which of them is not shown.
    #[test]
    fn a_withheld_change_is_still_counted() {
        let change = |subject: &str, after: &str| Change {
            kind: "device".into(),
            change: "new".into(),
            subject: subject.into(),
            before: String::new(),
            after: after.into(),
            devices: vec![subject.into()],
        };
        let changes = vec![change("SW-A", "C9300"), change("SW-B", "note $9$ab")];
        let run = |id: &str| RunRef {
            id: id.into(),
            source: "live".into(),
            at_kind: AtKind::Reply,
        };
        let d = SourcedDiff {
            before: run("col-1"),
            after: run("col-2"),
            cited_to: "command".into(),
            counts: counts(&changes),
            changes,
            facts: vec![],
            not_visited: vec![],
            coverage: vec![],
            withheld: vec![],
            known: vec![],
        };
        let out = gated(d, &redact::Secrets::default()).unwrap();
        assert_eq!(out.changes.len(), 1);
        assert_eq!(out.withheld.len(), 1, "{:?}", out.withheld);
        assert_eq!(
            out.counts
                .iter()
                .find(|n| n.kind == "device")
                .map(|n| n.new),
            Some(2),
            "{:?}",
            out.counts
        );
    }

    /// A table the later run asked for and found empty reads "none found
    /// by" its command and time; one it did not collect reads "not
    /// collected". Neither reads lost.
    #[test]
    fn an_empty_side_says_whether_it_was_asked() {
        let d = db("empty");
        let c = &d.conn;
        let trunk_step = |seq, status: &'static str, rows: Vec<Value>| Step {
            seq,
            step: "show_interfaces_trunk",
            cmd: "show interfaces trunk",
            table: "trunk",
            status,
            rows,
        };
        let arp_step = |seq, status: &'static str, rows: Vec<Value>| Step {
            seq,
            step: "show_ip_arp",
            cmd: "show ip arp",
            table: "arp",
            status,
            rows,
        };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-1",
            "dev-a",
            "192.0.2.1",
            "SW-A",
            T1,
            &[
                trunk_step(4, "ok", vec![trunk("10,20")]),
                arp_step(5, "ok", vec![arp("192.0.2.50")]),
            ],
        );
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        // The trunk table asked and answered with nothing; the ARP table refused.
        device(
            c,
            "col-2",
            "dev-a",
            "192.0.2.1",
            "SW-A",
            T2,
            &[trunk_step(4, "ok", vec![]), arp_step(5, "refused", vec![])],
        );
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        let t = facts_of(&out, "SW-A", "trunk");
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].change, "noneFound");
        assert!(!t[0].before_cite.is_empty() && t[0].after_cite.is_empty());
        let a = facts_of(&out, "SW-A", "arp");
        assert_eq!(a[0].change, "notCollected");
        let cov = |table: &str| {
            out.coverage
                .iter()
                .find(|c| c.table == table)
                .unwrap_or_else(|| panic!("no coverage of {table}: {:?}", out.coverage))
        };
        assert_eq!(
            cov("trunk").after,
            Coverage::RanEmpty {
                command: "show interfaces trunk".into(),
                at: Some(T2 + 4),
                at_kind: AtKind::Reply
            }
        );
        assert_eq!(cov("trunk").before, Coverage::Collected { rows: 1 });
        assert!(
            matches!(&cov("arp").after, Coverage::NotRun { status, .. } if status == "refused"),
            "{:?}",
            cov("arp")
        );
        assert!(
            out.facts.iter().all(|f| f.change != "lost"),
            "{:?}",
            out.facts
        );

        // A table no step of the later run feeds at all is not collected.
        c.execute(
            "DELETE FROM command_log WHERE run_id = 'col-2' AND seq = 4",
            [],
        )
        .unwrap();
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(facts_of(&out, "SW-A", "trunk")[0].change, "notCollected");
        assert_eq!(
            out.coverage
                .iter()
                .find(|c| c.table == "trunk")
                .unwrap()
                .after,
            Coverage::NotPlanned
        );

        // The other way about: a fact the earlier run looked for and did
        // not find is new; one it did not collect is not.
        let out = sourced_diff(c, "col-2", "col-1", &[]).unwrap();
        assert_eq!(facts_of(&out, "SW-A", "trunk")[0].change, "notCollected");
        c.execute("INSERT INTO command_log (run_id, device_id, seq, step_id, cmd, kind, feeds, status, rows, collected_at, ran_at) VALUES ('col-2', 'dev-a', 4, 'show_interfaces_trunk', 'show interfaces trunk', 'command', '[\"trunk\"]', 'ok', 0, 0, 1)", []).unwrap();
        let out = sourced_diff(c, "col-2", "col-1", &[]).unwrap();
        assert_eq!(facts_of(&out, "SW-A", "trunk")[0].change, "new");
    }

    #[test]
    fn runs_of_two_projects_are_not_compared() {
        let d = db("projects");
        let c = &d.conn;
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        open_run(c, "col-2", "p2", "192.0.2.1", false, None, "live").unwrap();
        assert_eq!(
            sourced_diff(c, "col-1", "col-2", &[]).unwrap_err(),
            "Those two runs belong to different projects."
        );
        assert_eq!(
            sourced_diff(c, "col-1", "col-9", &[]).unwrap_err(),
            "That run no longer exists."
        );
        assert_eq!(same_project(c, "col-1", "col-1").unwrap(), "p1");
    }

    /// An import's times are the import's.
    #[test]
    fn an_imported_run_says_its_times_are_the_imports() {
        let d = db("import");
        let c = &d.conn;
        open_run(c, "imp-1", "p1", "", false, None, "import").unwrap();
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        let out = sourced_diff(c, "imp-1", "col-2", &[]).unwrap();
        assert_eq!(
            (out.before.source.as_str(), out.before.at_kind),
            ("import", AtKind::Import)
        );
        assert_eq!(out.after.at_kind, AtKind::Reply);
    }

    /// A keyword secret and a vault value are removed from the facts; a
    /// device whose facts still look as if they hold one is withheld
    /// alone.
    #[test]
    fn each_device_is_made_safe_on_its_own() {
        let d = db("gate");
        let c = &d.conn;
        let iface = |descr: &str| json!({"interface": "Gi1/0/1", "link_status": "up", "protocol_status": "up", "description": descr});
        let step = |rows| Step {
            seq: 4,
            step: "show_interfaces",
            cmd: "show interfaces",
            table: "interface",
            status: "ok",
            rows,
        };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-1",
            "dev-a",
            "192.0.2.1",
            "SW-A",
            T1,
            &[step(vec![iface("uplink")])],
        );
        device(
            c,
            "col-1",
            "dev-b",
            "192.0.2.2",
            "SW-B",
            T1,
            &[step(vec![iface("uplink")])],
        );
        device(
            c,
            "col-1",
            "dev-c",
            "192.0.2.3",
            "SW-C",
            T1,
            &[step(vec![iface("uplink")])],
        );
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-2",
            "dev-a",
            "192.0.2.1",
            "SW-A",
            T2,
            &[step(vec![iface(
                "snmp-server community fixture-kw-0001 RO",
            )])],
        );
        device(
            c,
            "col-2",
            "dev-b",
            "192.0.2.2",
            "SW-B",
            T2,
            &[step(vec![iface("call fixture-vault-0002")])],
        );
        device(
            c,
            "col-2",
            "dev-c",
            "192.0.2.3",
            "SW-C",
            T2,
            &[step(vec![iface("note $9$ab")])],
        );
        let raw = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(
            raw.facts.iter().filter(|f| f.table == "interface").count(),
            3,
            "{:?}",
            raw.facts
        );
        let out = gated(
            raw,
            &redact::Secrets::new(vec!["fixture-vault-0002".into()]),
        )
        .unwrap();
        let text = serde_json::to_string(&out).unwrap();
        for gone in ["fixture-kw-0001", "fixture-vault-0002", "$9$"] {
            assert!(!text.contains(gone), "{gone} survived: {text}");
        }
        assert_eq!(facts_of(&out, "SW-A", "interface").len(), 1);
        assert_eq!(facts_of(&out, "SW-B", "interface").len(), 1);
        assert!(facts_of(&out, "SW-C", "interface").is_empty());
        assert_eq!(
            out.withheld,
            vec!["withheld: SW-C held something that looks like a secret".to_string()]
        );
        // What is left passes the final gate unchanged.
        assert_eq!(
            redact::gate(&text, &redact::Secrets::default()).as_deref(),
            Ok(text.as_str())
        );
    }

    fn started(c: &Connection, run: &str, at: i64, finished: bool) {
        c.execute("UPDATE collection_runs SET started_ms = ?2, finished_ms = ?3, status = 'finished' WHERE id = ?1", params![run, at, finished.then_some(at + 1)]).unwrap();
    }

    /// The timeline lists a project's runs newest first with their marks,
    /// counts each run's changes against the one before it that collected
    /// something, and remembers the counts of finished runs.
    #[test]
    fn the_timeline_counts_each_run_against_the_one_before() {
        let d = db("timeline");
        let c = &d.conn;
        let trunk_step = |seq, allowed: &str| Step {
            seq,
            step: "show_interfaces_trunk",
            cmd: "show interfaces trunk",
            table: "trunk",
            status: "ok",
            rows: vec![trunk(allowed)],
        };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-1",
            "dev-a",
            "192.0.2.1",
            "DIST-1",
            T1,
            &[trunk_step(4, "10,20,30")],
        );
        started(c, "col-1", 1000, true);
        open_run(c, "plan-1", "p1", "192.0.2.1", true, None, "live").unwrap();
        started(c, "plan-1", 2000, true);
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-2",
            "dev-a",
            "192.0.2.1",
            "DIST-1",
            T2,
            &[trunk_step(6, "10,20")],
        );
        started(c, "col-2", 3000, true);
        open_run(c, "other", "p2", "192.0.2.1", false, None, "live").unwrap();
        cdb::write_raw(
            c,
            "col-1",
            "192.0.2.1/004-show-interfaces-trunk.txt",
            "DIST-1# show interfaces trunk",
        )
        .unwrap();
        mark_run(
            c,
            "col-1",
            true,
            true,
            "working before the change",
            &redact::Secrets::default(),
            7,
        )
        .unwrap();

        let memo = CountsMemo::default();
        let t = timeline(|| Ok(c), "p1", &[], &memo, |_| ()).unwrap();
        let ids: Vec<&str> = t.runs.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            ["col-2", "plan-1", "col-1"],
            "newest first, this project's only"
        );
        assert_eq!((t.pinned, t.max_pinned, t.kept_runs), (1, 20, 10));
        let changes = t.runs[0]
            .changes
            .as_ref()
            .expect("the newest run is compared");
        assert_eq!(
            changes.previous, "col-1",
            "the run that only planned is passed over"
        );
        assert_eq!(changes.facts, BTreeMap::from([("changed".to_string(), 1)]));
        assert!(
            t.runs[1].changes.is_none() && t.runs[2].changes.is_none(),
            "nothing to compare a plan or the first run with"
        );
        assert_eq!(
            t.runs[2].mark,
            Some(cdb::RunMark {
                known_good: true,
                pinned: true,
                note: "working before the change".into(),
                marked_at: 7
            })
        );
        assert_eq!(t.runs[0].mark, None);

        // Counted once: the finished pair is not read again.
        c.execute(
            "UPDATE d_trunk SET allowed_vlans = '10,20,30' WHERE run_id = 'col-2'",
            [],
        )
        .unwrap();
        assert_eq!(
            timeline(|| Ok(c), "p1", &[], &memo, |_| ()).unwrap().runs[0].changes,
            Some(changes.clone())
        );
        assert!(
            timeline(|| Ok(c), "p1", &[], &CountsMemo::default(), |_| ())
                .unwrap()
                .runs[0]
                .changes
                .as_ref()
                .unwrap()
                .facts
                .is_empty(),
            "worked out afresh, nothing changed"
        );

        // A run still collecting is counted every time it is asked.
        c.execute(
            "UPDATE collection_runs SET finished_ms = NULL, status = 'running' WHERE id = 'col-2'",
            [],
        )
        .unwrap();
        let memo = CountsMemo::default();
        timeline(|| Ok(c), "p1", &[], &memo, |_| ()).unwrap();
        assert!(memo.0.lock().unwrap().is_empty());
    }

    /// The comparison builds both runs with the project's own link options,
    /// as the run's topology is built: a link entered by hand between a
    /// device both runs have and one only the later run reached is a new
    /// link, and the remembered counts follow a change to that setting.
    #[test]
    fn the_project_s_link_options_are_part_of_the_comparison() {
        let d = db("linkopts");
        let c = &d.conn;
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "DIST-1", T1, &[]);
        started(c, "col-1", 1000, true);
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", "DIST-1", T2, &[]);
        device(c, "col-2", "dev-b", "192.0.2.2", "ACC-1", T2, &[]);
        started(c, "col-2", 2000, true);
        let links_new = |counts: &[Count]| {
            counts
                .iter()
                .find(|k| k.kind == "link")
                .map(|k| k.new)
                .unwrap_or(0)
        };

        assert_eq!(
            links_new(&sourced_diff(c, "col-1", "col-2", &[]).unwrap().counts),
            0,
            "no option, no link"
        );
        let memo = CountsMemo::default();
        let counted = |memo: &CountsMemo| {
            links_new(
                &timeline(|| Ok(c), "p1", &[], memo, |_| ()).unwrap().runs[0]
                    .changes
                    .as_ref()
                    .expect("the later run is compared")
                    .counts,
            )
        };
        assert_eq!(counted(&memo), 0);

        crate::db::set_project_setting(
            c,
            "p1",
            "manualLinks",
            Some(r#"[{"a":"DIST-1","aPort":"Gi1/0/1","b":"ACC-1","bPort":"Gi1/0/2"}]"#),
        )
        .unwrap();
        assert_eq!(
            links_new(&sourced_diff(c, "col-1", "col-2", &[]).unwrap().counts),
            1,
            "the link entered by hand is new in the later run"
        );
        assert_eq!(
            counted(&memo),
            1,
            "a changed setting is counted again, not read from the memo"
        );
        assert_eq!(
            memo.0.lock().unwrap().len(),
            1,
            "counted again, the pair replaces its entry rather than adding one"
        );

        crate::db::set_project_setting(c, "p1", "manualLinks", None).unwrap();
        assert_eq!(counted(&memo), 0);
        assert_eq!(memo.0.lock().unwrap().len(), 1);
    }

    /// A run that collected nothing (failed at its start, or cancelled
    /// before a device) is not what the next run is compared with, and
    /// has no changes of its own: comparing with it would count the whole
    /// estate as new, or lost.
    #[test]
    fn a_run_that_collected_nothing_is_passed_over() {
        let d = db("empty");
        let c = &d.conn;
        let trunk_step = |seq, allowed: &str| Step {
            seq,
            step: "show_interfaces_trunk",
            cmd: "show interfaces trunk",
            table: "trunk",
            status: "ok",
            rows: vec![trunk(allowed)],
        };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-1",
            "dev-a",
            "192.0.2.1",
            "DIST-1",
            T1,
            &[trunk_step(4, "10,20")],
        );
        started(c, "col-1", 1000, true);
        open_run(c, "failed", "p1", "192.0.2.1", false, None, "live").unwrap();
        started(c, "failed", 2000, true);
        c.execute(
            "UPDATE collection_runs SET status = 'failed' WHERE id = 'failed'",
            [],
        )
        .unwrap();
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(
            c,
            "col-2",
            "dev-a",
            "192.0.2.1",
            "DIST-1",
            T2,
            &[trunk_step(6, "10,20")],
        );
        started(c, "col-2", 3000, true);

        let t = timeline(|| Ok(c), "p1", &[], &CountsMemo::default(), |_| ()).unwrap();
        let ids: Vec<&str> = t.runs.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["col-2", "failed", "col-1"]);
        let changes = t.runs[0]
            .changes
            .as_ref()
            .expect("the newest run is compared");
        assert_eq!(
            changes.previous, "col-1",
            "the run that collected nothing is passed over"
        );
        assert!(
            changes.facts.is_empty(),
            "nothing changed: {:?}",
            changes.facts
        );
        assert!(
            t.runs[1].changes.is_none(),
            "a run that collected nothing has no changes: {:?}",
            t.runs[1].changes
        );
    }

    /// A run that was stopped is no state of the network: the run after it
    /// is counted against the last one that ran to its end, and so is the
    /// stopped run itself. Counted against the stopped one, a network that
    /// had not changed was told as hundreds of changes.
    #[test]
    fn changes_are_counted_against_the_last_run_that_ran_to_its_end() {
        let d = db("stopped-between");
        let c = &d.conn;
        let step = |seq, table: &'static str, cmd: &'static str, rows: Vec<Value>| Step {
            seq,
            step: cmd,
            cmd,
            table,
            status: "ok",
            rows,
        };
        let whole = |run: &str, at: i64| {
            open_run(c, run, "p1", "192.0.2.1", false, None, "live").unwrap();
            device(
                c,
                run,
                "dev-a",
                "192.0.2.1",
                "DIST-1",
                at,
                &[
                    step(4, "trunk", "show interfaces trunk", vec![trunk("10,20")]),
                    step(5, "arp", "show ip arp", vec![arp("192.0.2.50")]),
                ],
            );
        };
        whole("col-1", T1);
        started(c, "col-1", 1000, true);
        // Stopped on its second table, twice.
        for (n, run) in ["stopped-1", "stopped-2"].into_iter().enumerate() {
            open_run(c, run, "p1", "192.0.2.1", false, None, "live").unwrap();
            device(
                c,
                run,
                "dev-a",
                "192.0.2.1",
                "DIST-1",
                T1 + 1 + n as i64,
                &[step(
                    4,
                    "trunk",
                    "show interfaces trunk",
                    vec![trunk("10,20")],
                )],
            );
            started(c, run, 2000 + n as i64, true);
            c.execute(
                "UPDATE collection_runs SET status = 'cancelled' WHERE id = ?1",
                [run],
            )
            .unwrap();
        }
        whole("col-2", T2);
        started(c, "col-2", 3000, true);

        let t = timeline(|| Ok(c), "p1", &[], &CountsMemo::default(), |_| ()).unwrap();
        let ids: Vec<&str> = t.runs.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["col-2", "stopped-2", "stopped-1", "col-1"]);
        for r in &t.runs[..3] {
            assert_eq!(r.changes.as_ref().unwrap().previous, "col-1", "{}", r.id);
        }
        let last = t.runs[0].changes.as_ref().unwrap();
        assert!(last.facts.is_empty(), "nothing changed: {:?}", last.facts);
        assert!(last.counts.iter().all(|k| k.new + k.lost + k.changed == 0));
        assert!(t.runs[3].changes.is_none());
    }

    /// A run is counted against the last finished one pointed at the same
    /// scope, whatever ran between them: after a run of one device, the
    /// next run of the whole network has found nothing new. A run with none
    /// of its own scope before it is counted against the newest there is,
    /// and says that it was pointed elsewhere.
    #[test]
    fn a_run_is_counted_against_the_last_one_of_its_own_scope() {
        let d = db("scopes");
        let c = &d.conn;
        let whole = |targets: &str| {
            serde_json::json!({ "targets": targets, "port": 22, "lightOnly": false, "loginClasses": ["switch", "router"],
                "follow": { "maxHops": 3, "maxDevices": 50, "subnetLimit": "192.0.2.0/24" }, "scanSubnets": [] })
        };
        let run = |run: &str, at: i64, scope: serde_json::Value, devices: &[(&str, &str, &str)]| {
            open_run(c, run, "p1", "192.0.2.1", false, None, "live").unwrap();
            for (id, host, name) in devices {
                device(c, run, id, host, name, T1 + at, &[]);
            }
            started(c, run, at, true);
            c.execute(
                "UPDATE collection_runs SET scope = ?2 WHERE id = ?1",
                rusqlite::params![run, scope.to_string()],
            )
            .unwrap();
        };
        let both = [
            ("dev-a", "192.0.2.1", "DIST-1"),
            ("dev-b", "192.0.2.2", "ACC-1"),
        ];
        run("whole-1", 1000, whole("192.0.2.1, 192.0.2.2"), &both);
        run("small", 2000, whole("192.0.2.2"), &both[1..]);
        // The same scope, written another way and with another login.
        let mut again = whole("192.0.2.2 192.0.2.1");
        again["credentialId"] = "cred-other".into();
        run("whole-2", 3000, again, &both);
        run("small-2", 4000, whole("192.0.2.2"), &both[1..]);

        let told = std::cell::RefCell::new(Vec::new());
        let memo = CountsMemo::default();
        let known = listed(c, "p1", &[], &memo).unwrap().timeline;
        assert_eq!(
            known.runs.iter().map(|r| r.pending).collect::<Vec<_>>(),
            [true, true, true, false],
            "listed at once, with what is still to be counted"
        );
        let t = timeline(
            || Ok(c),
            "p1",
            &[],
            &memo,
            |r| told.borrow_mut().push(r.id.clone()),
        )
        .unwrap();
        assert_eq!(
            *told.borrow(),
            ["small-2", "whole-2", "small"],
            "each is told as it is counted, the newest first"
        );
        let against: Vec<_> = t
            .runs
            .iter()
            .map(|r| {
                let c = r.changes.as_ref()?;
                let n: usize = c.counts.iter().map(|k| k.new + k.lost + k.changed).sum();
                Some((c.previous.as_str(), c.scope, n))
            })
            .collect();
        assert_eq!(against[0], Some(("small", Some(ScopeMatch::Same), 0)));
        assert_eq!(against[1], Some(("whole-1", Some(ScopeMatch::Same), 0)));
        let (previous, scope, changes) = against[2].unwrap();
        assert_eq!((previous, scope), ("whole-1", Some(ScopeMatch::Other)));
        assert!(changes > 0, "one of the two devices is not in it");
        assert_eq!(against[3], None);
        assert_eq!(
            listed(c, "p1", &[], &memo).unwrap().timeline,
            t,
            "what was counted is listed at once the next time"
        );
    }

    /// The timeline takes the database for one step at a time and gives it
    /// back between them: the listing, each run read (once, though it is
    /// the later run of one pair and the earlier of the next), and each
    /// pair's sources. A pair already counted does not take it again.
    #[test]
    fn the_timeline_holds_the_database_one_step_at_a_time() {
        struct Held<'a> {
            conn: &'a Connection,
            held: &'a std::cell::Cell<bool>,
        }
        impl std::ops::Deref for Held<'_> {
            type Target = Connection;
            fn deref(&self) -> &Connection {
                self.conn
            }
        }
        impl Drop for Held<'_> {
            fn drop(&mut self) {
                self.held.set(false);
            }
        }
        let d = db("steps");
        let c = &d.conn;
        let trunk_step = |seq, allowed: &str| Step {
            seq,
            step: "show_interfaces_trunk",
            cmd: "show interfaces trunk",
            table: "trunk",
            status: "ok",
            rows: vec![trunk(allowed)],
        };
        for (n, run) in ["col-1", "col-2", "col-3"].into_iter().enumerate() {
            open_run(c, run, "p1", "192.0.2.1", false, None, "live").unwrap();
            device(
                c,
                run,
                "dev-a",
                "192.0.2.1",
                "DIST-1",
                T1 + n as i64 * 1000,
                &[trunk_step(4, "10,20")],
            );
            started(c, run, 1000 * (n as i64 + 1), true);
        }
        let held = std::cell::Cell::new(false);
        let takes = std::cell::Cell::new(0);
        let take = || {
            assert!(!held.get(), "the database was taken while still held");
            held.set(true);
            takes.set(takes.get() + 1);
            Ok::<_, String>(Held {
                conn: c,
                held: &held,
            })
        };
        let memo = CountsMemo::default();
        let t = timeline(take, "p1", &[], &memo, |_| ()).unwrap();
        assert_eq!(t.runs.iter().filter(|r| r.changes.is_some()).count(), 2);
        assert_eq!(
            takes.get(),
            6,
            "the listing, each of the three runs read once, and each of the two pairs cited"
        );
        assert!(!held.get(), "given back at the end");
        timeline(take, "p1", &[], &memo, |_| ()).unwrap();
        assert_eq!(takes.get(), 7, "remembered pairs are not counted again");
    }

    /// A note is made safe before it is kept: a vault secret and a
    /// keyword secret are removed, and the rest of the note stays.
    #[test]
    fn a_runs_note_is_made_safe_before_it_is_kept() {
        let d = db("note");
        let c = &d.conn;
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        let secrets = redact::Secrets::new(vec!["fake-vault-pass-7".into()]);
        let mark = mark_run(
            c,
            "col-1",
            true,
            false,
            "worked; login fake-vault-pass-7\nsnmp-server community fakeCommunity9 RO",
            &secrets,
            1,
        )
        .unwrap()
        .unwrap();
        assert!(mark.note.starts_with("worked; login "), "{}", mark.note);
        assert!(
            !mark.note.contains("fake-vault-pass-7") && !mark.note.contains("fakeCommunity9"),
            "{}",
            mark.note
        );
        assert_eq!(
            cdb::run_marks(c, "p1").unwrap()["col-1"].note,
            mark.note,
            "what is kept is what was made safe"
        );
    }

    /// No tool an assistant is offered, over MCP or in the chat, marks a
    /// run: none is named for it, asking for the window's command by name
    /// is refused and writes nothing, and no module behind the tools calls
    /// what marks one.
    #[test]
    fn no_assistant_tool_reaches_run_mark_set() {
        for t in corelens_mcp::tools::TOOLS {
            assert!(
                !t.name.contains("mark") && !t.name.contains("pin"),
                "{} is offered to assistants",
                t.name
            );
        }
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        {
            let conn = state.db.lock().unwrap();
            open_run(&conn, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        }
        let emit = |_: &crate::mcp::Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let args = serde_json::json!({ "runId": "col-1", "run_id": "col-1", "knownGood": true, "known_good": true, "pinned": true, "note": "x" });
        for source in [
            crate::mcp::Source::Mcp { client: None },
            crate::mcp::Source::Chat {
                provider: "ollama".into(),
                model: "m".into(),
            },
        ] {
            for tool in ["run_mark_set", "run_timeline", "mark_run", "set_run_mark"] {
                let host = crate::mcp::Host {
                    state: &state,
                    templates: None,
                    ssh_port: 22,
                    emit: &emit,
                    changes: None,
                    emit_change: &emit_change,
                    source: source.clone(),
                    app: None,
                };
                let out =
                    tauri::async_runtime::block_on(crate::mcp::execute(&host, tool, args.clone()));
                assert!(out.is_error, "{tool} answered: {}", out.text);
            }
        }
        let marks: i64 = state
            .db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM run_marks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(marks, 0);

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        let mut dirs = vec![
            root.join("src/mcp"),
            root.join("src/ai"),
            root.join("../crates/corelens-mcp/src"),
        ];
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    files.push(p);
                }
            }
        }
        assert!(files.len() > 10, "{files:?}");
        for f in files {
            let text = crate::source_scan::read(&f);
            // Reading marks is allowed; what writes them is not.
            for name in ["run_mark_set", "mark_run", "set_run_mark"] {
                assert!(!text.contains(name), "{} names {name}", f.display());
            }
        }
    }
}

/// The history tool over the simulated campus: a run taken while it
/// worked, marked known-good, and the newest taken after VLAN 30 was
/// removed from DIST-1's port-channel to ACC-3.
#[cfg(test)]
mod history_tests {
    use super::*;
    use corelens_collect::run::{DeviceRun, RunOptions};
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::Arc;

    const T_BASE: u64 = 1_767_225_600_000;
    const T_AFTER: u64 = 1_767_312_000_000;

    fn campus(scenario: Option<&str>, at: u64) -> Vec<DeviceRun> {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut net =
            corelens_sim::Network::load(repo.join("crates/corelens-sim/networks/campus")).unwrap();
        if let Some(s) = scenario {
            net = net.with(&net.scenario(s).unwrap()).unwrap();
        }
        let catalog = corelens_catalog::load_dir(&repo.join("resources/catalog"))
            .unwrap()
            .into_iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap();
        let options = RunOptions {
            engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
                repo.join("resources/templates/ntc"),
            ))),
            ..Default::default()
        };
        net.devices
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
                corelens_collect::reply::device_run_from_replies(
                    &catalog,
                    &d.spec.address,
                    &format!("{}#", d.spec.name),
                    reply,
                    &options,
                    at + i as u64 * 1000,
                )
            })
            .collect()
    }

    /// The window's state with the two campus runs in its database, the
    /// earlier one marked known-good when `marked`.
    fn with_runs(marked: bool) -> (AppState, String, String) {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let (base, after) = {
            let conn = state.db.lock().unwrap();
            let base =
                crate::collection::write_offline_run(&conn, "p1", &campus(None, T_BASE)).unwrap();
            let after = crate::collection::write_offline_run(
                &conn,
                "p1",
                &campus(Some("vlan-missing-on-trunk"), T_AFTER),
            )
            .unwrap();
            conn.execute(
                "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
                params![base, T_BASE as i64],
            )
            .unwrap();
            conn.execute(
                "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
                params![after, T_AFTER as i64],
            )
            .unwrap();
            if marked {
                cdb::set_run_mark(
                    &conn,
                    &base,
                    true,
                    false,
                    "working before the change window",
                    1,
                )
                .unwrap();
            }
            (base, after)
        };
        (state, base, after)
    }

    fn call(state: &AppState, source: crate::mcp::Source, args: Value) -> corelens_mcp::Outcome {
        call_on(state, source, args, 22)
    }

    fn call_on(
        state: &AppState,
        source: crate::mcp::Source,
        args: Value,
        ssh_port: u16,
    ) -> corelens_mcp::Outcome {
        let emit = |_: &crate::mcp::Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let host = crate::mcp::Host {
            state,
            templates: None,
            ssh_port,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source,
            app: None,
        };
        tauri::async_runtime::block_on(crate::mcp::execute(&host, "history", args))
    }

    fn mcp() -> crate::mcp::Source {
        crate::mcp::Source::Mcp { client: None }
    }

    fn answer(out: &corelens_mcp::Outcome) -> Value {
        assert!(!out.is_error, "{}", out.text);
        serde_json::from_str(&out.text).unwrap_or_else(|e| panic!("{e}: {}", out.text))
    }

    fn facts(a: &Value) -> Vec<(String, Value)> {
        a["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| {
                g["facts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(move |f| (g["rank"].as_str().unwrap().to_string(), f.clone()))
            })
            .collect()
    }

    fn column<'a>(f: &'a Value, name: &str) -> Option<&'a Value> {
        f["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["column"] == name)
    }

    /// Each side of a fact cites the device, the command and the time its
    /// reply was read.
    fn cited_on_both_sides(f: &Value, command: &str) {
        for (side, at) in [("before", T_BASE), ("after", T_AFTER)] {
            let cites = f[side].as_array().unwrap();
            let c = cites
                .iter()
                .find(|c| c["command"] == command)
                .unwrap_or_else(|| panic!("{side} not cited to {command}: {f}"));
            assert_eq!(c["device"], f["device"], "{f}");
            let t = c["at"].as_i64().unwrap();
            assert!(
                t >= at as i64 && t < at as i64 + 60_000,
                "{side} at {t}: {f}"
            );
            assert!(c["when"].as_str().unwrap().ends_with("UTC"), "{f}");
        }
    }

    /// From a third-floor host on ACC-3 to the ERP server: DIST-1's
    /// Po13 allowed VLANs come first, then ACC-3's trunk forwarding and
    /// spanning tree, each cited on both sides, in labelled groups.
    #[test]
    fn what_changed_on_the_path_comes_first_and_is_cited_on_both_sides() {
        let (state, base, after) = with_runs(true);
        let a = answer(&call(
            &state,
            mcp(),
            json!({ "op": "what_changed", "from": "10.30.0.21", "to": "10.100.0.20" }),
        ));
        assert_eq!(
            (a["before"]["run"].as_str(), a["before"]["chosen"].as_str()),
            (Some(base.as_str()), Some("knownGood"))
        );
        assert_eq!(a["before"]["note"], "working before the change window");
        assert_eq!(a["after"]["run"], after);
        assert_eq!(
            (a["scope"].as_str(), a["citedTo"].as_str()),
            (Some("path"), Some("command"))
        );
        let on: Vec<&str> = a["path"]["onPath"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(on.first(), Some(&"DIST-1"), "{on:?}");
        assert!(on.contains(&"ACC-3") && on.contains(&"CORE-1"), "{on:?}");
        assert!(
            a["path"]["afterDevices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d == "DIST-2"),
            "the way the third floor goes now: {}",
            a["path"]
        );
        for g in a["groups"].as_array().unwrap() {
            assert!(!g["label"].as_str().unwrap().is_empty(), "{g}");
        }
        assert_eq!(a["groups"][0]["rank"], "onPath");

        let all = facts(&a);
        let (rank, first) = &all[0];
        assert_eq!(rank, "onPath");
        assert_eq!(
            (
                first["device"].as_str(),
                first["table"].as_str(),
                first["key"].as_str()
            ),
            (Some("DIST-1"), Some("trunk"), Some("Po13")),
            "{first}"
        );
        let allowed = column(first, "allowed_vlans").expect("the allowed VLANs changed");
        assert_eq!(
            (allowed["before"].as_str(), allowed["after"].as_str()),
            (Some("10,20,30,99"), Some("10,20,99"))
        );
        cited_on_both_sides(first, "show interfaces trunk");

        // ACC-3 after DIST-1, and nothing of another device between them.
        let devices: Vec<&str> = all
            .iter()
            .map(|(_, f)| f["device"].as_str().unwrap())
            .collect();
        let first_acc3 = devices
            .iter()
            .position(|d| *d == "ACC-3")
            .expect("ACC-3 changed");
        assert!(
            devices[..first_acc3].iter().all(|d| *d == "DIST-1"),
            "{devices:?}"
        );
        let acc3: Vec<&Value> = all
            .iter()
            .filter(|(_, f)| f["device"] == "ACC-3")
            .map(|(_, f)| f)
            .collect();
        assert_eq!(
            (acc3[0]["table"].as_str(), acc3[0]["key"].as_str()),
            (Some("trunk"), Some("Te1/1/3")),
            "{}",
            acc3[0]
        );
        assert_eq!(
            column(acc3[0], "forwarding_vlans")
                .map(|c| (c["before"].as_str(), c["after"].as_str())),
            Some((Some("none"), Some("30")))
        );
        cited_on_both_sides(acc3[0], "show interfaces trunk");
        let stp: Vec<&&Value> = acc3.iter().filter(|f| f["table"] == "stp").collect();
        assert!(!stp.is_empty(), "{acc3:?}");
        assert!(
            acc3.iter().position(|f| f["table"] == "stp").unwrap() == 1,
            "trunk, then spanning tree: {acc3:?}"
        );
        let forwarding = stp
            .iter()
            .find(|f| f["key"].as_str().unwrap().contains("1/1/3") && column(f, "state").is_some())
            .expect("Te1/1/3 now forwards");
        let state_col = column(forwarding, "state").unwrap();
        assert!(
            state_col["after"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .starts_with("f"),
            "{forwarding}"
        );
        for f in &stp {
            for side in ["before", "after"] {
                assert!(
                    f[side].as_array().unwrap().iter().any(|c| c["command"]
                        .as_str()
                        .unwrap()
                        .starts_with("show spanning-tree")
                        && c["at"].is_i64()),
                    "{f}"
                );
            }
        }
        // Every fact shown is cited on each side that holds it.
        for (_, f) in &all {
            let holds = |side: &str| f[side].as_array().is_some_and(|c| !c.is_empty());
            assert!(holds("before") || holds("after"), "{f}");
        }
        // The rest is ranked after the path, and every group is labelled.
        let ranks: Vec<&str> = a["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["rank"].as_str().unwrap())
            .collect();
        assert!(
            ranks
                .windows(2)
                .all(|w| ["onPath", "nextToPath", "elsewhere"]
                    .iter()
                    .position(|r| *r == w[0])
                    < ["onPath", "nextToPath", "elsewhere"]
                        .iter()
                        .position(|r| *r == w[1])),
            "{ranks:?}"
        );
        assert_eq!(a["shown"], a["total"], "the campus fits: {}", a["more"]);
    }

    /// With no run marked and none named, it refuses and says how to go
    /// on; it never takes the run before as the one that worked.
    #[test]
    fn with_no_mark_it_refuses() {
        let (state, base, after) = with_runs(false);
        let out = call(&state, mcp(), json!({ "op": "what_changed" }));
        assert!(
            out.is_error
                && out
                    .text
                    .starts_with("No run is marked as working; mark one or name it."),
            "{}",
            out.text
        );
        // Named, it answers.
        let a = answer(&call(
            &state,
            mcp(),
            json!({ "op": "what_changed", "since": base, "devices": ["dist-1"] }),
        ));
        assert_eq!(
            (a["before"]["chosen"].as_str(), a["after"]["run"].as_str()),
            (Some("named"), Some(after.as_str()))
        );
        assert_eq!(a["groups"][0]["rank"], "named");
        assert!(
            facts(&a).iter().all(|(_, f)| f["device"] == "DIST-1"),
            "{a}"
        );
        // A mark on the newest run alone is not a baseline for it.
        {
            let conn = state.db.lock().unwrap();
            cdb::set_run_mark(&conn, &after, true, false, "", 1).unwrap();
        }
        let out = call(&state, mcp(), json!({ "op": "what_changed" }));
        assert!(
            out.is_error && out.text.starts_with("No run is marked as working"),
            "{}",
            out.text
        );
    }

    /// A keyword secret no vault holds and a vault secret, planted in what
    /// the later run collected, are removed; the facts around them stay.
    #[test]
    fn a_planted_secret_is_removed() {
        let (state, _, after) = with_runs(true);
        {
            let conn = state.db.lock().unwrap();
            let n = conn.execute("UPDATE d_interface SET descr = 'snmp-server community fixture-kw-0001 RO' WHERE run_id = ?1 AND device_id = (SELECT device_id FROM collection_devices WHERE run_id = ?1 AND prompt = 'DIST-1#') AND rowid = (SELECT MIN(rowid) FROM d_interface WHERE run_id = ?1 AND device_id = (SELECT device_id FROM collection_devices WHERE run_id = ?1 AND prompt = 'DIST-1#'))", params![after]).unwrap();
            assert_eq!(n, 1);
            let n = conn.execute(
                "UPDATE d_interface SET descr = ?2 WHERE run_id = ?1 AND rowid = (SELECT MIN(rowid) FROM d_interface WHERE run_id = ?1 AND device_id = (SELECT device_id FROM collection_devices WHERE run_id = ?1 AND prompt = 'ACC-3#'))",
                params![after, format!("uplink {}", crate::mcp::fake_device::PASSWORD)],
            )
            .unwrap();
            assert_eq!(n, 1);
        }
        for args in [
            json!({ "op": "what_changed", "from": "10.30.0.21", "to": "10.100.0.20" }),
            json!({ "op": "what_changed" }),
            json!({ "op": "what_changed", "devices": ["DIST-1", "ACC-3"] }),
        ] {
            let out = call(&state, mcp(), args);
            let a = answer(&out);
            for gone in ["fixture-kw-0001", crate::mcp::fake_device::PASSWORD] {
                assert!(!out.text.contains(gone), "{gone} survived: {}", out.text);
            }
            let descr: Vec<(String, Value)> = facts(&a)
                .into_iter()
                .filter(|(_, f)| f["table"] == "interface" && column(f, "descr").is_some())
                .collect();
            assert!(
                descr.iter().any(|(_, f)| f["device"] == "DIST-1")
                    && descr.iter().any(|(_, f)| f["device"] == "ACC-3"),
                "the changed descriptions are still there: {descr:?}"
            );
        }
    }

    /// The chat is offered the same tool as MCP, and gets the same answer.
    #[test]
    fn the_chat_is_offered_the_tool_mcp_is() {
        let chat: Vec<String> = crate::ai::chat::tool_defs()
            .into_iter()
            .map(|t| t.name)
            .collect();
        let offered: Vec<String> = corelens_mcp::tools::TOOLS
            .iter()
            .map(|t| t.name.to_string())
            .collect();
        assert_eq!(chat, offered);
        assert!(chat.iter().any(|t| t == "history"));
        let t = corelens_mcp::tools::find("history").unwrap();
        assert!(!t.open_world && !t.changes && !t.records && !t.long_running);
        assert!(!crate::licence::DEVICE_TOOLS.contains(&"history"));

        let (state, ..) = with_runs(true);
        let args = json!({ "op": "what_changed", "from": "10.30.0.21", "to": "10.100.0.20" });
        let by_mcp = call(&state, mcp(), args.clone());
        let by_chat = call(
            &state,
            crate::mcp::Source::Chat {
                provider: "ollama".into(),
                model: "m".into(),
            },
            args,
        );
        assert_eq!(answer(&by_mcp), answer(&by_chat));
    }

    /// Local only stops the bridge from answering any tool, this one too.
    #[test]
    fn local_only_refuses_it_over_the_bridge() {
        let (state, ..) = with_runs(true);
        assert!(crate::mcp::refusal(&state, "history").is_none());
        crate::db::set_setting(&state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
        assert!(crate::mcp::refusal(&state, "history").is_some_and(|o| o.is_error));
    }

    /// It reaches no device: a switch at the project's address is asked
    /// nothing, the audit row names no address or command, and nothing in
    /// this module can open a session or send a command.
    #[test]
    fn it_asks_no_device() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let fake = rt.block_on(crate::mcp::fake_device::FakeDevice::start());
        let (state, base, after) = with_runs(true);
        for args in [
            json!({ "op": "list_runs" }),
            json!({ "op": "diff", "before": base, "after": after }),
            json!({ "op": "what_changed", "from": "10.30.0.21", "to": "10.100.0.20" }),
            json!({ "op": "what_changed", "devices": ["SW1", "DIST-1"] }),
        ] {
            call_on(&state, mcp(), args, fake.port);
        }
        assert!(fake.asked_all().is_empty(), "{:?}", fake.asked_all());
        let rows: Vec<(String, String)> = state
            .db
            .lock()
            .unwrap()
            .prepare("SELECT address, command FROM mcp_audit WHERE tool = 'history'")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows.len(), 4);
        assert!(
            rows.iter().all(|(a, c)| a.is_empty() && c.is_empty()),
            "{rows:?}"
        );

        let source = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/timetravel.rs"),
        )
        .unwrap();
        let start = source
            .find("// ------------------------------------------------------------ history tool")
            .unwrap();
        let body = &source[start..start + source[start..].find("#[cfg(test)]").unwrap()];
        for never in [
            "run_show",
            "Instruction",
            "ssh_send",
            "ssh::",
            "terminal::",
            "diagnose::tool",
            "changes::",
            "propose",
            "set_run_mark(",
            "reqwest",
            "ai::",
        ] {
            assert!(
                !body.contains(never),
                "the history tool's module names {never}"
            );
        }
    }

    /// The runs are listed with their marks; a diff compares any two; a
    /// name or a run neither holds is refused with what it could be.
    #[test]
    fn runs_listed_diffed_and_unknown_names_refused() {
        let (state, base, after) = with_runs(true);
        let l = answer(&call(&state, mcp(), json!({ "op": "list_runs" })));
        let runs = l["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        assert_eq!(
            (runs[0]["run"].as_str(), runs[0]["knownGood"].as_bool()),
            (Some(after.as_str()), Some(false))
        );
        assert_eq!(
            (runs[1]["run"].as_str(), runs[1]["knownGood"].as_bool()),
            (Some(base.as_str()), Some(true))
        );
        assert_eq!(runs[1]["note"], "working before the change window");

        let d = answer(&call(
            &state,
            mcp(),
            json!({ "op": "diff", "before": base, "after": after }),
        ));
        assert_eq!(
            (d["op"].as_str(), d["scope"].as_str()),
            (Some("diff"), Some("all"))
        );
        assert!(
            facts(&d)
                .iter()
                .any(|(_, f)| f["device"] == "DIST-1" && f["key"] == "Po13"),
            "{d}"
        );

        let out = call(
            &state,
            mcp(),
            json!({ "op": "what_changed", "devices": ["DIST-9"] }),
        );
        assert!(
            out.is_error && out.text.contains("DIST-9") && out.text.contains("DIST-1"),
            "{}",
            out.text
        );
        let out = call(
            &state,
            mcp(),
            json!({ "op": "what_changed", "from": "ACC-9", "to": "10.100.0.20" }),
        );
        assert!(out.is_error && out.text.contains("ACC-1"), "{}", out.text);
        let out = call(
            &state,
            mcp(),
            json!({ "op": "what_changed", "since": "col-nothing" }),
        );
        assert!(out.is_error && out.text.contains(&base), "{}", out.text);
        let out = call(
            &state,
            mcp(),
            json!({ "op": "what_changed", "since": after }),
        );
        assert!(out.is_error, "{}", out.text);
        let out = call(
            &state,
            mcp(),
            json!({ "op": "what_changed", "from": "10.30.0.21" }),
        );
        assert!(
            out.is_error && out.text.contains("both from and to"),
            "{}",
            out.text
        );
        let out = call(&state, mcp(), json!({ "op": "drop_runs" }));
        assert!(out.is_error, "{}", out.text);
        let out = call(
            &state,
            mcp(),
            json!({ "op": "list_runs", "sql": "DELETE FROM collection_runs" }),
        );
        assert!(out.is_error, "{}", out.text);
        let left: i64 = state
            .db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM collection_runs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 2);
    }

    /// The window's what_changed is the tool's: for a run, against the
    /// newest earlier run marked working, the same answer the tool gives
    /// for every device; with no mark it refuses as the tool does, and a
    /// run that only planned its commands or is another project's is
    /// refused with why.
    #[test]
    fn the_windows_what_changed_is_the_tools() {
        let (state, base, after) = with_runs(true);
        let window =
            serde_json::to_value(what_changed_in(&state, None, "p1", &after, None).unwrap())
                .unwrap();
        let tool = answer(&call(
            &state,
            mcp(),
            json!({ "op": "what_changed", "at": after }),
        ));
        assert_eq!(window, tool);
        assert_eq!(
            (
                window["before"]["run"].as_str(),
                window["before"]["chosen"].as_str()
            ),
            (Some(base.as_str()), Some("knownGood"))
        );
        assert_eq!(window["before"]["note"], "working before the change window");
        assert_eq!(
            (window["after"]["run"].as_str(), window["scope"].as_str()),
            (Some(after.as_str()), Some("all"))
        );
        let named =
            serde_json::to_value(what_changed_in(&state, None, "p1", &after, Some(&base)).unwrap())
                .unwrap();
        assert_eq!(named["before"]["chosen"], "named");

        let err = what_changed_in(&state, None, "p1", &base, None).unwrap_err();
        assert_eq!(err, NO_BASELINE, "nothing marked before the earliest run");
        let err = what_changed_in(&state, None, "p2", &after, None).unwrap_err();
        assert!(
            err.contains("is not a collection run of the open project"),
            "{err}"
        );
        {
            let conn = state.db.lock().unwrap();
            cdb::open_run(&conn, "col-plan", "p1", "192.0.2.1", true, None, "live").unwrap();
            conn.execute("UPDATE collection_runs SET started_ms = ?1, status = 'finished' WHERE id = 'col-plan'", params![(T_AFTER + 60_000) as i64]).unwrap();
        }
        let err = what_changed_in(&state, None, "p1", "col-plan", None).unwrap_err();
        assert!(err.contains("only planned its commands"), "{err}");

        let (state, _, after) = with_runs(false);
        assert_eq!(
            what_changed_in(&state, None, "p1", &after, None).unwrap_err(),
            NO_BASELINE
        );
    }

    /// Past its budget an answer keeps the most relevant and says how to
    /// narrow it.
    #[test]
    fn a_long_answer_keeps_the_most_relevant_and_says_how_to_narrow() {
        let (state, base, after) = with_runs(true);
        let (b, a) = {
            let conn = state.db.lock().unwrap();
            let runs = cdb::list_runs(&conn, "p1").unwrap();
            (
                side_of(
                    runs.iter().find(|r| r.id == base).unwrap(),
                    Some("knownGood"),
                    None,
                ),
                side_of(runs.iter().find(|r| r.id == after).unwrap(), None, None),
            )
        };
        let full = compared(
            &state,
            None,
            "what_changed",
            b.clone(),
            a.clone(),
            Scope::Path("10.30.0.21".into(), "10.100.0.20".into()),
            &redact::Secrets::default(),
            ANSWER_BUDGET,
        )
        .unwrap();
        let short = compared(
            &state,
            None,
            "what_changed",
            b,
            a,
            Scope::Path("10.30.0.21".into(), "10.100.0.20".into()),
            &redact::Secrets::default(),
            7_000,
        )
        .unwrap();
        assert!(
            short.shown > 0 && short.shown < short.total,
            "{} of {}",
            short.shown,
            short.total
        );
        assert_eq!(short.total, full.total);
        assert!(
            short
                .more
                .as_deref()
                .is_some_and(|m| m.contains("Narrow with devices")),
            "{:?}",
            short.more
        );
        let first = |x: &HistoryAnswer| x.groups[0].facts[0].clone();
        assert_eq!(first(&short), first(&full));
        assert!(serde_json::to_string(&short).unwrap().len() <= 7_000);
    }
}
