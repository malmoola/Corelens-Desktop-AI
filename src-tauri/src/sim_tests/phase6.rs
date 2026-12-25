//! Evidence handles, coverage, the sourced run diff, the as-built, intent
//! checks, the failure what-if, the policy model and its emitters, the
//! PAN-OS object reader and the run timeline, read over real simulator
//! runs: the simulated campus, the ASA site, the Palo Alto edge and the
//! branch FortiGate, read from their replies the way a collection reads a
//! device and written with `write_offline_run`, with no session and no
//! device.
//!
//! The beds:
//! - the campus collected while it worked, and again after VLAN 30 was
//!   taken off DIST-1's port-channel to ACC-3 (`vlan-missing-on-trunk`),
//!   both as live runs whose facts carry the time each reply arrived;
//! - the ASA site, as an import, whose facts carry the time the files
//!   were imported. One of ACC-SW's commands is made to time out, so that
//!   every coverage state has a real table behind it; and the same site
//!   after its DMZ port lost link (`interface-down`);
//! - the Palo Alto edge and the branch FortiGate, as live runs.
//!
//! Each bed is built by a function of its own (`campus_pair`,
//! `site_asa`), so a later check over the same runs, such as intent
//! checks, a failure sweep or a policy model, is one more test in this
//! file and reads the same facts these do.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde_json::{json, Value};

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
    static CATALOGS: std::sync::OnceLock<Vec<corelens_catalog::Catalog>> =
        std::sync::OnceLock::new();
    CATALOGS.get_or_init(|| corelens_catalog::load_dir(&repo().join("resources/catalog")).unwrap())
}

fn os_of(p: Platform) -> &'static str {
    match p {
        Platform::CiscoIos => "cisco_ios",
        Platform::CiscoAsa => "cisco_asa",
        Platform::Fortios => "fortios",
        Platform::Panos => "panos",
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
    device_runs_of(net, at, |_| true)
}

/// `device_runs`, of the devices `keep` keeps by name, each answering at
/// the time it would among all of them.
fn device_runs_of(net: &Network, at: i64, keep: impl Fn(&str) -> bool) -> Vec<DeviceRun> {
    let options = RunOptions {
        engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..Default::default()
    };
    net.devices
        .iter()
        .enumerate()
        .filter(|(_, d)| keep(&d.spec.name))
        .map(|(i, d)| {
            let catalog = catalogs()
                .iter()
                .find(|c| c.os == os_of(d.spec.platform))
                .unwrap();
            let reply = |cmd: &str| {
                if d.spec.refuse.iter().any(|r| r.trim() == cmd.trim()) {
                    return Some(d.spec.platform.unknown(cmd));
                }
                let asked = d
                    .spec
                    .aliases
                    .get(cmd.trim())
                    .map(String::as_str)
                    .unwrap_or(cmd);
                Some(
                    d.replies
                        .get(&slug(asked))
                        .cloned()
                        .unwrap_or_else(|| d.spec.platform.unknown(cmd)),
                )
            };
            corelens_collect::reply::device_run_from_replies(
                catalog,
                &d.spec.address,
                &format!("{}#", d.spec.name),
                reply,
                &options,
                (at + i as i64 * 1000) as u64,
            )
        })
        .collect()
}

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    crate::db::migrate_for_tests(&conn);
    conn.execute(
        "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'Sim', 0, 0)",
        [],
    )
    .unwrap();
    conn
}

/// `runs` written as one run of p1, opened from `source` at `started`.
fn write(conn: &Connection, runs: &[DeviceRun], source: &str, started: i64) -> String {
    let id = crate::collection::write_offline_run(conn, "p1", runs).unwrap();
    conn.execute(
        "UPDATE collection_runs SET source = ?2, started_ms = ?3 WHERE id = ?1",
        params![id, source, started],
    )
    .unwrap();
    id
}

/// The campus while it worked and after the change, both live runs.
pub(super) fn campus_pair(conn: &Connection) -> (String, String) {
    let base = write(
        conn,
        &device_runs(&network("campus", None), T_BASE),
        "live",
        T_BASE,
    );
    let after = write(
        conn,
        &device_runs(&network("campus", Some("vlan-missing-on-trunk")), T_AFTER),
        "live",
        T_AFTER,
    );
    (base, after)
}

/// The ASA site's device runs, one command of ACC-SW's timed out: the
/// first answered one whose tables no other command of the device feeds.
/// Returns them with that command.
fn site_asa_runs() -> (Vec<DeviceRun>, String) {
    timed_out(device_runs(&network("site-asa", None), T_ASA))
}

/// `runs` of the ASA site with the command of ACC-SW's that
/// `site_asa_runs` describes timed out, and that command.
fn timed_out(mut runs: Vec<DeviceRun>) -> (Vec<DeviceRun>, String) {
    let acc = runs
        .iter_mut()
        .find(|r| r.prompt == format!("{TIMES_OUT}#"))
        .unwrap();
    let mut feeders: BTreeMap<String, usize> = BTreeMap::new();
    for r in &acc.results {
        for f in &r.step.feeds {
            *feeders.entry(f.clone()).or_default() += 1;
        }
    }
    let lone = acc
        .results
        .iter_mut()
        .find(|r| {
            r.outcome.status == "ok"
                && !r.step.feeds.is_empty()
                && r.step.feeds.iter().all(|f| feeders[f] == 1)
                && !r.outcome.rows.is_empty()
        })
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
    cdb::list_devices(conn, run)
        .unwrap()
        .into_iter()
        .filter(|d| d.prompt == format!("{name}#"))
        .map(|d| d.device_id)
        .collect()
}

fn name_of(conn: &Connection, run: &str, device_id: &str) -> String {
    let d = cdb::list_devices(conn, run)
        .unwrap()
        .into_iter()
        .find(|d| d.device_id == device_id)
        .unwrap();
    d.prompt.trim_end_matches('#').to_string()
}

/// Every typed row of `run`, with its table.
fn all_rows(conn: &Connection, run: &str) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    for (table, _) in cdb::TABLES {
        out.extend(
            cdb::read_table(conn, run, table, None)
                .unwrap()
                .into_iter()
                .map(|r| (*table, r)),
        );
    }
    out
}

fn found(r: Resolved) -> (cite::Cite, Value, RawReply, Vec<Value>) {
    match r {
        Resolved::Found {
            cite,
            row,
            raw,
            derived_from,
        } => (*cite, row, raw, derived_from),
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
    assert!(
        rows.len() > 500,
        "the campus holds its facts: {}",
        rows.len()
    );
    let tables: BTreeSet<&str> = rows.iter().map(|(t, _)| *t).collect();
    assert!(
        [
            "device",
            "interface",
            "trunk",
            "stp",
            "route",
            "vlan",
            "mac_table"
        ]
        .iter()
        .all(|t| tables.contains(t)),
        "{tables:?}"
    );
    let devices = cdb::list_devices(&conn, &base).unwrap();
    let span = T_BASE..T_BASE + devices.len() as i64 * 1000;
    let mut per_group: BTreeMap<(String, &str), usize> = BTreeMap::new();
    for (table, row) in &rows {
        *per_group
            .entry((row["_device"].as_str().unwrap().to_string(), *table))
            .or_default() += 1;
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
            assert_eq!(
                (listed.handle.as_str(), listed.command.as_deref(), listed.at),
                (
                    handle.as_str(),
                    row["_cmd"].as_str(),
                    row["_ran_at"].as_i64()
                )
            );
            assert!(
                listed.command.is_some() && listed.at.is_some_and(|at| span.contains(&at)),
                "{handle}"
            );
            continue;
        }
        resolved += 1;
        let (c, back, raw, _) = found(cite::resolve(&conn, "p1", &handle).unwrap());
        assert_eq!(
            c, listed,
            "the cite a row is listed with is the one its handle resolves to"
        );
        assert_eq!(&back, row, "{handle}");
        assert_eq!(
            (c.device.as_str(), c.table.as_str()),
            (row["_device"].as_str().unwrap(), *table)
        );
        assert_eq!(c.command.as_deref(), row["_cmd"].as_str(), "{handle}");
        assert!(
            c.command.as_deref().is_some_and(|cmd| !cmd.is_empty()),
            "every fact names its command: {handle}"
        );
        assert_eq!(c.seq, row["_seq"].as_i64(), "{handle}");
        assert_eq!(c.at_kind, AtKind::Reply);
        let at = c.at.unwrap_or_else(|| panic!("{handle} has no time"));
        assert!(span.contains(&at), "{handle} at {at}");
        assert_eq!(Some(at), row["_ran_at"].as_i64());
        assert_eq!(c.run_source, "live");
        let RawReply::Kept { text } = raw else {
            panic!("{handle}: the reply is kept with the run")
        };
        assert!(!text.trim().is_empty(), "{handle}");
    }
    assert!(resolved > 300, "{resolved}");

    // A row changed since it was cited is not found again, nor is a
    // neighbouring row given in its place.
    let (table, row) = rows
        .iter()
        .find(|(t, r)| *t == "interface" && r["_device"].as_str().is_some())
        .unwrap();
    let handle = cite::row_handle(&base, table, row).unwrap();
    let device = row["_device"].as_str().unwrap();
    let name = row["name"].as_str().unwrap();
    let n = conn.execute("UPDATE d_interface SET descr = 'changed after it was cited' WHERE run_id = ?1 AND device_id = ?2 AND name = ?3", params![base, device, name]).unwrap();
    assert!(n >= 1);
    assert_eq!(
        cite::resolve(&conn, "p1", &handle).unwrap(),
        Resolved::Changed {
            handle: handle.clone()
        }
    );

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
    assert_eq!(
        cite::derived_rows(&conn, &base, Derived::Link).unwrap(),
        links,
        "rewritten from the same facts, the same links"
    );
    assert_eq!(
        cite::derived_rows(&conn, &base, Derived::L3).unwrap(),
        adjacencies
    );
    for (handle, _) in &links {
        let (c, _, raw, from) = found(cite::resolve(&conn, "p1", handle).unwrap());
        assert_eq!(
            (c.table.as_str(), raw),
            ("link", RawReply::None),
            "{handle}"
        );
        assert!(!from.is_empty(), "{handle} says what it was derived from");
        for e in &from {
            assert!(
                e["cmd"].as_str().is_some_and(|c| c.starts_with("show "))
                    && e["seq"].as_i64().is_some(),
                "{handle}: {e}"
            );
            let at = e["at"].as_i64().unwrap_or_else(|| panic!("{handle}: {e}"));
            assert!((T_BASE..T_BASE + 7_000).contains(&at), "{handle}: {e}");
        }
    }
    for (handle, _) in &adjacencies {
        assert_eq!(
            found(cite::resolve(&conn, "p1", handle).unwrap()).0.table,
            "l3"
        );
    }

    let (handle, row) = links
        .iter()
        .find(|(_, r)| r["a_if"].is_string() && r["b_if"].is_string())
        .unwrap();
    let n = conn
        .execute(
            "UPDATE d_link SET b_if = 'Gi9/9/9' WHERE run_id = ?1 AND a_dev = ?2 AND a_if = ?3 AND b_dev = ?4 AND b_if = ?5",
            params![base, row["a_dev"].as_str(), row["a_if"].as_str(), row["b_dev"].as_str(), row["b_if"].as_str()],
        )
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        cite::resolve(&conn, "p1", handle).unwrap(),
        Resolved::Changed {
            handle: handle.clone()
        }
    );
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
        assert!(
            rows.iter()
                .any(|(t, r)| *t == table && r["_device"] == fw[0].as_str()),
            "FW-1's {table} was read"
        );
    }
    for (table, row) in &rows {
        let c = cite::row_cite(&first, "import", T_ASA, table, row).unwrap();
        assert_eq!(
            (c.at_kind, c.at, c.run_source.as_str()),
            (AtKind::Import, Some(T_ASA), "import"),
            "{}",
            c.handle
        );
        assert!(c.command.is_some(), "{}", c.handle);
        let (resolved, ..) = found(cite::resolve(&conn, "p1", &c.handle).unwrap());
        assert_eq!(resolved, c);
    }

    // The five states, each from the run's own lines.
    let devices: BTreeMap<String, String> = cdb::list_devices(&conn, &first)
        .unwrap()
        .into_iter()
        .map(|d| (d.prompt.trim_end_matches('#').to_string(), d.device_id))
        .collect();
    let mut seen: BTreeMap<&str, String> = BTreeMap::new();
    for (name, id) in &devices {
        let log = cdb::list_log(&conn, &first, Some(id)).unwrap();
        for (table, _) in cdb::TABLES {
            let c = cite::coverage(&conn, &first, id, table, catalogs()).unwrap();
            let feeding: Vec<&cdb::LogEntry> = log
                .iter()
                .filter(|l| l.kind != "probe" && l.feeds.iter().any(|f| f == table))
                .collect();
            let state = match &c {
                Coverage::Collected { rows } => {
                    assert!(*rows > 0);
                    "collected"
                }
                Coverage::RanEmpty {
                    command,
                    at,
                    at_kind,
                } => {
                    assert!(
                        feeding
                            .iter()
                            .any(|l| &l.cmd == command && l.status == "ok"),
                        "{name} {table}: {c:?}"
                    );
                    assert_eq!(
                        (*at, *at_kind),
                        (Some(T_ASA), AtKind::Import),
                        "{name} {table}"
                    );
                    assert!(
                        c.says().starts_with(&format!("none found by `{command}`")),
                        "{}",
                        c.says()
                    );
                    "ranEmpty"
                }
                Coverage::Failed {
                    command, status, ..
                } => {
                    assert_eq!(
                        (name.as_str(), command.as_str(), status.as_str()),
                        (TIMES_OUT, timed_out.as_str(), "timeout"),
                        "{table}"
                    );
                    "failed"
                }
                Coverage::NotRun {
                    command, status, ..
                } => {
                    assert!(
                        feeding.iter().all(|l| l.status != "ok"),
                        "{name} {table}: {c:?}"
                    );
                    if let Some(cmd) = command.as_deref().filter(|_| status == "unsupported") {
                        assert!(
                            feeding
                                .iter()
                                .any(|l| l.cmd == cmd && l.status == "unsupported"),
                            "{name} {table}: {c:?}"
                        );
                    }
                    "notRun"
                }
                Coverage::NotPlanned => {
                    assert!(feeding.is_empty(), "{name} {table}");
                    "notPlanned"
                }
            };
            seen.entry(state)
                .or_insert_with(|| format!("{name} {table}"));
        }
    }
    assert_eq!(
        seen.keys().copied().collect::<Vec<_>>(),
        ["collected", "failed", "notPlanned", "notRun", "ranEmpty"],
        "{seen:?}"
    );
    // The refusal CORE-SW gives a command it does not know reads as not supported.
    let core = &devices["CORE-SW"];
    let refused: Vec<cdb::LogEntry> = cdb::list_log(&conn, &first, Some(core))
        .unwrap()
        .into_iter()
        .filter(|l| l.status == "unsupported" && l.kind != "probe")
        .collect();
    assert!(!refused.is_empty(), "CORE-SW refused a command");

    // Ten newer runs, and the first run's replies are gone; its facts
    // still resolve, and say so. The newest keeps its replies.
    let (table, row) = rows.iter().find(|(t, _)| *t == "interface").unwrap();
    let handle = cite::row_handle(&first, table, row).unwrap();
    assert!(matches!(
        found(cite::resolve(&conn, "p1", &handle).unwrap()).2,
        RawReply::Kept { .. }
    ));
    let (runs, _) = site_asa_runs();
    let mut newest = String::new();
    for n in 1..=cdb::RAW_KEPT_RUNS as i64 {
        newest = write(&conn, &runs, "import", T_ASA + n * 86_400_000);
    }
    cdb::prune_raw(&conn, "p1", cdb::RAW_KEPT_RUNS).unwrap();
    assert_eq!(
        found(cite::resolve(&conn, "p1", &handle).unwrap()).2,
        RawReply::NotKept {
            kept_runs: cdb::RAW_KEPT_RUNS
        }
    );
    let kept = cite::row_handle(
        &newest,
        table,
        &cdb::read_table(&conn, &newest, table, None).unwrap()[0],
    )
    .unwrap();
    assert!(matches!(
        found(cite::resolve(&conn, "p1", &kept).unwrap()).2,
        RawReply::Kept { .. }
    ));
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
            for l in cdb::list_log(conn, after, Some(&id))
                .unwrap()
                .into_iter()
                .filter(|l| slug(&l.cmd) == slug(command))
            {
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
    assert_eq!(
        (d.before.at_kind, d.after.at_kind),
        (AtKind::Reply, AtKind::Reply)
    );
    assert!(d.not_visited.is_empty(), "{:?}", d.not_visited);
    assert!(!d.facts.is_empty());

    let fed = fed_by_overrides(&conn, &after);
    let changed: BTreeSet<String> = fed.iter().map(|(dev, _)| dev.clone()).collect();
    for f in &d.facts {
        assert!(
            fed.contains(&(f.device.clone(), f.table.clone())),
            "{} {} {} moved, and no reply the scenario changed feeds it",
            f.device,
            f.table,
            f.key
        );
    }
    for c in &d.changes {
        assert!(c.devices.iter().all(|dev| changed.contains(dev)), "{c:?}");
    }

    let po13 = d
        .facts
        .iter()
        .find(|f| {
            (f.device.as_str(), f.table.as_str(), f.key.as_str()) == ("DIST-1", "trunk", "Po13")
        })
        .expect("DIST-1's Po13 changed");
    let allowed = po13
        .columns
        .iter()
        .find(|c| c.column == "allowed_vlans")
        .unwrap();
    assert_eq!(
        (allowed.before.as_str(), allowed.after.as_str()),
        ("10,20,30,99", "10,20,99")
    );
    assert!(po13
        .before_cite
        .iter()
        .chain(&po13.after_cite)
        .all(|c| c.command == "show interfaces trunk"));

    // Every fact cites, on each side that holds it, the device it is
    // about, a command that feeds its table, and the reply's time.
    let windows = [(base.as_str(), T_BASE), (after.as_str(), T_AFTER)];
    for f in &d.facts {
        assert!(
            !f.before_cite.is_empty() || !f.after_cite.is_empty(),
            "{f:?}"
        );
        if f.change != "new" {
            assert!(!f.before_cite.is_empty(), "{f:?}");
        }
        if f.change != "lost" {
            assert!(!f.after_cite.is_empty(), "{f:?}");
        }
        for (run, start) in windows {
            let cites = if run == base {
                &f.before_cite
            } else {
                &f.after_cite
            };
            for c in cites {
                assert_eq!(c.run, run);
                assert_eq!(name_of(&conn, run, &c.device_id), f.device, "{f:?}");
                let at = c.at.unwrap_or_else(|| panic!("no time: {f:?}"));
                assert!((start..start + 7_000).contains(&at), "{f:?}");
                let line = cdb::list_log(&conn, run, Some(&c.device_id))
                    .unwrap()
                    .into_iter()
                    .find(|l| l.seq == c.seq)
                    .unwrap();
                assert_eq!(
                    (line.cmd.as_str(), line.ran_at),
                    (c.command.as_str(), Some(at))
                );
                assert!(
                    line.feeds.contains(&f.table),
                    "{} does not feed {}: {f:?}",
                    line.cmd,
                    f.table
                );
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
        let after = write(
            &conn,
            &device_runs(&net, at + 86_400_000),
            "live",
            at + 86_400_000,
        );
        let same = crate::timetravel::sourced_diff(&conn, &before, &after, catalogs()).unwrap();
        assert!(
            same.facts.is_empty() && same.changes.is_empty(),
            "{name} read twice: {:?} {:?}",
            same.facts,
            same.changes
        );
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
        assert!(
            touched.get(col).is_some_and(|n| *n > 0),
            "no {col} was collected to change: {touched:?}"
        );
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
    runs.push(DeviceRun {
        host: "127.34.1.9".into(),
        prompt: String::new(),
        failure: Some("timeout".into()),
        ..Default::default()
    });
    let asa = write(&conn, &runs, "import", T_ASA);
    let secrets = crate::mcp::redact::Secrets::new(Vec::new());

    for (run, at_kind, sim_devices) in [
        (campus.as_str(), AtKind::Reply, 7),
        (asa.as_str(), AtKind::Import, 3),
    ] {
        let a = crate::asbuilt::build(&conn, run, catalogs(), &secrets).unwrap();
        let (all, reached): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), SUM(failure IS NULL) FROM collection_devices WHERE run_id = ?1",
                params![run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (a.totals.devices as i64, a.totals.reached as i64),
            (all, reached),
            "{run}"
        );
        assert_eq!(a.totals.reached, sim_devices, "{run}");
        assert_eq!(a.run.at_kind, at_kind);
        assert_eq!(
            a.totals.withheld, 0,
            "nothing in a simulated network looks like a secret: {run}"
        );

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
                    assert!(
                        c.command.as_deref().is_some_and(|cmd| !cmd.is_empty()),
                        "{} {:?}",
                        p.key,
                        c
                    );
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

// ================================================ what waves 9 and 10 added
//
// More beds, each a function as the ones above: the Palo Alto edge and the
// branch FortiGate as live runs, and the ASA site after its DMZ port lost
// link (`interface-down`). The checks read them as the application does:
// from the database the run was written to, through the same functions
// the page's commands and the assistants' tools call.

/// When the Palo Alto edge's first device answered.
const T_PA: i64 = T_ASA + DAY;
/// When the branch FortiGate's first device answered.
const T_FGT: i64 = T_PA + DAY;
const DAY: i64 = 86_400_000;

/// The Palo Alto edge, live, with its firewall's `show config running`
/// reply edited first by `edit`.
fn edge_pa(conn: &Connection, edit: impl Fn(&mut String)) -> String {
    let mut net = network("edge-paloalto", None);
    for d in net
        .devices
        .iter_mut()
        .filter(|d| d.spec.name == "PA-EDGE-1")
    {
        edit(
            d.replies
                .get_mut(&slug("show config running"))
                .expect("the firewall's configuration"),
        );
    }
    write(conn, &device_runs(&net, T_PA), "live", T_PA)
}

/// The branch FortiGate site, live.
fn branch_fgt(conn: &Connection) -> String {
    write(
        conn,
        &device_runs(&network("branch-fortigate", None), T_FGT),
        "live",
        T_FGT,
    )
}

/// The same replies read again `by` ms later.
fn later(runs: &[DeviceRun], by: i64) -> Vec<DeviceRun> {
    let mut out = runs.to_vec();
    for r in &mut out {
        for x in &mut r.results {
            x.outcome.finished_ms += by as u64;
        }
        for p in &mut r.probes {
            p.outcome.finished_ms += by as u64;
        }
    }
    out
}

fn summary(conn: &Connection, run: &str) -> cdb::RunSummary {
    cdb::list_runs(conn, "p1")
        .unwrap()
        .into_iter()
        .find(|r| r.id == run)
        .unwrap()
}

/// The device of `run` named `name`, as the path builder and the policy
/// model take it.
fn device_in(conn: &Connection, run: &str, name: &str) -> corelens_topology::DeviceIn {
    let id = ids_of(conn, run, name);
    cdb::query_input(conn, run)
        .unwrap()
        .into_iter()
        .find(|d| id.contains(&d.device_id))
        .unwrap_or_else(|| panic!("{name} is not in {run}"))
}

/// The window's state, its project p1 holding what `fill` writes.
fn state_with<T>(fill: impl FnOnce(&Connection) -> T) -> (crate::commands::AppState, T) {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let out = {
        let conn = state.db.lock().unwrap();
        fill(&conn)
    };
    (state, out)
}

/// An assistant's tool called over MCP, a device of the project answering
/// on `ssh_port`.
fn tool(state: &crate::commands::AppState, name: &str, args: Value, ssh_port: u16) -> Value {
    let emit = |_: &crate::mcp::Activity| {};
    let emit_change = |_: &crate::mcp::changes::Change| {};
    let host = crate::mcp::Host {
        state,
        templates: None,
        ssh_port,
        emit: &emit,
        changes: None,
        emit_change: &emit_change,
        source: crate::mcp::Source::Mcp { client: None },
        app: None,
    };
    let out = tauri::async_runtime::block_on(crate::mcp::execute(&host, name, args));
    assert!(!out.is_error, "{name}: {}", out.text);
    serde_json::from_str(&out.text).unwrap_or_else(|e| panic!("{name}: {e}: {}", out.text))
}

/// Everything a run is in the database: the runs, their devices, command
/// log lines, replies and marks, every typed row, and the project.
fn snapshot(conn: &Connection) -> BTreeMap<String, Vec<String>> {
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND (name LIKE 'd\\_%' ESCAPE '\\' OR name IN ('projects', 'collection_runs', 'collection_devices', 'command_log', 'command_raw', 'run_marks', 'credentials'))")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(tables.len() > 20, "{tables:?}");
    tables
        .into_iter()
        .map(|t| {
            let mut stmt = conn.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
            let n = stmt.column_count();
            let mut rows: Vec<String> = stmt
                .query_map([], |r| {
                    Ok((0..n)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            rows.sort();
            (t, rows)
        })
        .collect()
}

// ------------------------------------------------------- intent checks

fn intent_run(conn: &Connection, run: &str) -> corelens_intent::Run {
    crate::intent::run_input(conn, &summary(conn, run), catalogs()).unwrap()
}

fn assertions(list: Value) -> Vec<corelens_intent::Assertion> {
    corelens_intent::Document::from_value(
        &json!({ "version": corelens_intent::VERSION, "assertions": list }),
    )
    .unwrap()
    .assertions
}

/// What one cite of a verdict says, to set against what its handle
/// resolves to: device, command, log line and time.
type Said = (String, Option<String>, Option<i64>, Option<i64>);

/// Every cite of `e` (its verdict's, and the rows its representatives
/// were read from) names a device of `run` with the command as its log
/// line has it, that line, and the time: the reply's, inside `window`,
/// or the import's. Each carries its handle, collected into `handles`.
/// A pass and a fail rest on cites; an unjudged verdict says why, and
/// each table it lacks is one that was not collected.
fn intent_cited(
    conn: &Connection,
    run: &str,
    e: &corelens_intent::Evaluated,
    window: std::ops::Range<i64>,
    imported: Option<i64>,
    handles: &mut BTreeMap<String, Said>,
) {
    use corelens_intent::Verdict as V;
    match &e.verdict {
        V::Pass { says, evidence } => assert!(
            !says.is_empty() && !evidence.is_empty(),
            "{}: a pass rests on what was read: {e:?}",
            e.id
        ),
        V::Fail { failures } => {
            assert!(!failures.is_empty(), "{e:?}");
            for f in failures {
                assert!(
                    !f.says.is_empty() && !f.cites.is_empty(),
                    "{}: every failure is cited: {f:?}",
                    e.id
                );
            }
        }
        V::Unjudged { reason, gaps } => {
            assert!(!reason.trim().is_empty(), "{e:?}");
            assert!(
                gaps.iter()
                    .all(|g| !matches!(g.coverage, corelens_intent::Coverage::Collected { .. })),
                "{e:?}"
            );
        }
    }
    for g in &e.not_judged {
        assert!(
            !matches!(g.coverage, corelens_intent::Coverage::Collected { .. }),
            "{}: {g:?}",
            e.id
        );
    }
    let mut cites = e.verdict.cites();
    cites.extend(e.representatives.iter().flat_map(|r| &r.cites));
    let mut logs: BTreeMap<String, Vec<cdb::LogEntry>> = BTreeMap::new();
    let mut names: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in cites {
        assert_eq!(c.run, run, "{}: {c:?}", e.id);
        let name = c
            .name
            .clone()
            .unwrap_or_else(|| panic!("{}: no device name: {c:?}", e.id));
        assert!(
            names
                .entry(name.clone())
                .or_insert_with(|| ids_of(conn, run, &name))
                .contains(&c.device),
            "{}: {} is not {name}'s id in {run}: {c:?}",
            e.id,
            c.device
        );
        let command = c
            .command
            .as_deref()
            .filter(|x| !x.trim().is_empty())
            .unwrap_or_else(|| panic!("{}: no command: {c:?}", e.id));
        let seq = c
            .seq
            .unwrap_or_else(|| panic!("{}: no log line: {c:?}", e.id));
        let at = c.at.unwrap_or_else(|| panic!("{}: no time: {c:?}", e.id));
        let line = logs
            .entry(c.device.clone())
            .or_insert_with(|| cdb::list_log(conn, run, Some(&c.device)).unwrap())
            .iter()
            .find(|l| l.seq == seq)
            .cloned()
            .unwrap_or_else(|| panic!("{}: {name} has no log line {seq} in {run}", e.id));
        assert_eq!(
            (line.cmd.as_str(), line.status.as_str()),
            (command, "ok"),
            "{}: {c:?}",
            e.id
        );
        match imported {
            Some(t) => assert_eq!(
                (c.at_kind, at),
                (corelens_intent::AtKind::Import, t),
                "{}: {c:?}",
                e.id
            ),
            None => {
                assert_eq!(
                    (c.at_kind, Some(at)),
                    (corelens_intent::AtKind::Reply, line.ran_at),
                    "{}: {c:?}",
                    e.id
                );
                assert!(window.contains(&at), "{}: {c:?}", e.id);
            }
        }
        let handle = c.handle.clone();
        assert!(!handle.is_empty(), "{}: no handle: {c:?}", e.id);
        handles.insert(handle, (c.device.clone(), c.command.clone(), c.seq, c.at));
    }
}

/// A spread of `handles`, at most `n`, resolved as `get_evidence` resolves
/// them: each to the device, command, log line and time its cite gave.
fn resolve_some(conn: &Connection, handles: &BTreeMap<String, Said>, n: usize) {
    assert!(!handles.is_empty());
    let step = handles.len().div_ceil(n).max(1);
    for (h, said) in handles.iter().step_by(step) {
        let (c, ..) = found(cite::resolve(conn, "p1", h).unwrap());
        assert_eq!(
            (&c.device, &c.command, c.seq, c.at),
            (&said.0, &said.1, said.2, said.3),
            "{h}"
        );
    }
}

/// Every assertion kind, every kind of end and both kinds of `via`, judged
/// over the campus after the change and over the ASA site's import: each
/// verdict cites the device, the command and the time of what it read, as
/// the run's command log has them, and the handles resolve to the same.
/// The campus's trunk fault fails `trunk_ends_agree` on DIST-1 and VLAN 30.
#[test]
fn every_intent_kind_cites_device_command_and_time() {
    let conn = db();
    let after = write(
        &conn,
        &device_runs(&network("campus", Some("vlan-missing-on-trunk")), T_AFTER),
        "live",
        T_AFTER,
    );
    let (asa, _) = site_asa(&conn);
    let campus = assertions(json!([
        { "id": "vlans", "kind": "vlan_defined_where_carried" },
        { "id": "trunks", "kind": "trunk_ends_agree" },
        { "id": "native", "kind": "native_vlan_agrees", "devices": ["DIST-1", "ACC-3"] },
        { "id": "half", "kind": "no_half_duplex" },
        { "id": "ends", "kind": "link_ends_agree" },
        { "id": "vlan30", "kind": "fact", "table": "vlan", "devices": ["DIST-1", "ACC-3"], "where": [{ "column": "vlan_id", "op": "eq", "value": "30" }], "count": { "op": "eq", "n": 2 } },
        { "id": "reach", "kind": "reachable", "from": { "vlan": 30 }, "to": { "address": "10.100.0.20" } },
        { "id": "apart", "kind": "isolated", "from": { "prefix": "10.10.0.0/24" }, "to": { "device": "CORE-2" } },
        { "id": "via", "kind": "only_through", "from": { "prefix": "10.30.0.0/24" }, "to": { "address": "10.100.0.20" }, "via": { "device": "DIST-1" } },
    ]));
    let site = assertions(json!([
        { "id": "dmz", "kind": "only_through", "from": { "vlan": 10 }, "to": { "address": "172.20.50.10" }, "protocol": "tcp", "port": 443, "via": { "zone": "dmz" } },
        { "id": "web", "kind": "reachable", "from": { "device": "CORE-SW" }, "to": { "prefix": "172.20.50.0/24" }, "protocol": "tcp", "port": 443 },
        { "id": "ssh", "kind": "isolated", "from": { "vlan": 10 }, "to": { "address": "172.20.50.10" }, "protocol": "tcp", "port": 22 },
        { "id": "acl", "kind": "fact", "table": "fw_policy", "devices": ["FW-1"], "where": [{ "column": "action", "op": "eq", "value": "permit" }], "count": { "op": "ge", "n": 1 } },
    ]));

    // Every kind is exercised, every kind of end, and both kinds of via.
    let all: Vec<&corelens_intent::Assertion> = campus.iter().chain(&site).collect();
    let kinds: BTreeSet<&str> = all.iter().map(|a| a.check.kind()).collect();
    assert_eq!(
        kinds,
        corelens_intent::KINDS
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
    );
    let mut ends = BTreeSet::new();
    let mut vias = BTreeSet::new();
    for a in &all {
        let v = serde_json::to_value(a).unwrap();
        for side in ["from", "to"] {
            if let Some(o) = v[side].as_object() {
                ends.extend(o.keys().cloned());
            }
        }
        if let Some(o) = v["via"].as_object() {
            vias.extend(o.keys().cloned());
        }
    }
    assert_eq!(
        ends.iter().map(String::as_str).collect::<Vec<_>>(),
        ["address", "device", "prefix", "vlan"]
    );
    assert_eq!(
        vias.iter().map(String::as_str).collect::<Vec<_>>(),
        ["device", "zone"]
    );

    let mut handles = BTreeMap::new();
    let mut verdicts: BTreeMap<(String, String), &'static str> = BTreeMap::new();
    let mut trunks = None;
    let word = |e: &corelens_intent::Evaluated| {
        if e.verdict.is_pass() {
            "pass"
        } else if e.verdict.is_fail() {
            "fail"
        } else {
            "unjudged"
        }
    };
    for (run, list, window, imported) in [
        (&after, &campus, T_AFTER..T_AFTER + 7_000, None),
        (&asa, &site, T_ASA..T_ASA + 3_000, Some(T_ASA)),
    ] {
        let input = intent_run(&conn, run);
        for e in corelens_intent::evaluate(&input, list) {
            intent_cited(&conn, run, &e, window.clone(), imported, &mut handles);
            verdicts.insert((run.to_string(), e.id.clone()), word(&e));
            if run == &after && e.id == "trunks" {
                trunks = Some(e);
            }
        }
    }
    resolve_some(&conn, &handles, 8);

    let of = |run: &str| -> BTreeMap<&str, &str> {
        verdicts
            .iter()
            .filter(|((r, _), _)| r == run)
            .map(|((_, id), v)| (id.as_str(), *v))
            .collect()
    };
    assert_eq!(
        (of(&after)["trunks"], of(&after)["vlans"]),
        ("fail", "pass"),
        "VLAN 30 is still defined on DIST-1"
    );
    let trunks = trunks.unwrap();
    let corelens_intent::Verdict::Fail { failures } = &trunks.verdict else {
        unreachable!()
    };
    assert!(
        failures
            .iter()
            .all(|f| f.device == "DIST-1" && f.says.contains("VLAN 30")),
        "{failures:#?}"
    );
    assert_eq!(of(&asa)["dmz"], "pass");
    assert_eq!(
        of(&asa)["ssh"],
        "pass",
        "the inside list lets only HTTPS through to the web server"
    );
}

/// What a run cannot say is never read as a pass. On the ASA site's
/// import, where one of ACC-SW's commands timed out: a count of none on
/// the table it alone fills, an assertion of a kind this build does not
/// know, a device the run does not hold, a flow the firewall decides on a
/// port not given, and a flow that leaves the collected network, are each
/// unjudged with the reason; over every device, ACC-SW is listed as not
/// judged with the timeout. Where the same table was collected, the same
/// count fails and passes as the rows say, and the run that lost it is a
/// transition away from that verdict.
#[test]
fn what_a_run_cannot_say_is_never_read_as_a_pass() {
    let conn = db();
    let read = device_runs(&network("site-asa", None), T_ASA);
    let (lost, timed_out) = timed_out(read.clone());
    let asa = write(&conn, &lost, "import", T_ASA);
    let whole = write(&conn, &later(&read, DAY), "import", T_ASA + DAY);
    let acc = ids_of(&conn, &asa, TIMES_OUT);
    let line = cdb::list_log(&conn, &asa, Some(&acc[0]))
        .unwrap()
        .into_iter()
        .find(|l| l.cmd == timed_out)
        .unwrap();
    assert_eq!(line.status, "timeout");
    let table = line.feeds[0].clone();

    let list = assertions(json!([
        { "id": "none-here", "kind": "fact", "table": table, "devices": [TIMES_OUT], "count": { "op": "eq", "n": 0 } },
        { "id": "some-here", "kind": "fact", "table": table, "devices": [TIMES_OUT], "count": { "op": "ge", "n": 1 } },
        { "id": "none-anywhere", "kind": "fact", "table": table, "count": { "op": "eq", "n": 0 } },
        { "id": "some-anywhere", "kind": "fact", "table": table, "count": { "op": "ge", "n": 1 } },
        { "id": "newer", "kind": "vlans_are_purple", "devices": [TIMES_OUT] },
        { "id": "core-9", "kind": "no_half_duplex", "devices": ["CORE-9"] },
        { "id": "no-port", "kind": "reachable", "from": { "vlan": 10 }, "to": { "address": "172.20.50.10" } },
        { "id": "no-port-apart", "kind": "isolated", "from": { "vlan": 10 }, "to": { "address": "172.20.50.10" } },
        { "id": "outside", "kind": "reachable", "from": { "vlan": 10 }, "to": { "address": "192.0.2.77" }, "protocol": "tcp", "port": 443 },
        { "id": "outside-apart", "kind": "isolated", "from": { "vlan": 10 }, "to": { "address": "192.0.2.77" }, "protocol": "tcp", "port": 443 },
    ]));
    let lost = corelens_intent::evaluate(&intent_run(&conn, &asa), &list);
    let by = |id: &str| lost.iter().find(|e| e.id == id).unwrap();
    let mut handles = BTreeMap::new();
    for e in &lost {
        intent_cited(&conn, &asa, e, T_ASA..T_ASA + 1, Some(T_ASA), &mut handles);
    }
    for id in [
        "none-here",
        "some-here",
        "newer",
        "core-9",
        "no-port",
        "no-port-apart",
        "outside",
        "outside-apart",
    ] {
        let corelens_intent::Verdict::Unjudged { gaps, .. } = &by(id).verdict else {
            panic!("{id} was judged: {:#?}", by(id))
        };
        if id.ends_with("-here") {
            let gap = gaps
                .iter()
                .find(|g| g.name == TIMES_OUT && g.table == table)
                .unwrap_or_else(|| panic!("{id}: {gaps:?}"));
            assert!(
                matches!(&gap.coverage, corelens_intent::Coverage::Failed { command, status, .. } if *command == timed_out && status == "timeout"),
                "{gap:?}"
            );
        }
    }
    assert!(by("newer").verdict.cites().is_empty());
    // Over every device, a verdict reached over the rest lists ACC-SW as
    // not judged, with the timeout.
    for id in ["none-anywhere", "some-anywhere"] {
        if !by(id).verdict.is_unjudged() {
            let gap = by(id)
                .not_judged
                .iter()
                .find(|g| g.name == TIMES_OUT && g.table == table);
            assert!(
                gap.is_some_and(|g| matches!(g.coverage, corelens_intent::Coverage::Failed { .. })),
                "{id}: judged over the rest, ACC-SW is listed as not judged: {:#?}",
                by(id)
            );
        }
    }

    // Collected, the same counts are judged by the rows; losing the table
    // is a change of verdict, not a pass kept.
    let held = corelens_intent::evaluate(&intent_run(&conn, &whole), &list);
    let held_by = |id: &str| held.iter().find(|e| e.id == id).unwrap();
    assert!(
        held_by("none-here").verdict.is_fail() && held_by("some-here").verdict.is_pass(),
        "{:#?}",
        &held[..2]
    );
    let moved = crate::intent::transitions(&held, &lost);
    for id in ["none-here", "some-here"] {
        let t = moved
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("{id}: {moved:?}"));
        assert_eq!(t.to, "unjudged", "{t:?}");
    }
}

// ------------------------------------------------- failure sweep, what_if

/// The ASA site's DMZ port marked down over the run taken while it
/// worked: what_if says FW-1 loses the DMZ subnet and its way to the web
/// server, each cited by device, command and reply time. The run taken
/// after the port really lost link shows the same: the subnet gone from
/// FW-1's routes and no path to the server. The run's rows, its log, its
/// replies and the project are as they were, and no device was asked
/// anything.
#[test]
fn a_failure_what_if_reports_is_what_the_scenario_shows_and_nothing_changes() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let fake = rt.block_on(crate::mcp::fake_device::FakeDevice::start());
    let (state, (base, down)) = state_with(|conn| {
        let worked = device_runs(&network("site-asa", None), T_ASA);
        let base = write(conn, &worked, "live", T_ASA);
        // The scenario changes FW-1's replies alone.
        let mut after: Vec<DeviceRun> = device_runs_of(
            &network("site-asa", Some("interface-down")),
            T_ASA + DAY,
            |n| n == "FW-1",
        );
        after.extend(
            later(&worked, DAY)
                .into_iter()
                .filter(|r| r.prompt != "FW-1#"),
        );
        let down = write(conn, &after, "live", T_ASA + DAY);
        (base, down)
    });
    let before = snapshot(&state.db.lock().unwrap());

    let args = json!({ "op": "failure", "run_id": base, "down_links": [{ "target": "FW-1", "interface": "GigabitEthernet1/3" }], "flows": [{ "from": "FW-1", "to": "172.20.50.10" }] });
    let a = tool(&state, "what_if", args.clone(), fake.port);
    assert_eq!(a["limits"], json!(corelens_impact::sweep::LIMITS));
    assert_eq!(
        (a["run"]["id"].as_str(), a["run"]["source"].as_str()),
        (Some(base.as_str()), Some("live"))
    );
    let prefixes = a["prefixes"].as_array().unwrap();
    let dmz = prefixes
        .iter()
        .find(|p| p["device"] == "FW-1" && p["prefix"] == "172.20.50.0/24")
        .unwrap_or_else(|| panic!("FW-1 loses the DMZ: {prefixes:#?}"));
    assert_eq!(dmz["loss"], "connected_down", "{dmz}");
    for p in prefixes {
        let cites = p["cites"].as_array().unwrap();
        assert!(!cites.is_empty(), "{p}");
        for c in cites {
            let at = c["at"].as_i64().unwrap();
            assert!((T_ASA..T_ASA + 3_000).contains(&at), "{p}");
            let conn = state.db.lock().unwrap();
            let id = ids_of(&conn, &base, c["device"].as_str().unwrap());
            assert!(
                cdb::list_log(&conn, &base, Some(&id[0]))
                    .unwrap()
                    .iter()
                    .any(|l| l.cmd == c["command"].as_str().unwrap() && l.ran_at == Some(at)),
                "{c}"
            );
        }
    }
    let flows = a["flows"].as_array().unwrap();
    assert_eq!(flows.len(), 1);
    for f in flows {
        // Delivered to the DMZ before; after, the default route takes it
        // out of the collected network, which is no verdict of its own.
        assert!(
            f["before"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["ending"]["kind"] == "delivered"),
            "{f}"
        );
        assert_eq!(f["result"]["kind"], "unjudged", "{f}");
        assert!(
            f["result"]["reason"]
                .as_str()
                .unwrap()
                .starts_with("leaves the collected network at FW-1"),
            "{f}"
        );
        for p in f["before"]
            .as_array()
            .unwrap()
            .iter()
            .chain(f["after"].as_array().unwrap())
        {
            for h in p["hops"].as_array().unwrap() {
                assert!(
                    !h["cites"].as_array().unwrap().is_empty(),
                    "every hop is cited: {h}"
                );
            }
        }
    }

    // The scenario, collected after the port lost link, shows the same.
    let conn = state.db.lock().unwrap();
    let fw = |run: &str| {
        cdb::read_table(&conn, run, "route", Some(&ids_of(&conn, run, "FW-1")[0])).unwrap()
    };
    let holds = |rows: &[Value], prefix: &str| {
        let net = prefix.split('/').next().unwrap();
        rows.iter().any(|r| {
            r["prefix"]
                .as_str()
                .is_some_and(|p| p.split('/').next() == Some(net))
        })
    };
    let (was, now) = (fw(&base), fw(&down));
    for p in prefixes.iter().filter(|p| p["device"] == "FW-1") {
        let prefix = p["prefix"].as_str().unwrap();
        assert!(
            holds(&was, prefix) && !holds(&now, prefix),
            "{prefix} is in FW-1's routes while it worked and not after: {p}"
        );
    }
    let devices = cdb::query_input(&conn, &down).unwrap();
    for f in flows {
        let traced = corelens_path::trace_run(
            &devices,
            &corelens_path::Request {
                from: f["from"].as_str().unwrap().into(),
                to: "172.20.50.10".into(),
                ..Default::default()
            },
        );
        let endings: Vec<Value> = traced
            .forward
            .paths
            .iter()
            .map(|p| serde_json::to_value(&p.ending).unwrap())
            .collect();
        let predicted: Vec<Value> = f["after"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["ending"].clone())
            .collect();
        assert_eq!(
            endings, predicted,
            "the scenario ends the flow where what_if said it would"
        );
    }
    drop(conn);

    // Asked again it says the same; and nothing was changed or asked.
    assert_eq!(tool(&state, "what_if", args, fake.port), a);
    assert_eq!(snapshot(&state.db.lock().unwrap()), before);
    assert!(fake.asked_all().is_empty(), "{:?}", fake.asked_all());
    let audit: Vec<(String, String)> = state
        .db
        .lock()
        .unwrap()
        .prepare("SELECT address, command FROM mcp_audit WHERE tool = 'what_if'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(audit.len(), 2);
    assert!(
        audit.iter().all(|(a, c)| a.is_empty() && c.is_empty()),
        "{audit:?}"
    );
}

// ------------------------------------------- policy model and emitters

use corelens_policy::model::{Action as PolicyAction, Addr, AddrRef, Rule, Svc, SvcRef};
use corelens_policy::{emit, Map, PolicySet, Target};

/// A prefix as `a.b.c.d/len`, from a prefix, a host, or an address and a
/// dotted mask.
fn net_word(s: &str) -> String {
    let s = s.trim();
    if let Some((a, m)) = s.split_once(' ') {
        let m: std::net::Ipv4Addr = m.trim().parse().unwrap_or_else(|_| panic!("{s}"));
        return format!("{a}/{}", u32::from(m).count_ones());
    }
    if s.contains('/') {
        s.to_string()
    } else {
        format!("{s}/32")
    }
}

fn addr_word(a: &Addr) -> String {
    match a {
        Addr::Any => "any".into(),
        Addr::Net { net } => net_word(net),
        Addr::Range { from, to } => format!("{from}-{to}"),
        Addr::Fqdn { name } => format!("fqdn:{name}"),
        Addr::Other { item, .. } => format!("other:{item}"),
    }
}

fn svc_word(s: &Svc) -> String {
    match s {
        Svc::Any | Svc::Proto { proto: 0, .. } => "any".into(),
        Svc::Proto {
            proto: p @ (6 | 17),
            ports,
        } => match ports.unwrap_or((1, 65535)) {
            (1, 65535) => format!("{p}/any"),
            (a, z) => format!("{p}/{a}-{z}"),
        },
        Svc::Proto { proto, .. } => proto.to_string(),
        Svc::Other { item, .. } => format!("other:{item}"),
    }
}

/// What a rule's addresses stand for, every name resolved; none is any.
fn addrs(rule: &Rule, refs: &[AddrRef]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for r in refs {
        assert!(
            r.unresolved.is_empty(),
            "{}: {} is not resolved, and the rule was translated",
            rule.label(),
            r.written
        );
        out.extend(r.resolved.iter().map(addr_word));
    }
    if out.is_empty() || out.contains("any") {
        return ["any".to_string()].into();
    }
    out
}

fn svcs(rule: &Rule, refs: &[SvcRef]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for r in refs {
        assert!(
            r.unresolved.is_empty(),
            "{}: {} is not resolved, and the rule was translated",
            rule.label(),
            r.written
        );
        out.extend(r.resolved.iter().map(svc_word));
    }
    if out.is_empty() || out.contains("any") {
        return ["any".to_string()].into();
    }
    out
}

/// Each cite resolves, as `get_evidence` resolves a handle, to the row of
/// the run it names, with the same command, log line and time.
fn policy_cites_resolve<'c>(
    conn: &Connection,
    run: &str,
    cites: impl Iterator<Item = &'c corelens_policy::Cite>,
) {
    let mut seen = BTreeSet::new();
    for c in cites {
        let h = c.handle(run);
        if !seen.insert(h.clone()) {
            continue;
        }
        let (back, ..) =
            found(cite::resolve(conn, "p1", &h).unwrap_or_else(|e| panic!("{h}: {e}")));
        assert_eq!(
            (back.command.as_deref(), back.seq, back.at),
            (c.command.as_deref(), c.seq, c.at),
            "{h}"
        );
        assert!(back.command.is_some() && back.at.is_some(), "{h}");
    }
    assert!(!seen.is_empty());
}

/// FortiOS configuration text read back as Corelens reads a FortiGate's
/// over SSH (`fortios_cli`): each block's entries, by its table.
struct Fgt(BTreeMap<String, Vec<Value>>);

impl Fgt {
    fn read(text: &str) -> Fgt {
        let mut out: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for b in corelens_collect::readers::fortios_cli::blocks(text).unwrap() {
            out.entry(corelens_collect::api::fortios::cmdb_table(&b.path).to_string())
                .or_default()
                .extend(b.results);
        }
        Fgt(out)
    }

    fn entries(&self, table: &str) -> &[Value] {
        self.0.get(table).map(Vec::as_slice).unwrap_or(&[])
    }

    fn entry(&self, table: &str, name: &str) -> Option<&Value> {
        self.entries(table)
            .iter()
            .find(|e| e["name"].as_str() == Some(name))
    }

    fn names(v: &Value) -> Vec<String> {
        match v {
            Value::Array(a) => a
                .iter()
                .filter_map(|x| x.get("name").and_then(Value::as_str).or(x.as_str()))
                .map(str::to_string)
                .collect(),
            Value::String(s) => s
                .split_whitespace()
                .map(|w| w.trim_matches('"').to_string())
                .collect(),
            _ => Vec::new(),
        }
    }

    fn addr(&self, name: &str, out: &mut BTreeSet<String>) {
        if name == "all" {
            out.insert("any".into());
        } else if let Some(e) = self.entry("firewall/address", name) {
            out.insert(match e["type"].as_str() {
                Some("iprange") => format!(
                    "{}-{}",
                    e["start-ip"].as_str().unwrap(),
                    e["end-ip"].as_str().unwrap()
                ),
                Some("fqdn") => format!("fqdn:{}", e["fqdn"].as_str().unwrap()),
                _ => net_word(
                    e["subnet"]
                        .as_str()
                        .unwrap_or_else(|| panic!("{name}: {e}")),
                ),
            });
        } else if let Some(e) = self.entry("firewall/addrgrp", name) {
            for m in Fgt::names(&e["member"]) {
                self.addr(&m, out);
            }
        } else if let Some(e) = self.entry("firewall/vip", name) {
            // A virtual IP stands for its server.
            for m in e["mappedip"].as_array().unwrap() {
                out.insert(net_word(m["range"].as_str().unwrap()));
            }
        } else {
            panic!("the text names the address {name} and does not define it");
        }
    }

    fn svc(&self, name: &str, out: &mut BTreeSet<String>) {
        if name == "ALL" {
            out.insert("any".into());
        } else if let Some(e) = self.entry("firewall.service/custom", name) {
            for (key, proto) in [("tcp-portrange", 6), ("udp-portrange", 17)] {
                for r in e[key].as_str().unwrap_or("").split_whitespace() {
                    let r = r.split(':').next().unwrap();
                    let (a, z) = r.split_once('-').unwrap_or((r, r));
                    out.insert(svc_word(&Svc::Proto {
                        proto,
                        ports: Some((a.parse().unwrap(), z.parse().unwrap())),
                    }));
                }
            }
            match e["protocol"].as_str() {
                Some("ICMP") => {
                    out.insert("1".into());
                }
                Some("IP") => {
                    out.insert(
                        e["protocol-number"]
                            .to_string()
                            .trim_matches('"')
                            .to_string(),
                    );
                }
                _ => {}
            }
        } else if let Some(e) = self.entry("firewall.service/group", name) {
            for m in Fgt::names(&e["member"]) {
                self.svc(&m, out);
            }
        } else {
            panic!("the text names the service {name} and does not define it");
        }
    }

    fn set(&self, v: &Value, one: impl Fn(&str, &mut BTreeSet<String>)) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for n in Fgt::names(v) {
            one(&n, &mut out);
        }
        if out.contains("any") {
            return ["any".to_string()].into();
        }
        out
    }
}

/// ASA configuration text read back as Corelens reads an ASA's: the
/// access lists, their bindings and the objects, each answered as an ASA
/// answers `show running-config <what>` (the statements of that kind,
/// each with its indented lines) and read by the parser its catalog
/// gives the command, into a run and from it a policy set.
fn asa_read_back(text: &str) -> PolicySet {
    const READ: [(&str, &str); 6] = [
        ("show running-config access-list", "access-list "),
        ("show running-config access-group", "access-group "),
        ("show running-config object network", "object network "),
        (
            "show running-config object-group network",
            "object-group network ",
        ),
        ("show running-config object service", "object service "),
        (
            "show running-config object-group service",
            "object-group service ",
        ),
    ];
    let mut statements: Vec<String> = Vec::new();
    for line in text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('!'))
    {
        match statements.last_mut() {
            Some(last) if line.starts_with(' ') => {
                last.push_str(line);
                last.push('\n');
            }
            _ => statements.push(format!("{line}\n")),
        }
    }
    let reply = |cmd: &str| {
        READ.iter()
            .find(|(c, _)| *c == cmd.trim())
            .map(|(_, kind)| {
                statements
                    .iter()
                    .filter(|s| s.starts_with(kind))
                    .cloned()
                    .collect::<String>()
            })
    };
    let catalog = catalogs().iter().find(|c| c.os == "cisco_asa").unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..Default::default()
    };
    let run = corelens_collect::reply::device_run_from_replies(
        catalog,
        "192.0.2.1",
        "FW-NEW#",
        reply,
        &options,
        T_FGT as u64,
    );
    let conn = db();
    let id = write(&conn, &[run], "import", T_FGT);
    PolicySet::read(&cdb::query_input(&conn, &id).unwrap()[0])
}

/// The simulated ASA's policy as FortiOS: every rule is a policy of the
/// text or listed, with its rows, as not translated, never both; the
/// policies keep the ASA's order; and each, read back as Corelens reads a
/// FortiGate, allows or denies exactly the sources, destinations and
/// services the ASA line did, entering by the interface its list is bound
/// on: nothing widened or narrowed. What the text takes as given (where
/// traffic leaves) is an assumption citing the rule.
#[test]
fn the_asa_as_fortios_translates_each_rule_whole_or_lists_it() {
    let conn = db();
    let run = write(
        &conn,
        &device_runs(&network("site-asa", None), T_ASA),
        "live",
        T_ASA,
    );
    let fw = device_in(&conn, &run, "FW-1");
    let set = PolicySet::read(&fw);
    assert_eq!(
        set.rules.len() + set.skipped.len(),
        fw.rows("fw_policy").len()
    );
    let map = Map::new(&[
        ("outside", "port1"),
        ("inside", "port2"),
        ("dmz", "port3"),
        ("management", "mgmt"),
    ]);
    let r = emit(&set, Target::Fortios, &map);
    assert!(
        r.not_mapped.iter().all(|n| !n.cites.is_empty()),
        "{:#?}",
        r.not_mapped
    );
    policy_cites_resolve(
        &conn,
        &run,
        set.rules
            .iter()
            .map(|x| &x.cite)
            .chain(r.not_mapped.iter().flat_map(|n| &n.cites)),
    );
    let listed: BTreeSet<&str> = r.not_mapped.iter().map(|n| n.subject.as_str()).collect();
    let back = Fgt::read(&r.text);
    let policies = back.entries("firewall/policy");
    let name_of = |rule: &Rule| {
        rule.name
            .clone()
            .unwrap_or_else(|| rule.label().replace(" line ", "-"))
    };

    let mut translated = Vec::new();
    for rule in &set.rules {
        let written = policies
            .iter()
            .find(|p| p["name"].as_str() == Some(name_of(rule).as_str()));
        if listed.contains(rule.label().as_str()) {
            assert!(
                written.is_none(),
                "{} is listed as not translated and is in the text",
                rule.label()
            );
            continue;
        }
        let p = written.unwrap_or_else(|| {
            panic!(
                "{} is neither in the text nor listed\n{}",
                rule.label(),
                r.text
            )
        });
        translated.push(name_of(rule));
        let what = rule.label();
        let action = match rule.action {
            PolicyAction::Allow => "accept",
            PolicyAction::Deny => "deny",
            PolicyAction::Other(ref w) => panic!("{what}: {w} was translated"),
        };
        assert_eq!(p["action"].as_str(), Some(action), "{what}: {p}");
        assert_eq!(
            p["status"].as_str() != Some("disable"),
            rule.enabled,
            "{what}: {p}"
        );
        let mapped = |zones: &[String]| -> Vec<String> {
            if zones.is_empty() {
                vec!["any".into()]
            } else {
                zones.iter().map(|z| map.interfaces[z].clone()).collect()
            }
        };
        assert_eq!(
            Fgt::names(&p["srcintf"]),
            mapped(&rule.from.zones),
            "{what}: {p}"
        );
        let dst_names = Fgt::names(&p["dstaddr"]);
        let to_vip = dst_names
            .iter()
            .all(|n| back.entry("firewall/vip", n).is_some());
        if !rule.to.zones.is_empty() || !to_vip {
            assert_eq!(
                Fgt::names(&p["dstintf"]),
                mapped(&rule.to.zones),
                "{what}: {p}"
            );
        }
        assert_eq!(
            back.set(&p["srcaddr"], |n, o| back.addr(n, o)),
            addrs(rule, &rule.src),
            "{what}: sources\n{}",
            r.text
        );
        assert_eq!(
            back.set(&p["dstaddr"], |n, o| back.addr(n, o)),
            addrs(rule, &rule.dst),
            "{what}: destinations\n{}",
            r.text
        );
        assert_eq!(
            back.set(&p["service"], |n, o| back.svc(n, o)),
            svcs(rule, &rule.services),
            "{what}: services\n{}",
            r.text
        );
        if rule.to.zones.is_empty() && !to_vip {
            assert!(
                r.assumptions
                    .iter()
                    .any(|a| a.text.contains("dstintf any") && a.cites.contains(&rule.cite)),
                "{what}: where it leaves is an assumption"
            );
        }
    }
    // An ASA denies what enters and leaves by one interface, so each target
    // interface that stands for exactly one of the ASA's opens with a deny to
    // itself; after them come the ASA's rules, in its order, and no more.
    let own: Vec<String> = map
        .targets()
        .into_iter()
        .filter(|i| map.interfaces.values().filter(|v| *v == i).count() == 1)
        .collect();
    assert!(!own.is_empty(), "{map:?}");
    let order: Vec<String> = policies
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect();
    let (head, rest) = order.split_at(own.len().min(order.len()));
    for (name, p) in head.iter().zip(policies.iter()) {
        assert!(
            name.starts_with("same-interface-"),
            "{name} opens the policy, not a deny within one interface: {order:?}"
        );
        let i = Fgt::names(&p["srcintf"]);
        assert_eq!(i.len(), 1, "{p}");
        assert!(
            own.contains(&i[0]),
            "{name}: {} is not an interface standing for one of the ASA's: {own:?}",
            i[0]
        );
        assert_eq!(Fgt::names(&p["dstintf"]), i, "{p}");
        assert_eq!(p["action"].as_str(), Some("deny"), "{p}");
        assert_eq!(
            (
                Fgt::names(&p["srcaddr"]),
                Fgt::names(&p["dstaddr"]),
                Fgt::names(&p["service"])
            ),
            (
                vec!["all".to_string()],
                vec!["all".to_string()],
                vec!["ALL".to_string()]
            ),
            "{p}"
        );
    }
    let mut denied: Vec<String> = head
        .iter()
        .zip(policies.iter())
        .map(|(_, p)| Fgt::names(&p["srcintf"])[0].clone())
        .collect();
    denied.sort();
    let mut want = own.clone();
    want.sort();
    assert_eq!(
        denied, want,
        "one deny within each interface standing for one of the ASA's"
    );
    assert_eq!(
        rest,
        translated.as_slice(),
        "after them the policies keep the ASA's order and are no more than its rules"
    );
    assert!(translated.len() >= 10, "{translated:?}");
}

/// The simulated FortiGate's policy as an ASA: every policy is in the text
/// or listed, never both; read back as Corelens reads an ASA, each list
/// bound inbound on a mapped interface holds, in the FortiGate's order,
/// exactly the policies that enter there, each with the same sources,
/// destinations, services and action, and ends in the deny FortiOS's
/// policy 0 stood for. Where a policy said where traffic leaves, which an
/// ASA list cannot, the assumption cites it.
#[test]
fn the_fortigate_as_an_asa_translates_each_policy_whole_or_lists_it() {
    let conn = db();
    let run = branch_fgt(&conn);
    let fgt = device_in(&conn, &run, "FGT-1");
    let set = PolicySet::read(&fgt);
    assert!(
        !set.rules.is_empty(),
        "FGT-1's policy is read from its replies over SSH"
    );
    assert_eq!(
        set.rules.len() + set.skipped.len(),
        fgt.rows("fw_policy").len()
    );
    let map = Map::new(&[
        ("VL10-USERS", "inside"),
        ("VL20-VOICE", "voice"),
        ("VL99-MGMT", "mgmt"),
        ("virtual-wan-link", "outside"),
        ("HQ-VPN", "outside"),
    ]);
    let r = emit(&set, Target::Asa, &map);
    assert!(
        r.not_mapped.iter().all(|n| !n.cites.is_empty()),
        "{:#?}",
        r.not_mapped
    );
    policy_cites_resolve(
        &conn,
        &run,
        set.rules
            .iter()
            .map(|x| &x.cite)
            .chain(r.not_mapped.iter().flat_map(|n| &n.cites)),
    );
    let listed: BTreeSet<&str> = r.not_mapped.iter().map(|n| n.subject.as_str()).collect();
    let back = asa_read_back(&r.text);
    assert!(
        back.rules.iter().all(|x| x.unresolved().is_empty()),
        "every name the text uses it defines: {:?}",
        back.rules
            .iter()
            .flat_map(|x| x.unresolved())
            .collect::<Vec<_>>()
    );

    let translated: Vec<&Rule> = set
        .rules
        .iter()
        .filter(|x| !listed.contains(x.label().as_str()))
        .collect();
    let mut lines = 0;
    for iface in BTreeSet::<&String>::from_iter(map.interfaces.values()) {
        let list = back
            .bindings
            .iter()
            .find(|b| b.interface.as_deref() == Some(iface.as_str()) && b.direction == "in")
            .unwrap_or_else(|| panic!("no list bound in on {iface}\n{}", r.text))
            .list
            .clone();
        let held: Vec<&Rule> = back
            .rules
            .iter()
            .filter(|x| x.list.as_deref() == Some(list.as_str()))
            .collect();
        let (last, held) = held.split_last().unwrap();
        assert_eq!(
            (
                &last.action,
                addrs(last, &last.src),
                addrs(last, &last.dst),
                svcs(last, &last.services)
            ),
            (
                &PolicyAction::Deny,
                ["any".to_string()].into(),
                ["any".to_string()].into(),
                ["any".to_string()].into()
            ),
            "{list} ends in a deny"
        );
        let enters: Vec<&&Rule> = translated
            .iter()
            .filter(|x| {
                x.from.zones.is_empty() || x.from.zones.iter().any(|z| &map.interfaces[z] == iface)
            })
            .collect();
        assert_eq!(held.len(), enters.len(), "{list}\n{}", r.text);
        for (line, rule) in held.iter().zip(&enters) {
            let what = format!("{} as {}", rule.label(), line.label());
            assert_eq!(line.action, rule.action, "{what}");
            assert_eq!(
                addrs(line, &line.src),
                addrs(rule, &rule.src),
                "{what}: sources\n{}",
                r.text
            );
            assert_eq!(
                addrs(line, &line.dst),
                addrs(rule, &rule.dst),
                "{what}: destinations\n{}",
                r.text
            );
            assert_eq!(
                svcs(line, &line.services),
                svcs(rule, &rule.services),
                "{what}: services\n{}",
                r.text
            );
            assert_eq!(line.enabled, rule.enabled, "{what}");
        }
        lines += held.len() + 1;
    }
    assert_eq!(
        back.rules.len(),
        lines,
        "nothing else is in the text's lists"
    );
    for rule in &set.rules {
        if listed.contains(rule.label().as_str()) {
            assert!(translated.iter().all(|x| x.label() != rule.label()));
        } else if !rule.to.zones.is_empty() {
            assert!(
                r.assumptions
                    .iter()
                    .any(|a| a.text.contains("cannot say that") && a.cites.contains(&rule.cite)),
                "{}: where it leaves is an assumption",
                rule.label()
            );
        }
    }
    assert!(!translated.is_empty());
}

// ------------------------------------------------- PAN-OS object reader

/// The Palo Alto edge's rule that names its objects (`it-to-dmz-mgmt`,
/// from IT-NET to the group DMZ-SERVERS on the group SVC-DMZ-MGMT) over
/// the run as the database holds it: decided, Allow for a server's admin
/// port and the deny-all for an address outside the group, each decision
/// resting on replies of the run's own log with their time; an intent
/// over it passes on the same cites. With the group's definition gone
/// from the configuration the rule cannot be decided: Undetermined, never
/// Allow, the name listed as not resolved, and the intent unjudged.
#[test]
fn a_panos_rule_naming_objects_is_decided_and_an_unresolved_one_is_undetermined() {
    use corelens_path::firewall::Verdict as Fw;
    let conn = db();
    let run = edge_pa(&conn, |_| {});
    let renamed = edge_pa(&conn, |c| {
        assert!(c.contains("<entry name=\"DMZ-SERVERS\">"));
        *c = c.replace(
            "<entry name=\"DMZ-SERVERS\">",
            "<entry name=\"DMZ-SERVERS-RETIRED\">",
        );
    });
    let decide = |run: &str, to: &str, port: u16| {
        let devices = cdb::query_input(&conn, run).unwrap();
        let out = corelens_path::trace_run(
            &devices,
            &corelens_path::Request {
                from: "10.60.20.21".into(),
                to: to.into(),
                protocol: Some("tcp".into()),
                port: Some(port),
                ..Default::default()
            },
        );
        let path = out
            .forward
            .paths
            .first()
            .unwrap_or_else(|| panic!("no path to {to}"));
        let hop = path
            .hops
            .iter()
            .find(|h| h.device == "PA-EDGE-1")
            .unwrap_or_else(|| panic!("{to} is not through the firewall: {path:#?}"));
        hop.firewall.clone().unwrap()
    };
    let pa = ids_of(&conn, &run, "PA-EDGE-1");
    let log = cdb::list_log(&conn, &run, Some(&pa[0])).unwrap();
    let at = log
        .iter()
        .find(|l| l.cmd == "show config running")
        .and_then(|l| l.ran_at)
        .unwrap();
    assert!((T_PA..T_PA + 2_000).contains(&at));

    for (to, port, verdict, policy) in [
        ("172.20.60.10", 8443, Fw::Allow, "it-to-dmz-mgmt (10)"),
        ("172.20.60.25", 2222, Fw::Allow, "it-to-dmz-mgmt (10)"),
        ("172.20.60.50", 8443, Fw::Deny, "deny-all (11)"),
    ] {
        let v = decide(&run, to, port);
        assert_eq!(
            (v.verdict, v.policy.as_deref()),
            (verdict, Some(policy)),
            "{to}:{port}: {}",
            v.reason
        );
        assert!(!v.commands.is_empty(), "{to}:{port}");
        let cited: Vec<(&str, Option<i64>)> = v
            .commands
            .iter()
            .map(|step| {
                log.iter()
                    .find(|l| &l.step_id == step && l.status == "ok")
                    .map(|l| (l.cmd.as_str(), l.ran_at))
                    .unwrap_or_else(|| panic!("{step} is no reply in the run's log"))
            })
            .collect();
        assert_eq!(cited[0].0, "show running security-policy", "{cited:?}");
        if verdict == Fw::Allow {
            assert_eq!(
                cited.last().unwrap().0,
                "show config running",
                "the objects' reply: {cited:?}"
            );
        }
        assert!(cited.iter().all(|(_, t)| *t == Some(at)), "{cited:?}");
    }
    let set = PolicySet::read(&device_in(&conn, &run, "PA-EDGE-1"));
    let rule = set
        .rules
        .iter()
        .find(|r| r.name.as_deref() == Some("it-to-dmz-mgmt"))
        .unwrap();
    assert!(rule.unresolved().is_empty(), "{rule:?}");
    assert_eq!(
        addrs(rule, &rule.dst),
        ["172.20.60.10/32".to_string(), "172.20.60.25/32".to_string()].into()
    );
    assert_eq!(
        svcs(rule, &rule.services),
        ["6/2222-2222".to_string(), "6/8443-8443".to_string()].into()
    );

    let admin = assertions(
        json!([{ "id": "admin", "kind": "reachable", "from": { "address": "10.60.20.21" }, "to": { "address": "172.20.60.10" }, "protocol": "tcp", "port": 8443 }]),
    );
    let e = corelens_intent::evaluate(&intent_run(&conn, &run), &admin).remove(0);
    assert!(e.verdict.is_pass(), "{e:#?}");
    let mut handles = BTreeMap::new();
    intent_cited(&conn, &run, &e, T_PA..T_PA + 2_000, None, &mut handles);
    assert!(
        e.verdict
            .cites()
            .iter()
            .any(|c| c.name.as_deref() == Some("PA-EDGE-1")),
        "{e:#?}"
    );

    // The group no longer defined: undecided, and never allowed.
    for (to, port) in [
        ("172.20.60.10", 8443),
        ("172.20.60.25", 2222),
        ("172.20.60.50", 8443),
    ] {
        let v = decide(&renamed, to, port);
        assert_eq!(
            (v.verdict, v.policy.as_deref()),
            (Fw::Undetermined, Some("it-to-dmz-mgmt (10)")),
            "{to}:{port}: {}",
            v.reason
        );
    }
    let set = PolicySet::read(&device_in(&conn, &renamed, "PA-EDGE-1"));
    let rule = set
        .rules
        .iter()
        .find(|r| r.name.as_deref() == Some("it-to-dmz-mgmt"))
        .unwrap();
    assert_eq!(rule.unresolved(), vec!["DMZ-SERVERS".to_string()]);
    assert!(
        set.unresolved()
            .iter()
            .any(|u| format!("{u:?}").contains("DMZ-SERVERS")),
        "{:?}",
        set.unresolved()
    );
    let e = corelens_intent::evaluate(&intent_run(&conn, &renamed), &admin).remove(0);
    assert!(e.verdict.is_unjudged(), "{e:#?}");
}

// ---------------------------------------------------------- run timeline

/// The campus while it worked, marked known-good; DIST-1 alone after the
/// change; and the whole campus a day later. "What changed since it last
/// worked" compares the newest with the run marked, not with the run
/// before it, says so, and cites every fact's earlier side to that run's
/// own replies: device, command and time.
#[test]
fn what_changed_since_it_last_worked_cites_the_run_it_compares_with() {
    // Between the two, a run that read DIST-1 alone: the run before the
    // newest, and not the one marked.
    let (state, (base, middle, newest)) = state_with(|conn| {
        let base = write(
            conn,
            &device_runs(&network("campus", None), T_BASE),
            "live",
            T_BASE,
        );
        let changed = device_runs(&network("campus", Some("vlan-missing-on-trunk")), T_AFTER);
        let dist1: Vec<DeviceRun> = changed
            .iter()
            .filter(|r| r.prompt == "DIST-1#")
            .cloned()
            .collect();
        let middle = write(conn, &dist1, "live", T_AFTER);
        let newest = write(conn, &later(&changed, DAY), "live", T_AFTER + DAY);
        cdb::set_run_mark(
            conn,
            &base,
            true,
            false,
            "working before the change window",
            1,
        )
        .unwrap();
        (base, middle, newest)
    });
    let a = tool(&state, "history", json!({ "op": "what_changed" }), 22);
    assert_eq!(
        (a["before"]["run"].as_str(), a["before"]["chosen"].as_str()),
        (Some(base.as_str()), Some("knownGood")),
        "{}",
        a["before"]
    );
    assert_eq!(a["after"]["run"], newest);
    assert_eq!(a["citedTo"], "command");
    let facts: Vec<&Value> = a["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["facts"].as_array().unwrap())
        .collect();
    assert!(
        facts
            .iter()
            .any(|f| f["device"] == "DIST-1" && f["table"] == "trunk" && f["key"] == "Po13"),
        "{facts:?}"
    );
    let conn = state.db.lock().unwrap();
    let in_log = |run: &str, c: &Value| {
        ids_of(&conn, run, c["device"].as_str().unwrap())
            .first()
            .is_some_and(|id| {
                cdb::list_log(&conn, run, Some(id))
                    .unwrap()
                    .iter()
                    .any(|l| {
                        l.status == "ok"
                            && l.cmd == c["command"].as_str().unwrap()
                            && l.ran_at == c["at"].as_i64()
                    })
            })
    };
    for f in &facts {
        let (before, after) = (
            f["before"].as_array().unwrap(),
            f["after"].as_array().unwrap(),
        );
        assert!(!before.is_empty() || !after.is_empty(), "{f}");
        for c in before {
            assert_eq!(c["device"], f["device"], "{f}");
            assert!(
                in_log(&base, c),
                "the earlier side is the marked run's reply: {c} of {f}"
            );
            assert!(!in_log(&middle, c), "{c}");
        }
        for c in after {
            assert!(
                in_log(&newest, c),
                "the later side is the newest run's reply: {c} of {f}"
            );
        }
    }
}

/// The window's state holding the campus while it worked, marked
/// known-good; after the change; and a day later, unchanged since.
fn three_campus_runs() -> (crate::commands::AppState, (String, String, String)) {
    state_with(|conn| {
        let base = write(
            conn,
            &device_runs(&network("campus", None), T_BASE),
            "live",
            T_BASE,
        );
        let changed = device_runs(&network("campus", Some("vlan-missing-on-trunk")), T_AFTER);
        let middle = write(conn, &changed, "live", T_AFTER);
        let newest = write(conn, &later(&changed, DAY), "live", T_AFTER + DAY);
        cdb::set_run_mark(
            conn,
            &base,
            true,
            false,
            "working before the change window",
            1,
        )
        .unwrap();
        (base, middle, newest)
    })
}

/// The same three campus runs on the timeline: each run's changes are
/// counted against the run before it that collected something, and name
/// it; the run marked known-good keeps its mark. Three runs compared pair
/// by pair (about 25 s): kept out of the normal suite; the scheduled
/// nightly CI job runs it (`cargo test -p corelens-desktop-ai -- --ignored sim_tests`).
#[test]
#[ignore = "three campus runs compared pair by pair, about 25 s: run by the nightly CI job with --ignored sim_tests"]
fn the_timeline_counts_each_run_against_the_run_before_it() {
    let (state, (base, middle, newest)) = three_campus_runs();
    let t = crate::timetravel::timeline(
        || state.db.lock().map_err(|e| e.to_string()),
        "p1",
        catalogs(),
        &crate::timetravel::CountsMemo::default(),
        |_| (),
    )
    .unwrap();
    let ids: Vec<&str> = t.runs.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, [newest.as_str(), middle.as_str(), base.as_str()]);
    let changes: Vec<Option<(&str, usize)>> = t
        .runs
        .iter()
        .map(|r| {
            r.changes
                .as_ref()
                .map(|c| (c.previous.as_str(), c.facts.values().sum()))
        })
        .collect();
    assert_eq!(changes[0], Some((middle.as_str(), 0)));
    assert!(
        changes[1].is_some_and(|(p, n)| p == base && n > 0),
        "{changes:?}"
    );
    assert_eq!(changes[2], None);
    assert!(t.runs[2].mark.as_ref().is_some_and(|m| m.known_good));
}
