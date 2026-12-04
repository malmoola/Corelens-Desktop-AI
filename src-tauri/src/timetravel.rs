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
//!   "lost" or "new", and so is what only that device reported;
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
}

fn run_ref(conn: &Connection, id: &str) -> Result<Option<(String, RunRef)>, String> {
    let row: Option<(String, String)> = conn.query_row("SELECT project_id, source FROM collection_runs WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(|e| e.to_string())?;
    Ok(row.map(|(project, source)| {
        let at_kind = if source == "import" { AtKind::Import } else { AtKind::Reply };
        (project, RunRef { id: id.to_string(), source, at_kind })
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
fn cites(conn: &Connection, run: &str, device_id: &str, table: &str) -> Result<Vec<CommandCite>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    if !cdb::TABLES.iter().any(|(t, _)| *t == table) {
        return Ok(Vec::new());
    }
    let seqs: Vec<Option<i64>> = conn
        .prepare(&format!("SELECT DISTINCT command_seq FROM d_{table} WHERE run_id = ?1 AND device_id = ?2 ORDER BY command_seq"))
        .and_then(|mut s| s.query_map(params![run, device_id], |r| r.get(0)).and_then(|rows| rows.collect()))
        .map_err(err)?;
    let log = cdb::list_log(conn, run, Some(device_id)).map_err(err)?;
    let cite = |l: &cdb::LogEntry| CommandCite { run: run.into(), device_id: device_id.into(), command: l.cmd.clone(), seq: l.seq, at: l.ran_at };
    let mut out: Vec<CommandCite> = seqs.iter().flatten().filter_map(|seq| log.iter().find(|l| l.seq == *seq)).map(cite).collect();
    if out.is_empty() {
        // Rows written before each kept its log line: the steps that fed
        // the table and were answered.
        out = log.iter().filter(|l| l.kind != "probe" && l.status == "ok" && l.feeds.iter().any(|f| f == table)).map(cite).collect();
    }
    Ok(out)
}

fn rows_in(devices: &[corelens_topology::DeviceIn], ids: &[String], table: &str) -> usize {
    devices.iter().filter(|d| ids.contains(&d.device_id)).map(|d| d.rows(table).len()).sum()
}

/// A side's coverage of a device's table: its first id that says more
/// than that nothing feeds it.
fn coverage_of(conn: &Connection, run: &str, ids: &[String], table: &str, catalogs: &[corelens_catalog::Catalog]) -> Result<Coverage, String> {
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
fn addresses_of(graph: &corelens_topology::Graph, devices: &[corelens_topology::DeviceIn], ids: &[String]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for d in devices.iter().filter(|d| ids.contains(&d.device_id)) {
        out.insert(d.host.clone());
    }
    for n in graph.nodes.iter().filter(|n| n.device_ids.iter().any(|d| ids.contains(d))) {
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
    let mut out: BTreeMap<String, String> = cdb::left_out(conn, run).map_err(err)?.not_followed.into_iter().map(|n| (n.address, n.reason)).collect();
    for d in cdb::list_devices(conn, run).map_err(err)? {
        // The devices the topology leaves out for the same reason.
        if let (Some(failure), None) = (&d.failure, &d.os) {
            out.entry(d.host.clone()).or_insert_with(|| format!("it could not be collected: {failure}"));
        }
    }
    Ok(out)
}

fn counts(changes: &[Change]) -> Vec<Count> {
    ["device", "link", "neighbor", "routing_neighbor", "route", "overlay"]
        .into_iter()
        .map(|kind| {
            let of = |c: &str| changes.iter().filter(|x| x.kind == kind && x.change == c).count();
            Count { kind: kind.into(), new: of("new"), lost: of("lost"), changed: of("changed") }
        })
        .collect()
}

/// `before` and `after` compared, with sources, not-visited devices and
/// coverage. Both runs must belong to one project.
pub fn sourced_diff(conn: &Connection, before: &str, after: &str, catalogs: &[corelens_catalog::Catalog]) -> Result<SourcedDiff, String> {
    let (before, after) = (before.trim(), after.trim());
    same_project(conn, before, after)?;
    let (_, b_ref) = run_ref(conn, before)?.ok_or("The earlier run no longer exists.")?;
    let (_, a_ref) = run_ref(conn, after)?.ok_or("That run no longer exists.")?;
    let err = |e: rusqlite::Error| e.to_string();
    let (bi, ai) = (cdb::topology_input(conn, before).map_err(err)?, cdb::topology_input(conn, after).map_err(err)?);
    let (gb, ga) = (corelens_topology::build(&bi), corelens_topology::build(&ai));
    let ids = corelens_topology::diff::device_ids(&Side { graph: &gb, devices: &bi }, &Side { graph: &ga, devices: &ai });
    let base = corelens_topology::diff::diff(Side { graph: &gb, devices: &bi }, Side { graph: &ga, devices: &ai });

    // Devices one run has and the other did not visit.
    let (b_unvisited, a_unvisited) = (unvisited(conn, before)?, unvisited(conn, after)?);
    let mut not_visited = Vec::new();
    let mut changes = base.changes;
    for c in changes.iter_mut().filter(|c| c.kind == "device" && (c.change == "lost" || c.change == "new")) {
        let none = (Vec::new(), Vec::new());
        let (bids, aids) = ids.get(&c.subject).unwrap_or(&none);
        let (run, side, known, left) = if c.change == "lost" { (after, "after", addresses_of(&gb, &bi, bids), &a_unvisited) } else { (before, "before", addresses_of(&ga, &ai, aids), &b_unvisited) };
        if let Some((address, reason)) = known.iter().find_map(|a| left.get(a).map(|r| (a.clone(), r.clone()))) {
            not_visited.push(NotVisited { device: c.subject.clone(), run: run.into(), side: side.into(), address, reason });
            c.change = "notVisited".into();
        }
    }
    // What a device not visited reported, or what only it could have
    // reported, is not visited with it: its neighbours, routing
    // neighbours, routes, and the links and overlays it is an end of.
    let unvisited_on = |side: &str| -> BTreeSet<&str> { not_visited.iter().filter(|n| n.side == side).map(|n| n.device.as_str()).collect() };
    let (gone_after, gone_before) = (unvisited_on("after"), unvisited_on("before"));
    for c in changes.iter_mut() {
        let on = match c.change.as_str() {
            "lost" => &gone_after,
            "new" => &gone_before,
            _ => continue,
        };
        if c.devices.iter().any(|d| on.contains(d.as_str())) {
            c.change = "notVisited".into();
        }
    }

    // Each fact with the commands on each side, and why a side is empty.
    let mut cite_cache: BTreeMap<(bool, String, String), Vec<CommandCite>> = BTreeMap::new();
    let mut cover: BTreeMap<(String, String), TableCoverage> = BTreeMap::new();
    let mut facts = Vec::with_capacity(base.facts.len());
    for FactChange { device, table, key, change, columns } in base.facts {
        let none = (Vec::new(), Vec::new());
        let (bids, aids) = ids.get(&device).unwrap_or(&none);
        let (b_rows, a_rows) = (rows_in(&bi, bids, &table), rows_in(&ai, aids, &table));
        let mut change = change;
        if b_rows == 0 || a_rows == 0 {
            let k = (device.clone(), table.clone());
            if !cover.contains_key(&k) {
                let side = |run: &str, ids: &[String], rows: usize| -> Result<Coverage, String> { if rows > 0 { Ok(Coverage::Collected { rows: rows as i64 }) } else { coverage_of(conn, run, ids, &table, catalogs) } };
                cover.insert(k.clone(), TableCoverage { device: device.clone(), table: table.clone(), before: side(before, bids, b_rows)?, after: side(after, aids, a_rows)? });
            }
            let tc = &cover[&k];
            let empty = if change == "lost" && a_rows == 0 { Some(&tc.after) } else if change == "new" && b_rows == 0 { Some(&tc.before) } else { None };
            change = match empty {
                Some(Coverage::RanEmpty { .. }) if change == "lost" => "noneFound".into(),
                // A fact the earlier run's command looked for and did not find is new.
                Some(Coverage::RanEmpty { .. } | Coverage::Collected { .. }) | None => change,
                Some(_) => "notCollected".into(),
            };
        }
        let mut cited = |is_after: bool, run: &str, ids: &[String], rows: usize| -> Result<Vec<CommandCite>, String> {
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
        facts.push(SourcedFact { device, table, key, change, columns, before_cite, after_cite });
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
fn clean(label: &str, fallback: &str, strings: Vec<&mut String>, secrets: &redact::Secrets) -> Option<String> {
    let texts: Vec<String> = strings.iter().map(|s| s.to_string()).collect();
    let parts: Vec<(&str, &str)> = texts.iter().map(|t| (label, t.as_str())).collect();
    let out = redact::gate_sections(&parts, secrets);
    if out.iter().any(|s| s.withheld) {
        return Some(format!("withheld: {} held something that looks like a secret", safe_label(label, fallback, secrets)));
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
        Coverage::Failed { command, status, error } => [Some(command), Some(status), error.as_mut()].into_iter().flatten().collect(),
        Coverage::NotRun { command, status, reason } => [command.as_mut(), Some(status), reason.as_mut()].into_iter().flatten().collect(),
    }
}

/// The comparison made safe to hand on: each device's facts and coverage,
/// its name among them, as one part, each change and each device not
/// visited as one part. A part that cannot be made safe is left out and
/// said so in `withheld`; the counts still count it. What is assembled
/// then passes the gate whole, and is refused unless it passes unchanged.
pub fn gated(mut d: SourcedDiff, secrets: &redact::Secrets) -> Result<SourcedDiff, String> {
    let mut withheld = Vec::new();
    let devices: BTreeSet<String> = d.facts.iter().map(|f| f.device.clone()).chain(d.coverage.iter().map(|c| c.device.clone())).collect();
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
    d.changes.retain_mut(|c| match clean(&c.subject.clone(), "a change", vec![&mut c.subject, &mut c.before, &mut c.after], secrets) {
        Some(line) => {
            withheld.push(line);
            false
        }
        None => true,
    });
    d.not_visited.retain_mut(|n| match clean(&n.device.clone(), "a device not visited", vec![&mut n.device, &mut n.address, &mut n.reason], secrets) {
        Some(line) => {
            withheld.push(line);
            false
        }
        None => true,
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
#[tauri::command(async)]
pub fn run_diff(app: tauri::AppHandle, state: State<'_, AppState>, before: String, after: String) -> Result<SourcedDiff, String> {
    let catalogs = corelens_catalog::load_dir(&crate::collection::catalog_dir(&app)?).map_err(|e| format!("The discovery catalogs could not be read: {e}"))?;
    // Read before the database is held: it holds the database itself.
    let secrets = crate::mcp::vault_secrets(&state);
    let diff = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let project = same_project(&conn, &before, &after)?;
        crate::commands::not_another_project(&state, &project)?;
        sourced_diff(&conn, &before, &after, catalogs.as_slice())?
    };
    gated(diff, &secrets)
}

/// What changed between a run and the one before it, counted.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChangeCounts {
    /// The run this one is compared with: the newest older run of the
    /// project that collected something.
    pub previous: String,
    /// New, lost and changed per kind, as `run_diff` counts them.
    pub counts: Vec<Count>,
    /// How many facts changed, by how they changed (`new`, `lost`,
    /// `changed`, `noneFound`, `notCollected`).
    pub facts: BTreeMap<String, usize>,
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
    pub devices: i64,
    /// What the engineer marked it, if anything.
    pub mark: Option<cdb::RunMark>,
    /// Against the run before it that collected something; none for the
    /// first such run, a run that only planned its commands and a run that
    /// found no device.
    pub changes: Option<ChangeCounts>,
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

/// Change counts already worked out, by (previous run, run). Only pairs
/// of finished runs are kept: a run still collecting can still change.
#[derive(Default)]
pub struct CountsMemo(std::sync::Mutex<std::collections::HashMap<(String, String), ChangeCounts>>);

fn change_counts(conn: &Connection, previous: &str, run: &str, catalogs: &[corelens_catalog::Catalog]) -> Result<ChangeCounts, String> {
    let d = sourced_diff(conn, previous, run, catalogs)?;
    let mut facts = BTreeMap::new();
    for f in &d.facts {
        *facts.entry(f.change.clone()).or_insert(0) += 1;
    }
    Ok(ChangeCounts { previous: previous.to_string(), counts: d.counts, facts })
}

/// The project's runs with their marks, and each run's changes against
/// the run before it, worked out when asked and remembered in `memo`.
/// `db` gives the database for one step at a time: the listing, then each
/// pair of runs compared, so a long first count does not keep every other
/// command waiting for the database.
pub fn timeline<G: std::ops::Deref<Target = Connection>>(db: impl Fn() -> Result<G, String>, project_id: &str, catalogs: &[corelens_catalog::Catalog], memo: &CountsMemo) -> Result<Timeline, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let (runs, mut marks) = {
        let conn = db()?;
        (cdb::list_runs(&conn, project_id).map_err(err)?, cdb::run_marks(&conn, project_id).map_err(err)?)
    };
    let pinned = marks.values().filter(|m| m.pinned).count();
    // A run that only planned, or that found no device (failed at its
    // start, cancelled before one), is no baseline and has no changes.
    let collected = |r: &cdb::RunSummary| !r.plan_only && r.devices > 0;
    let mut out = Vec::with_capacity(runs.len());
    for (i, r) in runs.iter().enumerate() {
        let previous = if collected(r) { runs[i + 1..].iter().find(|p| collected(p)) } else { None };
        let changes = match previous {
            None => None,
            Some(p) => {
                let key = (p.id.clone(), r.id.clone());
                let known = memo.0.lock().map_err(|e| e.to_string())?.get(&key).cloned();
                match known {
                    Some(c) => Some(c),
                    None => {
                        let c = change_counts(&*db()?, &p.id, &r.id, catalogs)?;
                        if p.finished_ms.is_some() && r.finished_ms.is_some() {
                            memo.0.lock().map_err(|e| e.to_string())?.insert(key, c.clone());
                        }
                        Some(c)
                    }
                }
            }
        };
        out.push(TimelineRun {
            id: r.id.clone(),
            started_ms: r.started_ms,
            finished_ms: r.finished_ms,
            status: r.status.clone(),
            source: r.source.clone(),
            plan_only: r.plan_only,
            devices: r.devices,
            mark: marks.remove(&r.id),
            changes,
        });
    }
    Ok(Timeline { runs: out, pinned, max_pinned: cdb::MAX_PINNED_RUNS, kept_runs: cdb::RAW_KEPT_RUNS })
}

/// Marks a run, its note made safe first: what the gate removes is not
/// kept, and a note that still looks as if it holds a secret is refused.
pub fn mark_run(conn: &Connection, run_id: &str, known_good: bool, pinned: bool, note: &str, secrets: &redact::Secrets, at: i64) -> Result<Option<cdb::RunMark>, String> {
    let note = redact::gate(note, secrets).map_err(|_| "That note still looked as if it held a password, key or community string after removing them, so the run was not marked.".to_string())?;
    cdb::set_run_mark(conn, run_id.trim(), known_good, pinned, &note, at)
}

/// Marks a run of the open project known-good, pinned, or neither, with
/// a note. The window's own command: no assistant's tool reaches it.
#[tauri::command(async)]
pub fn run_mark_set(state: State<'_, AppState>, run_id: String, known_good: bool, pinned: bool, note: Option<String>) -> Result<Option<cdb::RunMark>, String> {
    // Read before the database is held: it holds the database itself.
    let secrets = crate::mcp::vault_secrets(&state);
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let project = cdb::run_project(&conn, run_id.trim()).map_err(|e| e.to_string())?.ok_or("That collection run no longer exists.")?;
    crate::commands::not_another_project(&state, &project)?;
    mark_run(&conn, &run_id, known_good, pinned, note.as_deref().unwrap_or(""), &secrets, crate::db::now_ms())
}

/// The open project's runs, their marks, and what changed in each.
#[tauri::command(async)]
pub fn run_timeline(app: tauri::AppHandle, state: State<'_, AppState>, project_id: String) -> Result<Timeline, String> {
    static MEMO: std::sync::OnceLock<CountsMemo> = std::sync::OnceLock::new();
    crate::commands::not_another_project(&state, &project_id)?;
    let catalogs = corelens_catalog::load_dir(&crate::collection::catalog_dir(&app)?).map_err(|e| format!("The discovery catalogs could not be read: {e}"))?;
    timeline(|| state.db.lock().map_err(|e| e.to_string()), project_id.trim(), catalogs.as_slice(), MEMO.get_or_init(CountsMemo::default))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cdb::{open_run, set_left_out, write_device, write_log, write_row, LeftOut, LogEntry, NotFollowed, Source};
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
        let dir = std::env::temp_dir().join(format!("cv-timetravel-{name}-{}-{}", std::process::id(), crate::db::now_ms()));
        let conn = crate::db::open(&dir.join("corelens.db")).unwrap();
        for p in ["p1", "p2"] {
            conn.execute("INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, 'P', 0, 0)", [p]).unwrap();
        }
        Db { conn, dir }
    }

    #[allow(clippy::too_many_arguments)] // one command log line, as written
    fn line(device: &str, seq: i64, step: &str, cmd: &str, feeds: &[&str], status: &str, rows: i64, at: i64, error: Option<&str>) -> LogEntry {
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

    fn device(c: &Connection, run: &str, dev: &str, host: &str, name: &str, at: i64, steps: &[Step]) {
        write_device(c, run, dev, host, Some("cisco_ios"), Some("switch"), &[], "", &format!("{name}#"), None, &[], None, &[], None).unwrap();
        let version = Step { seq: 1, step: "show_version", cmd: "show version", table: "device", status: "ok", rows: vec![json!({"hostname": name, "serial": format!("FAKE-{name}")})] };
        for s in std::iter::once(&version).chain(steps) {
            write_log(c, run, dev, s.seq, &line(dev, s.seq, s.step, s.cmd, &[s.table], s.status, s.rows.len() as i64, at + s.seq, None)).unwrap();
            for v in &s.rows {
                write_row(c, run, dev, Source { step_id: s.step, seq: s.seq, ran_at: Some(at + s.seq) }, &normalise(s.table, v)).unwrap();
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
        d.facts.iter().filter(|f| f.device == device && f.table == table).collect()
    }

    /// A trunk whose allowed VLANs changed is cited to the command on
    /// each side, with the time each reply arrived.
    #[test]
    fn a_changed_fact_cites_its_command_and_time_on_each_side() {
        let d = db("cite");
        let c = &d.conn;
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "DIST-1", T1, &[Step { seq: 4, step: "show_interfaces_trunk", cmd: "show interfaces trunk", table: "trunk", status: "ok", rows: vec![trunk("10,20,30")] }]);
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", "DIST-1", T2, &[Step { seq: 6, step: "show_interfaces_trunk", cmd: "show interfaces trunk", table: "trunk", status: "ok", rows: vec![trunk("10,20")] }]);
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(out.cited_to, "command");
        let f = facts_of(&out, "DIST-1", "trunk");
        assert_eq!(f.len(), 1, "{:?}", out.facts);
        assert_eq!((f[0].key.as_str(), f[0].change.as_str()), ("Po13", "changed"));
        assert_eq!(f[0].before_cite, vec![CommandCite { run: "col-1".into(), device_id: "dev-a".into(), command: "show interfaces trunk".into(), seq: 4, at: Some(T1 + 4) }]);
        assert_eq!(f[0].after_cite, vec![CommandCite { run: "col-2".into(), device_id: "dev-a".into(), command: "show interfaces trunk".into(), seq: 6, at: Some(T2 + 6) }]);
        assert_eq!((out.before.at_kind, out.after.at_kind), (AtKind::Reply, AtKind::Reply));
        assert!(out.coverage.is_empty() && out.not_visited.is_empty());
    }

    /// A device the later run left out, with its reason, is not visited:
    /// no device lost, no fact of it lost.
    #[test]
    fn a_device_the_later_run_left_out_is_not_visited() {
        let d = db("left-out");
        let c = &d.conn;
        let arp_step = |seq, ip: &str| Step { seq, step: "show_ip_arp", cmd: "show ip arp", table: "arp", status: "ok", rows: vec![arp(ip)] };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "SW-A", T1, &[arp_step(3, "192.0.2.50")]);
        device(c, "col-1", "dev-b", "192.0.2.2", "SW-B", T1, &[arp_step(3, "192.0.2.60")]);
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", "SW-A", T2, &[arp_step(3, "192.0.2.50")]);
        set_left_out(c, "col-2", &LeftOut { device_limit: Some(1), not_followed: vec![NotFollowed { address: "192.0.2.2".into(), reason: "the limit of 1 device was reached".into() }] }).unwrap();
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(
            out.not_visited,
            vec![NotVisited { device: "SW-B".into(), run: "col-2".into(), side: "after".into(), address: "192.0.2.2".into(), reason: "the limit of 1 device was reached".into() }]
        );
        let sw_b: Vec<&Change> = out.changes.iter().filter(|c| c.kind == "device").collect();
        assert_eq!(sw_b.len(), 1);
        assert_eq!((sw_b[0].subject.as_str(), sw_b[0].change.as_str()), ("SW-B", "notVisited"));
        assert!(out.counts.iter().all(|n| n.lost == 0), "{:?}", out.counts);
        assert!(out.facts.iter().all(|f| f.change != "lost" && f.device != "SW-B"), "{:?}", out.facts);

        // Without the reason it is lost, as the comparison has it.
        c.execute("UPDATE collection_runs SET left_out = NULL WHERE id = 'col-2'", []).unwrap();
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert!(out.not_visited.is_empty());
        assert!(out.changes.iter().any(|c| c.kind == "device" && c.subject == "SW-B" && c.change == "lost"));

        // A device the earlier run could not collect is not new in the later one.
        open_run(c, "col-3", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-3", "dev-a", "192.0.2.1", "SW-A", T1, &[arp_step(3, "192.0.2.50")]);
        write_device(c, "col-3", "dev-b", "192.0.2.2", None, None, &[], "", "", None, &[], Some("authentication failed"), &[], None).unwrap();
        let out = sourced_diff(c, "col-3", "col-1", &[]).unwrap();
        assert_eq!(out.not_visited.len(), 1, "{:?}", out.not_visited);
        assert_eq!((out.not_visited[0].side.as_str(), out.not_visited[0].reason.as_str()), ("before", "it could not be collected: authentication failed"));
        assert!(out.changes.iter().any(|c| c.subject == "SW-B" && c.change == "notVisited"));
        assert!(out.counts.iter().all(|n| n.new == 0), "{:?}", out.counts);
    }

    /// A device not visited has none of its own changes lost or new: its
    /// neighbours, its routes and the link only it reported are not
    /// visited either, and none is counted.
    #[test]
    fn a_device_not_visited_has_none_of_its_changes_lost_or_new() {
        let d = db("not-visited-own");
        let c = &d.conn;
        let arp_step = |seq, ip: &str| Step { seq, step: "show_ip_arp", cmd: "show ip arp", table: "arp", status: "ok", rows: vec![arp(ip)] };
        let sw_b_steps = || {
            vec![
                arp_step(3, "192.0.2.60"),
                Step { seq: 4, step: "show_cdp_neighbors_detail", cmd: "show cdp neighbors detail", table: "neighbor", status: "ok", rows: vec![json!({"local_interface": "GigabitEthernet1/0/2", "neighbor": "SW-A", "neighbor_interface": "GigabitEthernet1/0/1"})] },
                Step { seq: 5, step: "show_ip_route", cmd: "show ip route", table: "route", status: "ok", rows: vec![json!({"network": "10.0.0.0", "mask": "8", "protocol": "O", "nexthop_ip": "192.0.2.1", "nexthop_if": "Vlan10"})] },
            ]
        };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "SW-A", T1, &[arp_step(3, "192.0.2.50")]);
        device(c, "col-1", "dev-b", "192.0.2.2", "SW-B", T1, &sw_b_steps());
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", "SW-A", T2, &[arp_step(3, "192.0.2.50")]);

        // Without a reason, the device and what it reported are lost.
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        for kind in ["device", "neighbor", "route", "link"] {
            assert!(out.changes.iter().any(|x| x.kind == kind && x.change == "lost"), "no {kind} lost: {:?}", out.changes);
        }

        // With the reason, none of it is lost and none is counted.
        set_left_out(c, "col-2", &LeftOut { device_limit: Some(1), not_followed: vec![NotFollowed { address: "192.0.2.2".into(), reason: "the limit of 1 device was reached".into() }] }).unwrap();
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(out.not_visited.len(), 1, "{:?}", out.not_visited);
        assert!(out.changes.iter().all(|x| x.change != "lost"), "{:?}", out.changes);
        for kind in ["device", "neighbor", "route", "link"] {
            assert!(out.changes.iter().any(|x| x.kind == kind && x.change == "notVisited"), "no {kind} not visited: {:?}", out.changes);
        }
        assert!(out.counts.iter().all(|n| n.lost == 0 && n.new == 0), "{:?}", out.counts);

        // The other way about: a device the earlier run could not collect.
        open_run(c, "col-3", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-3", "dev-a", "192.0.2.1", "SW-A", T1, &[arp_step(3, "192.0.2.50")]);
        write_device(c, "col-3", "dev-b", "192.0.2.2", None, None, &[], "", "", None, &[], Some("authentication failed"), &[], None).unwrap();
        let out = sourced_diff(c, "col-3", "col-1", &[]).unwrap();
        assert!(out.changes.iter().all(|x| x.change != "new"), "{:?}", out.changes);
        assert!(out.changes.iter().any(|x| x.kind == "route" && x.change == "notVisited"), "{:?}", out.changes);
        assert!(out.counts.iter().all(|n| n.lost == 0 && n.new == 0), "{:?}", out.counts);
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
        let trunk_step = |seq, rows: Vec<Value>| Step { seq, step: "show_interfaces_trunk", cmd: "show interfaces trunk", table: "trunk", status: "ok", rows };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", &name, T1, &[trunk_step(4, vec![trunk("10,20")])]);
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", &name, T2, &[trunk_step(4, vec![])]);
        let raw = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert!(raw.facts.iter().any(|f| f.device == name) && raw.coverage.iter().any(|x| x.device == name), "{:?}", raw);
        let secrets = || redact::Secrets::new(vec![vault.into()]);
        let out = gated(raw.clone(), &secrets()).unwrap();
        let text = serde_json::to_string(&out).unwrap();
        assert!(!text.contains(vault), "{vault} survived: {text}");
        assert!(!out.facts.is_empty() && !out.coverage.is_empty(), "{text}");
        assert_eq!(out.facts[0].device, out.coverage[0].device);

        // A part withheld under a label that holds a secret.
        let mut held = raw;
        held.facts[0].key = "note $9$ab".into();
        held.changes.push(Change { kind: "neighbor".into(), change: "lost".into(), subject: format!("{name} Gi1/0/2 → SW-B"), before: "$9$xy".into(), after: String::new(), devices: vec![name.clone()] });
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
        let change = |subject: &str, after: &str| Change { kind: "device".into(), change: "new".into(), subject: subject.into(), before: String::new(), after: after.into(), devices: vec![subject.into()] };
        let changes = vec![change("SW-A", "C9300"), change("SW-B", "note $9$ab")];
        let run = |id: &str| RunRef { id: id.into(), source: "live".into(), at_kind: AtKind::Reply };
        let d = SourcedDiff { before: run("col-1"), after: run("col-2"), cited_to: "command".into(), counts: counts(&changes), changes, facts: vec![], not_visited: vec![], coverage: vec![], withheld: vec![] };
        let out = gated(d, &redact::Secrets::default()).unwrap();
        assert_eq!(out.changes.len(), 1);
        assert_eq!(out.withheld.len(), 1, "{:?}", out.withheld);
        assert_eq!(out.counts.iter().find(|n| n.kind == "device").map(|n| n.new), Some(2), "{:?}", out.counts);
    }

    /// A table the later run asked for and found empty reads "none found
    /// by" its command and time; one it did not collect reads "not
    /// collected". Neither reads lost.
    #[test]
    fn an_empty_side_says_whether_it_was_asked() {
        let d = db("empty");
        let c = &d.conn;
        let trunk_step = |seq, status: &'static str, rows: Vec<Value>| Step { seq, step: "show_interfaces_trunk", cmd: "show interfaces trunk", table: "trunk", status, rows };
        let arp_step = |seq, status: &'static str, rows: Vec<Value>| Step { seq, step: "show_ip_arp", cmd: "show ip arp", table: "arp", status, rows };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "SW-A", T1, &[trunk_step(4, "ok", vec![trunk("10,20")]), arp_step(5, "ok", vec![arp("192.0.2.50")])]);
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        // The trunk table asked and answered with nothing; the ARP table refused.
        device(c, "col-2", "dev-a", "192.0.2.1", "SW-A", T2, &[trunk_step(4, "ok", vec![]), arp_step(5, "refused", vec![])]);
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        let t = facts_of(&out, "SW-A", "trunk");
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].change, "noneFound");
        assert!(!t[0].before_cite.is_empty() && t[0].after_cite.is_empty());
        let a = facts_of(&out, "SW-A", "arp");
        assert_eq!(a[0].change, "notCollected");
        let cov = |table: &str| out.coverage.iter().find(|c| c.table == table).unwrap_or_else(|| panic!("no coverage of {table}: {:?}", out.coverage));
        assert_eq!(cov("trunk").after, Coverage::RanEmpty { command: "show interfaces trunk".into(), at: Some(T2 + 4), at_kind: AtKind::Reply });
        assert_eq!(cov("trunk").before, Coverage::Collected { rows: 1 });
        assert!(matches!(&cov("arp").after, Coverage::NotRun { status, .. } if status == "refused"), "{:?}", cov("arp"));
        assert!(out.facts.iter().all(|f| f.change != "lost"), "{:?}", out.facts);

        // A table no step of the later run feeds at all is not collected.
        c.execute("DELETE FROM command_log WHERE run_id = 'col-2' AND seq = 4", []).unwrap();
        let out = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(facts_of(&out, "SW-A", "trunk")[0].change, "notCollected");
        assert_eq!(out.coverage.iter().find(|c| c.table == "trunk").unwrap().after, Coverage::NotPlanned);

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
        assert_eq!(sourced_diff(c, "col-1", "col-2", &[]).unwrap_err(), "Those two runs belong to different projects.");
        assert_eq!(sourced_diff(c, "col-1", "col-9", &[]).unwrap_err(), "That run no longer exists.");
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
        assert_eq!((out.before.source.as_str(), out.before.at_kind), ("import", AtKind::Import));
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
        let step = |rows| Step { seq: 4, step: "show_interfaces", cmd: "show interfaces", table: "interface", status: "ok", rows };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "SW-A", T1, &[step(vec![iface("uplink")])]);
        device(c, "col-1", "dev-b", "192.0.2.2", "SW-B", T1, &[step(vec![iface("uplink")])]);
        device(c, "col-1", "dev-c", "192.0.2.3", "SW-C", T1, &[step(vec![iface("uplink")])]);
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", "SW-A", T2, &[step(vec![iface("snmp-server community fixture-kw-0001 RO")])]);
        device(c, "col-2", "dev-b", "192.0.2.2", "SW-B", T2, &[step(vec![iface("call fixture-vault-0002")])]);
        device(c, "col-2", "dev-c", "192.0.2.3", "SW-C", T2, &[step(vec![iface("note $9$ab")])]);
        let raw = sourced_diff(c, "col-1", "col-2", &[]).unwrap();
        assert_eq!(raw.facts.iter().filter(|f| f.table == "interface").count(), 3, "{:?}", raw.facts);
        let out = gated(raw, &redact::Secrets::new(vec!["fixture-vault-0002".into()])).unwrap();
        let text = serde_json::to_string(&out).unwrap();
        for gone in ["fixture-kw-0001", "fixture-vault-0002", "$9$"] {
            assert!(!text.contains(gone), "{gone} survived: {text}");
        }
        assert_eq!(facts_of(&out, "SW-A", "interface").len(), 1);
        assert_eq!(facts_of(&out, "SW-B", "interface").len(), 1);
        assert!(facts_of(&out, "SW-C", "interface").is_empty());
        assert_eq!(out.withheld, vec!["withheld: SW-C held something that looks like a secret".to_string()]);
        // What is left passes the final gate unchanged.
        assert_eq!(redact::gate(&text, &redact::Secrets::default()).as_deref(), Ok(text.as_str()));
    }

    fn started(c: &Connection, run: &str, at: i64, finished: bool) {
        c.execute("UPDATE collection_runs SET started_ms = ?2, finished_ms = ?3, status = 'done' WHERE id = ?1", params![run, at, finished.then_some(at + 1)]).unwrap();
    }

    /// The timeline lists a project's runs newest first with their marks,
    /// counts each run's changes against the one before it that collected
    /// something, and remembers the counts of finished runs.
    #[test]
    fn the_timeline_counts_each_run_against_the_one_before() {
        let d = db("timeline");
        let c = &d.conn;
        let trunk_step = |seq, allowed: &str| Step { seq, step: "show_interfaces_trunk", cmd: "show interfaces trunk", table: "trunk", status: "ok", rows: vec![trunk(allowed)] };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "DIST-1", T1, &[trunk_step(4, "10,20,30")]);
        started(c, "col-1", 1000, true);
        open_run(c, "plan-1", "p1", "192.0.2.1", true, None, "live").unwrap();
        started(c, "plan-1", 2000, true);
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", "DIST-1", T2, &[trunk_step(6, "10,20")]);
        started(c, "col-2", 3000, true);
        open_run(c, "other", "p2", "192.0.2.1", false, None, "live").unwrap();
        cdb::write_raw(c, "col-1", "192.0.2.1/004-show-interfaces-trunk.txt", "DIST-1# show interfaces trunk").unwrap();
        mark_run(c, "col-1", true, true, "working before the change", &redact::Secrets::default(), 7).unwrap();

        let memo = CountsMemo::default();
        let t = timeline(|| Ok(c), "p1", &[], &memo).unwrap();
        let ids: Vec<&str> = t.runs.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["col-2", "plan-1", "col-1"], "newest first, this project's only");
        assert_eq!((t.pinned, t.max_pinned, t.kept_runs), (1, 20, 10));
        let changes = t.runs[0].changes.as_ref().expect("the newest run is compared");
        assert_eq!(changes.previous, "col-1", "the run that only planned is passed over");
        assert_eq!(changes.facts, BTreeMap::from([("changed".to_string(), 1)]));
        assert!(t.runs[1].changes.is_none() && t.runs[2].changes.is_none(), "nothing to compare a plan or the first run with");
        assert_eq!(t.runs[2].mark, Some(cdb::RunMark { known_good: true, pinned: true, note: "working before the change".into(), marked_at: 7 }));
        assert_eq!(t.runs[0].mark, None);

        // Counted once: the finished pair is not read again.
        c.execute("UPDATE d_trunk SET allowed_vlans = '10,20,30' WHERE run_id = 'col-2'", []).unwrap();
        assert_eq!(timeline(|| Ok(c), "p1", &[], &memo).unwrap().runs[0].changes, Some(changes.clone()));
        assert!(timeline(|| Ok(c), "p1", &[], &CountsMemo::default()).unwrap().runs[0].changes.as_ref().unwrap().facts.is_empty(), "worked out afresh, nothing changed");

        // A run still collecting is counted every time it is asked.
        c.execute("UPDATE collection_runs SET finished_ms = NULL, status = 'running' WHERE id = 'col-2'", []).unwrap();
        let memo = CountsMemo::default();
        timeline(|| Ok(c), "p1", &[], &memo).unwrap();
        assert!(memo.0.lock().unwrap().is_empty());
    }

    /// A run that collected nothing (failed at its start, or cancelled
    /// before a device) is not what the next run is compared with, and
    /// has no changes of its own: comparing with it would count the whole
    /// estate as new, or lost.
    #[test]
    fn a_run_that_collected_nothing_is_passed_over() {
        let d = db("empty");
        let c = &d.conn;
        let trunk_step = |seq, allowed: &str| Step { seq, step: "show_interfaces_trunk", cmd: "show interfaces trunk", table: "trunk", status: "ok", rows: vec![trunk(allowed)] };
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-1", "dev-a", "192.0.2.1", "DIST-1", T1, &[trunk_step(4, "10,20")]);
        started(c, "col-1", 1000, true);
        open_run(c, "failed", "p1", "192.0.2.1", false, None, "live").unwrap();
        started(c, "failed", 2000, true);
        c.execute("UPDATE collection_runs SET status = 'failed' WHERE id = 'failed'", []).unwrap();
        open_run(c, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        device(c, "col-2", "dev-a", "192.0.2.1", "DIST-1", T2, &[trunk_step(6, "10,20")]);
        started(c, "col-2", 3000, true);

        let t = timeline(|| Ok(c), "p1", &[], &CountsMemo::default()).unwrap();
        let ids: Vec<&str> = t.runs.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["col-2", "failed", "col-1"]);
        let changes = t.runs[0].changes.as_ref().expect("the newest run is compared");
        assert_eq!(changes.previous, "col-1", "the run that collected nothing is passed over");
        assert!(changes.facts.is_empty(), "nothing changed: {:?}", changes.facts);
        assert!(t.runs[1].changes.is_none(), "a run that collected nothing has no changes: {:?}", t.runs[1].changes);
    }

    /// The timeline takes the database for one step at a time, the
    /// listing and then each pair it counts, and gives it back between
    /// them; a pair already counted does not take it again.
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
        let trunk_step = |seq, allowed: &str| Step { seq, step: "show_interfaces_trunk", cmd: "show interfaces trunk", table: "trunk", status: "ok", rows: vec![trunk(allowed)] };
        for (n, run) in ["col-1", "col-2", "col-3"].into_iter().enumerate() {
            open_run(c, run, "p1", "192.0.2.1", false, None, "live").unwrap();
            device(c, run, "dev-a", "192.0.2.1", "DIST-1", T1 + n as i64 * 1000, &[trunk_step(4, "10,20")]);
            started(c, run, 1000 * (n as i64 + 1), true);
        }
        let held = std::cell::Cell::new(false);
        let takes = std::cell::Cell::new(0);
        let take = || {
            assert!(!held.get(), "the database was taken while still held");
            held.set(true);
            takes.set(takes.get() + 1);
            Ok::<_, String>(Held { conn: c, held: &held })
        };
        let memo = CountsMemo::default();
        let t = timeline(take, "p1", &[], &memo).unwrap();
        assert_eq!(t.runs.iter().filter(|r| r.changes.is_some()).count(), 2);
        assert_eq!(takes.get(), 3, "the listing and each of the two pairs");
        assert!(!held.get(), "given back at the end");
        timeline(take, "p1", &[], &memo).unwrap();
        assert_eq!(takes.get(), 4, "remembered pairs are not counted again");
    }

    /// A note is made safe before it is kept: a vault secret and a
    /// keyword secret are removed, and the rest of the note stays.
    #[test]
    fn a_runs_note_is_made_safe_before_it_is_kept() {
        let d = db("note");
        let c = &d.conn;
        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        let secrets = redact::Secrets::new(vec!["fake-vault-pass-7".into()]);
        let mark = mark_run(c, "col-1", true, false, "worked; login fake-vault-pass-7\nsnmp-server community fakeCommunity9 RO", &secrets, 1).unwrap().unwrap();
        assert!(mark.note.starts_with("worked; login "), "{}", mark.note);
        assert!(!mark.note.contains("fake-vault-pass-7") && !mark.note.contains("fakeCommunity9"), "{}", mark.note);
        assert_eq!(cdb::run_marks(c, "p1").unwrap()["col-1"].note, mark.note, "what is kept is what was made safe");
    }

    /// No tool an assistant is offered, over MCP or in the chat, marks a
    /// run: none is named for it, asking for the window's command by name
    /// is refused and writes nothing, and no module behind the tools calls
    /// what marks one.
    #[test]
    fn no_assistant_tool_reaches_run_mark_set() {
        for t in corelens_mcp::tools::TOOLS {
            assert!(!t.name.contains("mark") && !t.name.contains("pin"), "{} is offered to assistants", t.name);
        }
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        {
            let conn = state.db.lock().unwrap();
            open_run(&conn, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        }
        let emit = |_: &crate::mcp::Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let args = serde_json::json!({ "runId": "col-1", "run_id": "col-1", "knownGood": true, "known_good": true, "pinned": true, "note": "x" });
        for source in [crate::mcp::Source::Mcp { client: None }, crate::mcp::Source::Chat { provider: "ollama".into(), model: "m".into() }] {
            for tool in ["run_mark_set", "run_timeline", "mark_run", "set_run_mark"] {
                let host = crate::mcp::Host { state: &state, templates: None, ssh_port: 22, emit: &emit, changes: None, emit_change: &emit_change, source: source.clone(), app: None };
                let out = tauri::async_runtime::block_on(crate::mcp::execute(&host, tool, args.clone()));
                assert!(out.is_error, "{tool} answered: {}", out.text);
            }
        }
        let marks: i64 = state.db.lock().unwrap().query_row("SELECT COUNT(*) FROM run_marks", [], |r| r.get(0)).unwrap();
        assert_eq!(marks, 0);

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        let mut dirs = vec![root.join("src/mcp"), root.join("src/ai"), root.join("../crates/corelens-mcp/src")];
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
            let text = std::fs::read_to_string(&f).unwrap();
            // Reading marks is allowed; what writes them is not.
            for name in ["run_mark_set", "mark_run", "set_run_mark"] {
                assert!(!text.contains(name), "{} names {name}", f.display());
            }
        }
    }
}
