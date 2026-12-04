//! Evidence handles, coverage, the sourced run diff and the as-built
//! read over real simulator runs: the simulated campus and the ASA site,
//! read from their replies the way a collection reads a device and written
//! with `write_offline_run`, with no sidecar and no device.
//!
//! The beds:
//! - the campus collected while it worked, and again after VLAN 30 was
//!   taken off DIST-1's port-channel to ACC-3 (`vlan-missing-on-trunk`),
//!   both as live runs whose facts carry the time each reply arrived;
//! - the ASA site, as an import, whose facts carry the time the files
//!   were imported. One of ACC-SW's commands is made to time out, so that
//!   every coverage state has a real table behind it.
//!
//! Each bed is built by a function of its own (`campus_pair`,
//! `site_asa`), so a later check over the same runs, such as intent
//! checks, a failure sweep or a policy model, is one more test in this
//! file and reads the same facts these do.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde_json::Value;

use crate::cite::{self, AtKind, Coverage, Derived, RawReply, Resolved};
use crate::collection_db as cdb;
use corelens_collect::run::{DeviceRun, RunOptions};
use corelens_sim::network::slug;
use corelens_sim::platform::Platform;
use corelens_sim::Network;

/// When the campus's first device answered while it worked; each next
/// device a second later.
const T_BASE: i64 = 1_767_225_600_000;
/// When the campus's first device answered after the change.
const T_AFTER: i64 = 1_767_312_000_000;
/// When the ASA site's files were read.
const T_ASA: i64 = 1_767_398_400_000;
/// The ASA site device whose command is made to time out.
const TIMES_OUT: &str = "ACC-SW";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn catalogs() -> &'static [corelens_catalog::Catalog] {
    static CATALOGS: std::sync::OnceLock<Vec<corelens_catalog::Catalog>> = std::sync::OnceLock::new();
    CATALOGS.get_or_init(|| corelens_catalog::load_dir(&repo().join("resources/catalog")).unwrap())
}

fn os_of(p: Platform) -> &'static str {
    match p {
        Platform::CiscoIos => "cisco_ios",
        Platform::CiscoAsa => "cisco_asa",
        other => panic!("no bed here uses {other:?}"),
    }
}

fn network(name: &str, scenario: Option<&str>) -> Network {
    let net = Network::load(repo().join("crates/corelens-sim/networks").join(name)).unwrap();
    match scenario {
        Some(s) => net.with(&net.scenario(s).unwrap()).unwrap(),
        None => net,
    }
}

/// Every device of `net` collected from its replies, each by its
/// platform's catalog, the first answering at `at` and each next one a
/// second later. A command the device refuses, or has no reply to, is
/// answered as the device answers an unknown command.
fn device_runs(net: &Network, at: i64) -> Vec<DeviceRun> {
    let options = RunOptions { engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(repo().join("resources/templates/ntc")))), ..Default::default() };
    net.devices
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let catalog = catalogs().iter().find(|c| c.os == os_of(d.spec.platform)).unwrap();
            let reply = |cmd: &str| {
                if d.spec.refuse.iter().any(|r| r.trim() == cmd.trim()) {
                    return Some(d.spec.platform.unknown(cmd));
                }
                let asked = d.spec.aliases.get(cmd.trim()).map(String::as_str).unwrap_or(cmd);
                Some(d.replies.get(&slug(asked)).cloned().unwrap_or_else(|| d.spec.platform.unknown(cmd)))
            };
            corelens_collect::reply::device_run_from_replies(catalog, &d.spec.address, &format!("{}#", d.spec.name), reply, &options, (at + i as i64 * 1000) as u64)
        })
        .collect()
}

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    crate::db::migrate_for_tests(&conn);
    conn.execute("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'Sim', 0, 0)", []).unwrap();
    conn
}

/// `runs` written as one run of p1, opened from `source` at `started`.
fn write(conn: &Connection, runs: &[DeviceRun], source: &str, started: i64) -> String {
    let id = crate::collection::write_offline_run(conn, "p1", runs).unwrap();
    conn.execute("UPDATE collection_runs SET source = ?2, started_ms = ?3 WHERE id = ?1", params![id, source, started]).unwrap();
    id
}

/// The campus while it worked and after the change, both live runs.
pub(super) fn campus_pair(conn: &Connection) -> (String, String) {
    let base = write(conn, &device_runs(&network("campus", None), T_BASE), "live", T_BASE);
    let after = write(conn, &device_runs(&network("campus", Some("vlan-missing-on-trunk")), T_AFTER), "live", T_AFTER);
    (base, after)
}

/// The ASA site's device runs, one command of ACC-SW's timed out: the
/// first answered one whose tables no other command of the device feeds.
/// Returns them with that command.
fn site_asa_runs() -> (Vec<DeviceRun>, String) {
    let mut runs = device_runs(&network("site-asa", None), T_ASA);
    let acc = runs.iter_mut().find(|r| r.prompt == format!("{TIMES_OUT}#")).unwrap();
    let mut feeders: BTreeMap<String, usize> = BTreeMap::new();
    for r in &acc.results {
        for f in &r.step.feeds {
            *feeders.entry(f.clone()).or_default() += 1;
        }
    }
    let lone = acc
        .results
        .iter_mut()
        .find(|r| r.outcome.status == "ok" && !r.step.feeds.is_empty() && r.step.feeds.iter().all(|f| feeders[f] == 1) && !r.outcome.rows.is_empty())
        .expect("a command of ACC-SW that alone feeds its tables");
    lone.outcome.status = "timeout".into();
    lone.outcome.raw.clear();
    lone.outcome.rows.clear();
    lone.outcome.error = Some("no answer within the command's time limit".into());
    let cmd = lone.step.cmd.clone();
    (runs, cmd)
}

/// The ASA site as an import, and the command that timed out.
pub(super) fn site_asa(conn: &Connection) -> (String, String) {
    let (runs, cmd) = site_asa_runs();
    (write(conn, &runs, "import", T_ASA), cmd)
}

/// A device's ids in `run`, by the name its prompt gives.
fn ids_of(conn: &Connection, run: &str, name: &str) -> Vec<String> {
    cdb::list_devices(conn, run).unwrap().into_iter().filter(|d| d.prompt == format!("{name}#")).map(|d| d.device_id).collect()
}

fn name_of(conn: &Connection, run: &str, device_id: &str) -> String {
    let d = cdb::list_devices(conn, run).unwrap().into_iter().find(|d| d.device_id == device_id).unwrap();
    d.prompt.trim_end_matches('#').to_string()
}

/// Every typed row of `run`, with its table.
fn all_rows(conn: &Connection, run: &str) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    for (table, _) in cdb::TABLES {
        out.extend(cdb::read_table(conn, run, table, None).unwrap().into_iter().map(|r| (*table, r)));
    }
    out
}

fn found(r: Resolved) -> (cite::Cite, Value, RawReply, Vec<Value>) {
    match r {
        Resolved::Found { cite, row, raw, derived_from } => (*cite, row, raw, derived_from),
        Resolved::Changed { handle } => panic!("{handle} answered evidence changed"),
    }
}

// ------------------------------------------------- handles and coverage

/// Every row of a live campus run has a handle that resolves to the same
/// device, command, log line and reply time, with the reply it was read
/// from; a row changed since answers "evidence changed", and another
/// project's handle is refused.
///
/// Resolving reads the device's whole table, so this one resolves the
/// larger tables through their first rows and their last (about 22 s);
/// every row's cite is still checked. The nightly run resolves every row.
#[test]
fn every_campus_row_resolves_to_its_device_command_and_time() {
    campus_rows_resolve(Some(40));
}

/// The same as `every_campus_row_resolves_to_its_device_command_and_time`
/// with every row of every table resolved (about 142 s). Kept out of the
/// normal suite; the scheduled nightly CI job runs it
/// (`cargo test -p corelens-desktop-ai -- --ignored sim_tests`).
#[test]
#[ignore = "every row resolved, about 142 s: run by the nightly CI job with --ignored sim_tests"]
fn every_campus_row_resolves_in_full() {
    campus_rows_resolve(None);
}

/// `per_table`: how many of a device's table's first rows are resolved
/// (its last always is); `None` resolves them all.
fn campus_rows_resolve(per_table: Option<usize>) {
    let conn = db();
    let (base, _) = campus_pair(&conn);
    let rows = all_rows(&conn, &base);
    assert!(rows.len() > 500, "the campus holds its facts: {}", rows.len());
    let tables: BTreeSet<&str> = rows.iter().map(|(t, _)| *t).collect();
    assert!(["device", "interface", "trunk", "stp", "route", "vlan", "mac_table"].iter().all(|t| tables.contains(t)), "{tables:?}");
    let devices = cdb::list_devices(&conn, &base).unwrap();
    let span = T_BASE..T_BASE + devices.len() as i64 * 1000;
    let mut per_group: BTreeMap<(String, &str), usize> = BTreeMap::new();
    for (table, row) in &rows {
        *per_group.entry((row["_device"].as_str().unwrap().to_string(), *table)).or_default() += 1;
    }
    let mut seen: BTreeMap<(String, &str), usize> = BTreeMap::new();
    let mut resolved = 0;
    for (table, row) in &rows {
        let handle = cite::row_handle(&base, table, row).unwrap();
        let group = (row["_device"].as_str().unwrap().to_string(), *table);
        let nth = seen.entry(group.clone()).or_default();
        *nth += 1;
        let listed = cite::row_cite(&base, "live", T_BASE, table, row).unwrap();
        if per_table.is_some_and(|limit| *nth > limit) && *nth != per_group[&group] {
            assert_eq!((listed.handle.as_str(), listed.command.as_deref(), listed.at), (handle.as_str(), row["_cmd"].as_str(), row["_ran_at"].as_i64()));
            assert!(listed.command.is_some() && listed.at.is_some_and(|at| span.contains(&at)), "{handle}");
            continue;
        }
        resolved += 1;
        let (c, back, raw, _) = found(cite::resolve(&conn, "p1", &handle).unwrap());
        assert_eq!(c, listed, "the cite a row is listed with is the one its handle resolves to");
        assert_eq!(&back, row, "{handle}");
        assert_eq!((c.device.as_str(), c.table.as_str()), (row["_device"].as_str().unwrap(), *table));
        assert_eq!(c.command.as_deref(), row["_cmd"].as_str(), "{handle}");
        assert!(c.command.as_deref().is_some_and(|cmd| !cmd.is_empty()), "every fact names its command: {handle}");
        assert_eq!(c.seq, row["_seq"].as_i64(), "{handle}");
        assert_eq!(c.at_kind, AtKind::Reply);
        let at = c.at.unwrap_or_else(|| panic!("{handle} has no time"));
        assert!(span.contains(&at), "{handle} at {at}");
        assert_eq!(Some(at), row["_ran_at"].as_i64());
        assert_eq!(c.run_source, "live");
        let RawReply::Kept { text } = raw else { panic!("{handle}: the reply is kept with the run") };
        assert!(!text.trim().is_empty(), "{handle}");
    }
    assert!(resolved > 300, "{resolved}");

    // A row changed since it was cited is not found again, nor is a
    // neighbouring row given in its place.
    let (table, row) = rows.iter().find(|(t, r)| *t == "interface" && r["_device"].as_str().is_some()).unwrap();
    let handle = cite::row_handle(&base, table, row).unwrap();
    let device = row["_device"].as_str().unwrap();
    let name = row["name"].as_str().unwrap();
    let n = conn.execute("UPDATE d_interface SET descr = 'changed after it was cited' WHERE run_id = ?1 AND device_id = ?2 AND name = ?3", params![base, device, name]).unwrap();
    assert!(n >= 1);
    assert_eq!(cite::resolve(&conn, "p1", &handle).unwrap(), Resolved::Changed { handle: handle.clone() });

    // Another project's evidence is refused, whatever it names.
    let other = cite::resolve(&conn, "p2", &handle).unwrap_err();
    assert!(other.contains("other than this one"), "{other}");
}

/// The links Corelens derived from the campus keep their handles when the
/// topology is written again from the same facts, each says what it was
/// derived from with the command and time, and a link whose end moved
/// answers "evidence changed".
#[test]
fn campus_link_handles_survive_a_rewrite_and_say_when_an_end_moves() {
    let conn = db();
    let (base, _) = campus_pair(&conn);
    let links = cite::derived_rows(&conn, &base, Derived::Link).unwrap();
    assert!(links.len() >= 6, "the campus is linked: {}", links.len());
    let adjacencies = cite::derived_rows(&conn, &base, Derived::L3).unwrap();
    crate::collection::store_topology(&conn, &base, None).unwrap();
    assert_eq!(cite::derived_rows(&conn, &base, Derived::Link).unwrap(), links, "rewritten from the same facts, the same links");
    assert_eq!(cite::derived_rows(&conn, &base, Derived::L3).unwrap(), adjacencies);
    for (handle, _) in &links {
        let (c, _, raw, from) = found(cite::resolve(&conn, "p1", handle).unwrap());
        assert_eq!((c.table.as_str(), raw), ("link", RawReply::None), "{handle}");
        assert!(!from.is_empty(), "{handle} says what it was derived from");
        for e in &from {
            assert!(e["cmd"].as_str().is_some_and(|c| c.starts_with("show ")) && e["seq"].as_i64().is_some(), "{handle}: {e}");
            let at = e["at"].as_i64().unwrap_or_else(|| panic!("{handle}: {e}"));
            assert!((T_BASE..T_BASE + 7_000).contains(&at), "{handle}: {e}");
        }
    }
    for (handle, _) in &adjacencies {
        assert_eq!(found(cite::resolve(&conn, "p1", handle).unwrap()).0.table, "l3");
    }

    let (handle, row) = links.iter().find(|(_, r)| r["a_if"].is_string() && r["b_if"].is_string()).unwrap();
    let n = conn
        .execute(
            "UPDATE d_link SET b_if = 'Gi9/9/9' WHERE run_id = ?1 AND a_dev = ?2 AND a_if = ?3 AND b_dev = ?4 AND b_if = ?5",
            params![base, row["a_dev"].as_str(), row["a_if"].as_str(), row["b_dev"].as_str(), row["b_if"].as_str()],
        )
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(cite::resolve(&conn, "p1", handle).unwrap(), Resolved::Changed { handle: handle.clone() });
}

/// The ASA site's import: each fact's time is the import's, each table
/// reads as one of the five coverage states from its command log lines,
/// and its replies go once ten newer runs have been taken.
#[test]
fn the_asa_import_cites_its_import_time_and_every_coverage_state() {
    let conn = db();
    let (first, timed_out) = site_asa(&conn);

    // Imported: the time is when the files were read, and says so.
    let rows = all_rows(&conn, &first);
    let fw = ids_of(&conn, &first, "FW-1");
    assert_eq!(fw.len(), 1);
    for table in ["fw_policy", "nat_rule", "fw_object", "route"] {
        assert!(rows.iter().any(|(t, r)| *t == table && r["_device"] == fw[0].as_str()), "FW-1's {table} was read");
    }
    for (table, row) in &rows {
        let c = cite::row_cite(&first, "import", T_ASA, table, row).unwrap();
        assert_eq!((c.at_kind, c.at, c.run_source.as_str()), (AtKind::Import, Some(T_ASA), "import"), "{}", c.handle);
        assert!(c.command.is_some(), "{}", c.handle);
        let (resolved, ..) = found(cite::resolve(&conn, "p1", &c.handle).unwrap());
        assert_eq!(resolved, c);
    }

    // The five states, each from the run's own lines.
    let devices: BTreeMap<String, String> = cdb::list_devices(&conn, &first).unwrap().into_iter().map(|d| (d.prompt.trim_end_matches('#').to_string(), d.device_id)).collect();
    let mut seen: BTreeMap<&str, String> = BTreeMap::new();
    for (name, id) in &devices {
        let log = cdb::list_log(&conn, &first, Some(id)).unwrap();
        for (table, _) in cdb::TABLES {
            let c = cite::coverage(&conn, &first, id, table, catalogs()).unwrap();
            let feeding: Vec<&cdb::LogEntry> = log.iter().filter(|l| l.kind != "probe" && l.feeds.iter().any(|f| f == table)).collect();
            let state = match &c {
                Coverage::Collected { rows } => {
                    assert!(*rows > 0);
                    "collected"
                }
                Coverage::RanEmpty { command, at, at_kind } => {
                    assert!(feeding.iter().any(|l| &l.cmd == command && l.status == "ok"), "{name} {table}: {c:?}");
                    assert_eq!((*at, *at_kind), (Some(T_ASA), AtKind::Import), "{name} {table}");
                    assert!(c.says().starts_with(&format!("none found by `{command}`")), "{}", c.says());
                    "ranEmpty"
                }
                Coverage::Failed { command, status, .. } => {
                    assert_eq!((name.as_str(), command.as_str(), status.as_str()), (TIMES_OUT, timed_out.as_str(), "timeout"), "{table}");
                    "failed"
                }
                Coverage::NotRun { command, status, .. } => {
                    assert!(feeding.iter().all(|l| l.status != "ok"), "{name} {table}: {c:?}");
                    if let Some(cmd) = command.as_deref().filter(|_| status == "unsupported") {
                        assert!(feeding.iter().any(|l| l.cmd == cmd && l.status == "unsupported"), "{name} {table}: {c:?}");
                    }
                    "notRun"
                }
                Coverage::NotPlanned => {
                    assert!(feeding.is_empty(), "{name} {table}");
                    "notPlanned"
                }
            };
            seen.entry(state).or_insert_with(|| format!("{name} {table}"));
        }
    }
    assert_eq!(seen.keys().copied().collect::<Vec<_>>(), ["collected", "failed", "notPlanned", "notRun", "ranEmpty"], "{seen:?}");
    // The refusal CORE-SW gives a command it does not know reads as not supported.
    let core = &devices["CORE-SW"];
    let refused: Vec<cdb::LogEntry> = cdb::list_log(&conn, &first, Some(core)).unwrap().into_iter().filter(|l| l.status == "unsupported" && l.kind != "probe").collect();
    assert!(!refused.is_empty(), "CORE-SW refused a command");

    // Ten newer runs, and the first run's replies are gone; its facts
    // still resolve, and say so. The newest keeps its replies.
    let (table, row) = rows.iter().find(|(t, _)| *t == "interface").unwrap();
    let handle = cite::row_handle(&first, table, row).unwrap();
    assert!(matches!(found(cite::resolve(&conn, "p1", &handle).unwrap()).2, RawReply::Kept { .. }));
    let (runs, _) = site_asa_runs();
    let mut newest = String::new();
    for n in 1..=cdb::RAW_KEPT_RUNS as i64 {
        newest = write(&conn, &runs, "import", T_ASA + n * 86_400_000);
    }
    cdb::prune_raw(&conn, "p1", cdb::RAW_KEPT_RUNS).unwrap();
    assert_eq!(found(cite::resolve(&conn, "p1", &handle).unwrap()).2, RawReply::NotKept { kept_runs: cdb::RAW_KEPT_RUNS });
    let kept = cite::row_handle(&newest, table, &cdb::read_table(&conn, &newest, table, None).unwrap()[0]).unwrap();
    assert!(matches!(found(cite::resolve(&conn, "p1", &kept).unwrap()).2, RawReply::Kept { .. }));
}

// --------------------------------------------------- the sourced diff

/// The tables each device's replies changed by the scenario feed, as the
/// later run's command log names them: (device, table).
fn fed_by_overrides(conn: &Connection, after: &str) -> BTreeSet<(String, String)> {
    let net = network("campus", None);
    let scenario = net.scenario("vlan-missing-on-trunk").unwrap();
    let mut out = BTreeSet::new();
    for o in &scenario.overrides {
        let Some(command) = &o.command else { continue };
        for id in ids_of(conn, after, &o.device) {
            for l in cdb::list_log(conn, after, Some(&id)).unwrap().into_iter().filter(|l| slug(&l.cmd) == slug(command)) {
                out.extend(l.feeds.iter().map(|f| (o.device.clone(), f.clone())));
            }
        }
    }
    out
}

/// The campus before and after VLAN 30 went from DIST-1's Po13: every
/// fact that moved is in a table, on a device, whose reply the scenario
/// changed; each side of it cites the command it was read from and when
/// the reply arrived; and the change itself is among them.
#[test]
fn the_campus_diff_moves_only_what_the_scenario_changed_and_cites_it() {
    let conn = db();
    let (base, after) = campus_pair(&conn);
    let d = crate::timetravel::sourced_diff(&conn, &base, &after, catalogs()).unwrap();
    assert_eq!(d.cited_to, "command");
    assert_eq!((d.before.at_kind, d.after.at_kind), (AtKind::Reply, AtKind::Reply));
    assert!(d.not_visited.is_empty(), "{:?}", d.not_visited);
    assert!(!d.facts.is_empty());

    let fed = fed_by_overrides(&conn, &after);
    let changed: BTreeSet<String> = fed.iter().map(|(dev, _)| dev.clone()).collect();
    for f in &d.facts {
        assert!(fed.contains(&(f.device.clone(), f.table.clone())), "{} {} {} moved, and no reply the scenario changed feeds it", f.device, f.table, f.key);
    }
    for c in &d.changes {
        assert!(c.devices.iter().all(|dev| changed.contains(dev)), "{c:?}");
    }

    let po13 = d.facts.iter().find(|f| (f.device.as_str(), f.table.as_str(), f.key.as_str()) == ("DIST-1", "trunk", "Po13")).expect("DIST-1's Po13 changed");
    let allowed = po13.columns.iter().find(|c| c.column == "allowed_vlans").unwrap();
    assert_eq!((allowed.before.as_str(), allowed.after.as_str()), ("10,20,30,99", "10,20,99"));
    assert!(po13.before_cite.iter().chain(&po13.after_cite).all(|c| c.command == "show interfaces trunk"));

    // Every fact cites, on each side that holds it, the device it is
    // about, a command that feeds its table, and the reply's time.
    let windows = [(base.as_str(), T_BASE), (after.as_str(), T_AFTER)];
    for f in &d.facts {
        assert!(!f.before_cite.is_empty() || !f.after_cite.is_empty(), "{f:?}");
        if f.change != "new" {
            assert!(!f.before_cite.is_empty(), "{f:?}");
        }
        if f.change != "lost" {
            assert!(!f.after_cite.is_empty(), "{f:?}");
        }
        for (run, start) in windows {
            let cites = if run == base { &f.before_cite } else { &f.after_cite };
            for c in cites {
                assert_eq!(c.run, run);
                assert_eq!(name_of(&conn, run, &c.device_id), f.device, "{f:?}");
                let at = c.at.unwrap_or_else(|| panic!("no time: {f:?}"));
                assert!((start..start + 7_000).contains(&at), "{f:?}");
                let line = cdb::list_log(&conn, run, Some(&c.device_id)).unwrap().into_iter().find(|l| l.seq == c.seq).unwrap();
                assert_eq!((line.cmd.as_str(), line.ran_at), (c.command.as_str(), Some(at)));
                assert!(line.feeds.contains(&f.table), "{} does not feed {}: {f:?}", line.cmd, f.table);
            }
        }
    }
}

/// Ages, uptimes and hit counts never count as a change: the campus and
/// the ASA site, each read twice a day apart and every such column
/// changed in the later run, compare with nothing moved.
#[test]
fn hits_age_and_uptime_never_count() {
    const VOLATILE: [&str; 3] = ["age", "uptime", "hits"];
    let conn = db();
    let mut touched: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, at) in [("campus", T_BASE), ("site-asa", T_ASA)] {
        let net = network(name, None);
        let before = write(&conn, &device_runs(&net, at), "live", at);
        let after = write(&conn, &device_runs(&net, at + 86_400_000), "live", at + 86_400_000);
        let same = crate::timetravel::sourced_diff(&conn, &before, &after, catalogs()).unwrap();
        assert!(same.facts.is_empty() && same.changes.is_empty(), "{name} read twice: {:?} {:?}", same.facts, same.changes);
        for (table, columns) in cdb::TABLES {
            for col in VOLATILE.iter().filter(|c| columns.contains(c)) {
                let n = conn
                    .execute(&format!("UPDATE d_{table} SET \"{col}\" = \"{col}\" || '7' WHERE run_id = ?1 AND \"{col}\" IS NOT NULL AND \"{col}\" != ''"), params![after])
                    .unwrap();
                *touched.entry(col).or_default() += n;
            }
        }
        let moved = crate::timetravel::sourced_diff(&conn, &before, &after, catalogs()).unwrap();
        assert!(moved.facts.is_empty(), "{name}: {:?}", moved.facts);
        assert!(moved.changes.is_empty(), "{name}: {:?}", moved.changes);
    }
    for col in VOLATILE {
        assert!(touched.get(col).is_some_and(|n| *n > 0), "no {col} was collected to change: {touched:?}");
    }
}

// ------------------------------------------------------------ as-built

/// The as-built of each bed: its device count is the run's devices and
/// its reached count those collected; every row cites a command and a
/// time, each cite resolving to the same; every gap says why.
#[test]
fn the_asbuilt_of_each_bed_counts_the_reached_devices_and_every_row_cites() {
    let conn = db();
    // The campus after the change.
    let (_, campus) = campus_pair(&conn);
    // The ASA site with an address the run could not reach.
    let (mut runs, _) = site_asa_runs();
    runs.push(DeviceRun { host: "127.34.1.9".into(), prompt: String::new(), failure: Some("timeout".into()), ..Default::default() });
    let asa = write(&conn, &runs, "import", T_ASA);
    let secrets = crate::mcp::redact::Secrets::new(Vec::new());

    for (run, at_kind, sim_devices) in [(campus.as_str(), AtKind::Reply, 7), (asa.as_str(), AtKind::Import, 3)] {
        let a = crate::asbuilt::build(&conn, run, catalogs(), &secrets).unwrap();
        let (all, reached): (i64, i64) = conn.query_row("SELECT COUNT(*), SUM(failure IS NULL) FROM collection_devices WHERE run_id = ?1", params![run], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((a.totals.devices as i64, a.totals.reached as i64), (all, reached), "{run}");
        assert_eq!(a.totals.reached, sim_devices, "{run}");
        assert_eq!(a.run.at_kind, at_kind);
        assert_eq!(a.totals.withheld, 0, "nothing in a simulated network looks like a secret: {run}");

        let inventory = a.parts.iter().find(|p| p.key == "inventory").unwrap();
        let listed: BTreeSet<&str> = inventory.rows.iter().map(|r| r.cells[0].as_str()).collect();
        assert_eq!(listed.len(), sim_devices, "{run}: {listed:?}");
        if all > reached {
            assert!(
                inventory.gaps.iter().any(|g| matches!(&g.coverage, Coverage::NotRun { status, .. } if status == "deviceFailed")),
                "the device not reached is a gap that says why: {:?}",
                inventory.gaps
            );
        }

        let mut handles = BTreeSet::new();
        for p in &a.parts {
            assert!(!p.withheld, "{}", p.key);
            for r in &p.rows {
                assert!(!r.cites.is_empty(), "{} {:?}", p.key, r.cells);
                for c in &r.cites {
                    assert!(c.command.as_deref().is_some_and(|cmd| !cmd.is_empty()), "{} {:?}", p.key, c);
                    assert!(c.seq.is_some(), "{c:?}");
                    let at = c.at.unwrap_or_else(|| panic!("no time: {c:?}"));
                    match at_kind {
                        AtKind::Reply => assert!((T_AFTER..T_AFTER + 7_000).contains(&at), "{c:?}"),
                        AtKind::Import => assert_eq!(at, T_ASA, "{c:?}"),
                    }
                    handles.insert(c.handle.clone());
                }
            }
            for g in &p.gaps {
                assert!(!matches!(g.coverage, Coverage::Collected { .. }), "{g:?}");
                assert!(!crate::asbuilt::coverage_text(&g.coverage).is_empty());
            }
        }
        assert!(handles.len() > 50, "{run}: {}", handles.len());
        for h in &handles {
            let (c, ..) = found(cite::resolve(&conn, "p1", h).unwrap());
            assert_eq!(c.at_kind, at_kind, "{h}");
            assert!(c.command.is_some() && c.at.is_some(), "{h}");
        }
    }
}
