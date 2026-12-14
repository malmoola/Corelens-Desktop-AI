//! Endpoint history over the open project's kept collection runs, a page
//! at a time, and the project's list of known devices it is checked
//! against.
//!
//! The history itself is `corelens_query::history`: where each MAC was
//! seen run after run, what is new, moved or gone, and the access ports
//! that learned nothing in run after run. This reads the runs' rows (only
//! the tables the history reads), lets go of the database while it works,
//! and gives the page one page of the answer, filtered and counted. Nothing
//! is asked of a device.
//!
//! The known list is the project's own: MACs and makers' prefixes (OUIs)
//! the engineer says belong on the network, kept as a project setting
//! (`knownEndpoints`, a JSON list of `{ value, note }`). A MAC that matches
//! none of them is "not on the known list"; with no list kept, nothing is.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use corelens_query::history::{self, History, HistoryRun, PortUse, RunRef, Track};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::collection_db as cdb;
use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

/// The project setting the known list is kept under.
pub const KNOWN_KEY: &str = "knownEndpoints";

/// Runs read when the page does not say.
const DEFAULT_RUNS: usize = 10;
/// The most runs one history reads.
const MAX_RUNS: usize = 30;
/// Rows per page when the page does not say, and the most it may ask for.
const DEFAULT_PAGE: usize = 100;
const MAX_PAGE: usize = 500;

/// What the history reads of each run.
const TABLES: &[&str] = &[
    "device",
    "interface",
    "neighbor",
    "trunk",
    "lag",
    "mac_table",
    "arp",
    "endpoint",
];

#[derive(Deserialize)]
struct KnownStored {
    value: String,
}

/// The project's known list, each entry as `history::known_entry` gives
/// it. An entry that does not read is left out; a stored value that is
/// not a list is an empty list.
pub fn known_list(conn: &Connection, project: &str) -> Vec<String> {
    crate::db::project_settings(conn, project)
        .unwrap_or_default()
        .get(KNOWN_KEY)
        .and_then(|v| serde_json::from_str::<Vec<KnownStored>>(v).ok())
        .unwrap_or_default()
        .iter()
        .filter_map(|k| history::known_entry(&k.value))
        .collect()
}

/// The project's newest runs that collected something and finished, up
/// to `runs`; newest first.
fn chosen(conn: &Connection, project: &str, runs: usize) -> rusqlite::Result<Vec<cdb::RunSummary>> {
    Ok(cdb::list_runs(conn, project)?
        .into_iter()
        .filter(|r| !r.plan_only && r.devices > 0 && r.status != "running")
        .take(runs.clamp(1, MAX_RUNS))
        .collect())
}

/// The chosen runs with the rows the history reads.
fn load_runs(
    conn: &Connection,
    runs: Vec<cdb::RunSummary>,
) -> rusqlite::Result<Vec<(cdb::RunSummary, Vec<corelens_topology::DeviceIn>)>> {
    runs.into_iter()
        .map(|r| {
            let devices = cdb::tables_input(conn, &r.id, TABLES)?;
            Ok((r, devices))
        })
        .collect()
}

#[cfg(test)]
fn load(
    conn: &Connection,
    project: &str,
    runs: usize,
) -> rusqlite::Result<Vec<(cdb::RunSummary, Vec<corelens_topology::DeviceIn>)>> {
    load_runs(conn, chosen(conn, project, runs)?)
}

/// What a history was worked out from: the project and each run read as
/// it stood. A run that is no longer running keeps its rows, so the same
/// key is the same history.
type Key = (String, Vec<(String, String, Option<i64>, i64)>);

fn key_of(project: &str, runs: &[cdb::RunSummary]) -> Key {
    (
        project.to_string(),
        runs.iter()
            .map(|r| (r.id.clone(), r.status.clone(), r.finished_ms, r.devices))
            .collect(),
    )
}

/// The last history worked out. Paging, filtering and narrowing ask again
/// and again of the same runs; without this each asking read every run's
/// rows again while holding the database every other command waits on.
fn last() -> &'static Mutex<Option<(Key, Arc<History>)>> {
    static LAST: Mutex<Option<(Key, Arc<History>)>> = Mutex::new(None);
    &LAST
}

/// The history of `project`'s newest `runs` runs and its known list. The
/// runs are listed and, unless the history of exactly those runs is kept,
/// read under the database's lock; the history is worked out after the
/// lock is let go.
fn kept_history(
    db: &Mutex<Connection>,
    project: &str,
    runs: usize,
) -> CmdResult<(Arc<History>, Vec<String>)> {
    let (key, loaded, known) = {
        let conn = db.lock().map_err(db_err)?;
        let picked = chosen(&conn, project, runs).map_err(db_err)?;
        let key = key_of(project, &picked);
        let known = known_list(&conn, project);
        let hit = last().lock().ok().and_then(|l| {
            l.as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, h)| h.clone())
        });
        if let Some(h) = hit {
            return Ok((h, known));
        }
        (key, load_runs(&conn, picked).map_err(db_err)?, known)
    };
    let h = Arc::new(history_of(&loaded));
    if let Ok(mut l) = last().lock() {
        *l = Some((key, h.clone()));
    }
    Ok((h, known))
}

/// The history of the project's newest runs, as the endpoint history
/// reads it by default: the connected-devices list's new, moved and gone.
pub(crate) fn tracks(db: &Mutex<Connection>, project: &str) -> CmdResult<Arc<History>> {
    kept_history(db, project, DEFAULT_RUNS).map(|(h, _)| h)
}

fn history_of(loaded: &[(cdb::RunSummary, Vec<corelens_topology::DeviceIn>)]) -> History {
    let runs: Vec<HistoryRun> = loaded
        .iter()
        .map(|(r, d)| HistoryRun {
            id: &r.id,
            source: &r.source,
            started_ms: r.started_ms,
            devices: d,
        })
        .collect();
    history::history(&runs)
}

/// One MAC across the runs, and the known-list entry it matches.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointRow {
    #[serde(flatten)]
    pub track: Track,
    /// The entry it matched, as hex digits; none when it matched none.
    pub known: Option<String>,
}

/// One page of the endpoint history.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointPage {
    /// The runs read, newest first.
    pub runs: Vec<RunRef>,
    /// How many MACs each filter holds: `all`, each status word, `unknown`.
    pub counts: BTreeMap<String, usize>,
    /// Entries on the project's known list.
    pub known_list: usize,
    /// Rows the filter and text hold, of which this page is `offset`..
    pub total: usize,
    pub offset: usize,
    pub endpoints: Vec<EndpointRow>,
}

/// Part of a MAC typed with separators, as its hex digits: `00:00:5e`,
/// `00-00-5e-00`, `0000.5e00`. A device may write a MAC another way than it
/// is typed, so the digits are what is compared. An address is not a MAC:
/// `192.0.2.1` and `2001:db8::1` give nothing.
fn mac_fragment(text: &str) -> Option<String> {
    let colon_or_dash = text.contains([':', '-']);
    let dot = text.contains('.');
    if !(colon_or_dash || dot)
        || (colon_or_dash && dot)
        || !text
            .chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '-' | '.'))
        || text.parse::<std::net::IpAddr>().is_ok()
    {
        return None;
    }
    // A byte a group, or Cisco's groups of four; the last may be cut short.
    let width = if dot { 4 } else { 2 };
    let groups: Vec<&str> = text.split([':', '-', '.']).collect();
    let (last, whole) = groups.split_last()?;
    let whole_ok = whole.iter().all(|g| {
        if dot {
            g.len() == 4
        } else {
            (1..=2).contains(&g.len())
        }
    });
    if !whole_ok || last.is_empty() || last.len() > width {
        return None;
    }
    let hex: String = groups.concat().to_ascii_lowercase();
    (hex.len() >= 2).then_some(hex)
}

/// Whether a MAC's history holds the text: a MAC in any spelling, or an
/// address, a device, a port or a VLAN.
fn holds(t: &Track, text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return true;
    }
    if let Some(m) = corelens_topology::ifname::mac(text) {
        return t.key == m;
    }
    let low = text.to_ascii_lowercase();
    let has = |s: &str| s.to_ascii_lowercase().contains(&low);
    has(&t.mac)
        || t.key.contains(&low)
        || mac_fragment(text).is_some_and(|hex| t.key.contains(&hex))
        || t.ips.iter().any(|ip| has(ip))
        || t.sightings
            .iter()
            .any(|s| has(&s.device) || has(&s.port) || s.vlan == text)
}

/// A page of `project`'s endpoint history over its newest `runs` runs:
/// `filter` is `all`, a status word or `unknown`; `text` narrows it. What
/// the command does, with the database held throughout.
#[cfg(test)]
fn endpoint_page(
    conn: &Connection,
    project: &str,
    runs: usize,
    filter: &str,
    text: &str,
    offset: usize,
    limit: usize,
) -> CmdResult<EndpointPage> {
    let loaded = load(conn, project, runs).map_err(db_err)?;
    let known = known_list(conn, project);
    endpoint_page_of(&history_of(&loaded), &known, filter, text, offset, limit)
}

fn endpoint_page_of(
    h: &History,
    known: &[String],
    filter: &str,
    text: &str,
    offset: usize,
    limit: usize,
) -> CmdResult<EndpointPage> {
    const STATUSES: &[&str] = &[
        "new",
        "moved",
        "gone",
        "notRecollected",
        "firstRead",
        "steady",
    ];
    let filter = match filter.trim() {
        "" => "all",
        f if f == "all" || f == "unknown" || STATUSES.contains(&f) => f,
        f => {
            return Err(format!(
                "{f} is not a filter: all, unknown, {}.",
                STATUSES.join(", ")
            ))
        }
    };
    // Matched and counted by reference: only the page's rows are copied.
    let rows: Vec<(&Track, Option<&str>)> = h
        .endpoints
        .iter()
        .filter(|t| holds(t, text))
        .map(|t| (t, history::known_match(&t.key, known)))
        .collect();
    let unknown = |m: Option<&str>| !known.is_empty() && m.is_none();
    let mut counts: BTreeMap<String, usize> = STATUSES.iter().map(|s| (s.to_string(), 0)).collect();
    counts.insert("all".into(), rows.len());
    counts.insert(
        "unknown".into(),
        rows.iter().filter(|(_, m)| unknown(*m)).count(),
    );
    for (t, _) in &rows {
        *counts.entry(t.status.word().to_string()).or_default() += 1;
    }
    let chosen: Vec<(&Track, Option<&str>)> = rows
        .into_iter()
        .filter(|(t, m)| match filter {
            "all" => true,
            "unknown" => unknown(*m),
            f => t.status.word() == f,
        })
        .collect();
    let total = chosen.len();
    let limit = if limit == 0 {
        DEFAULT_PAGE
    } else {
        limit.min(MAX_PAGE)
    };
    Ok(EndpointPage {
        runs: h.runs.clone(),
        counts,
        known_list: known.len(),
        total,
        offset,
        endpoints: chosen
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(t, m)| EndpointRow {
                track: t.clone(),
                known: m.map(str::to_string),
            })
            .collect(),
    })
}

/// One page of the access ports unused in run after run.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortPage {
    pub runs: Vec<RunRef>,
    /// The fewest newest runs in a row a port was unused in to be listed.
    pub at_least: usize,
    /// Access ports the newest run listed on devices whose MAC table it read.
    pub ports_read: usize,
    pub total: usize,
    pub offset: usize,
    pub ports: Vec<PortUse>,
}

fn port_page_of(h: &History, at_least: usize, offset: usize, limit: usize) -> PortPage {
    let at_least = at_least.max(1);
    let ports_read = h.ports.len();
    let mut ports: Vec<&PortUse> = h
        .ports
        .iter()
        .filter(|p| p.unused_runs >= at_least)
        .collect();
    // The longest unused first; the device's own order within a length.
    ports.sort_by(|a, b| {
        b.unused_runs
            .cmp(&a.unused_runs)
            .then_with(|| a.device.cmp(&b.device))
    });
    let total = ports.len();
    let limit = if limit == 0 {
        DEFAULT_PAGE
    } else {
        limit.min(MAX_PAGE)
    };
    PortPage {
        runs: h.runs.clone(),
        at_least,
        ports_read,
        total,
        offset,
        ports: ports
            .into_iter()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect(),
    }
}

/// The open project's endpoint history, a page at a time.
#[tauri::command(async)]
pub fn endpoint_history(
    state: State<'_, AppState>,
    project_id: String,
    runs: Option<usize>,
    filter: Option<String>,
    text: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> CmdResult<EndpointPage> {
    crate::commands::not_another_project(&state, &project_id)?;
    let (h, known) = kept_history(&state.db, project_id.trim(), runs.unwrap_or(DEFAULT_RUNS))?;
    endpoint_page_of(
        &h,
        &known,
        filter.as_deref().unwrap_or("all"),
        text.as_deref().unwrap_or(""),
        offset.unwrap_or(0),
        limit.unwrap_or(DEFAULT_PAGE),
    )
}

/// The open project's access ports unused in at least `at_least` of its
/// newest runs in a row, a page at a time.
#[tauri::command(async)]
pub fn unused_ports(
    state: State<'_, AppState>,
    project_id: String,
    runs: Option<usize>,
    at_least: Option<usize>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> CmdResult<PortPage> {
    crate::commands::not_another_project(&state, &project_id)?;
    let (h, _) = kept_history(&state.db, project_id.trim(), runs.unwrap_or(DEFAULT_RUNS))?;
    Ok(port_page_of(
        &h,
        at_least.unwrap_or(3),
        offset.unwrap_or(0),
        limit.unwrap_or(DEFAULT_PAGE),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_collect::tables::Normalised;
    use rusqlite::params;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        c
    }

    fn put(c: &Connection, run: &str, device: &str, table: &str, cols: &[(&str, &str)]) {
        let row = Normalised {
            table: table.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
        };
        assert!(cdb::write_row(c, run, device, "step", &row).unwrap());
    }

    /// A finished run of `project` taken at `at`: one access switch whose
    /// MAC table holds `macs` on (port), Gi1/0/1..3 listed and down.
    fn run(c: &Connection, project: &str, id: &str, at: i64, macs: &[(&str, &str)]) {
        cdb::open_run(c, id, project, "192.0.2.10", false, None, "live").unwrap();
        cdb::write_device(
            c,
            id,
            "dev-acc-1",
            "192.0.2.10",
            Some("cisco_ios"),
            None,
            &[],
            "",
            "ACC-1#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        put(c, id, "dev-acc-1", "device", &[("hostname", "ACC-1")]);
        for p in [
            "GigabitEthernet1/0/1",
            "GigabitEthernet1/0/2",
            "GigabitEthernet1/0/3",
        ] {
            put(
                c,
                id,
                "dev-acc-1",
                "interface",
                &[("name", p), ("admin", "up"), ("oper", "down")],
            );
        }
        for (m, p) in macs {
            put(
                c,
                id,
                "dev-acc-1",
                "mac_table",
                &[("mac", m), ("interface", p), ("vlan", "10")],
            );
        }
        cdb::finish_run(c, id, "finished").unwrap();
        c.execute(
            "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
            params![id, at],
        )
        .unwrap();
    }

    fn estate() -> Connection {
        let c = conn();
        run(&c, "p1", "col-1", 1_000, &[("0000.5e00.5301", "Gi1/0/1")]);
        run(
            &c,
            "p1",
            "col-2",
            2_000,
            &[("0000.5e00.5301", "Gi1/0/1"), ("0000.5e00.5302", "Gi1/0/2")],
        );
        // Planned only: never read.
        cdb::open_run(&c, "col-plan", "p1", "192.0.2.10", true, None, "live").unwrap();
        // Another project's run is never read.
        run(
            &c,
            "p2",
            "col-other",
            3_000,
            &[("0000.5e00.53ee", "Gi1/0/1")],
        );
        c
    }

    #[test]
    fn the_history_reads_the_project_runs_that_collected_newest_first() {
        let c = estate();
        let page = endpoint_page(&c, "p1", 10, "all", "", 0, 0).unwrap();
        assert_eq!(
            page.runs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["col-2", "col-1"]
        );
        assert_eq!(page.total, 2);
        assert_eq!(page.counts["new"], 1);
        assert_eq!(page.counts["steady"], 1);
        assert_eq!(
            page.counts["unknown"], 0,
            "no known list kept: nothing is unknown"
        );
        assert_eq!(
            page.endpoints[0].track.key, "00005e005302",
            "the new one first"
        );
        assert!(!page.endpoints.iter().any(|e| e.track.key == "00005e0053ee"));
        // One run asked for: nothing can be new.
        let one = endpoint_page(&c, "p1", 1, "new", "", 0, 0).unwrap();
        assert_eq!(one.runs.len(), 1);
        assert_eq!(one.total, 0);
    }

    #[test]
    fn a_mac_off_the_known_list_is_unknown_and_an_oui_entry_covers_its_maker() {
        let c = estate();
        crate::db::set_project_setting(
            &c,
            "p1",
            KNOWN_KEY,
            Some(r#"[{"value":"00:00:5E:00:53:01","note":"printer"},{"value":"not a mac"}]"#),
        )
        .unwrap();
        assert_eq!(known_list(&c, "p1"), ["00005e005301"]);
        let page = endpoint_page(&c, "p1", 10, "unknown", "", 0, 0).unwrap();
        assert_eq!(page.known_list, 1);
        assert_eq!(page.counts["unknown"], 1);
        assert_eq!(page.endpoints.len(), 1);
        assert_eq!(page.endpoints[0].track.key, "00005e005302");
        assert_eq!(page.endpoints[0].known, None);
        crate::db::set_project_setting(&c, "p1", KNOWN_KEY, Some(r#"[{"value":"00-00-5e"}]"#))
            .unwrap();
        let page = endpoint_page(&c, "p1", 10, "all", "", 0, 0).unwrap();
        assert_eq!(page.counts["unknown"], 0);
        assert!(page
            .endpoints
            .iter()
            .all(|e| e.known.as_deref() == Some("00005e")));
        // A list that does not read is no list.
        crate::db::set_project_setting(&c, "p1", KNOWN_KEY, Some("nonsense")).unwrap();
        assert!(known_list(&c, "p1").is_empty());
    }

    #[test]
    fn a_page_is_a_slice_and_text_narrows_it() {
        let c = estate();
        let first = endpoint_page(&c, "p1", 10, "all", "", 0, 1).unwrap();
        assert_eq!((first.total, first.endpoints.len()), (2, 1));
        let second = endpoint_page(&c, "p1", 10, "all", "", 1, 1).unwrap();
        assert_eq!(second.endpoints.len(), 1);
        assert_ne!(first.endpoints[0].track.key, second.endpoints[0].track.key);
        let by_mac = endpoint_page(&c, "p1", 10, "all", "00:00:5e:00:53:01", 0, 0).unwrap();
        assert_eq!(by_mac.total, 1);
        assert_eq!(
            by_mac.endpoints[0].track.sightings.len(),
            2,
            "seen in both runs"
        );
        let by_port = endpoint_page(&c, "p1", 10, "all", "gi1/0/2", 0, 0).unwrap();
        assert_eq!(by_port.total, 1);
        assert!(endpoint_page(&c, "p1", 10, "everything", "", 0, 0).is_err());
    }

    #[test]
    fn part_of_a_mac_typed_with_separators_finds_it_however_the_device_wrote_it() {
        let c = estate();
        // The switch wrote 0000.5e00.5301 and 0000.5e00.5302.
        for typed in ["00:00:5e", "00-00-5E-00-53", "0000.5e00", "00:53:02"] {
            let page = endpoint_page(&c, "p1", 10, "all", typed, 0, 0).unwrap();
            let want = if typed == "00:53:02" { 1 } else { 2 };
            assert_eq!(page.total, want, "{typed}");
        }
        // An address is not part of a MAC.
        assert_eq!(mac_fragment("192.0.2.1"), None);
        assert_eq!(mac_fragment("2001:db8::1"), None);
        assert_eq!(mac_fragment("10"), None);
        assert_eq!(mac_fragment("Gi1/0/2"), None);
        assert_eq!(mac_fragment("00:005e"), None);
        let none = endpoint_page(&c, "p1", 10, "all", "00:00:5f", 0, 0).unwrap();
        assert_eq!(none.total, 0);
    }

    #[test]
    fn the_same_runs_asked_again_are_not_read_again_and_a_new_run_is() {
        let db = Mutex::new(estate());
        let (first, _) = kept_history(&db, "p1", 10).unwrap();
        let (again, _) = kept_history(&db, "p1", 10).unwrap();
        assert!(
            Arc::ptr_eq(&first, &again),
            "a page or a filter reads nothing again"
        );
        // The known list is read every time: it is not part of what is kept.
        crate::db::set_project_setting(
            &db.lock().unwrap(),
            "p1",
            KNOWN_KEY,
            Some(r#"[{"value":"00-00-5e"}]"#),
        )
        .unwrap();
        let (kept, known) = kept_history(&db, "p1", 10).unwrap();
        assert!(Arc::ptr_eq(&first, &kept));
        assert_eq!(known, ["00005e"]);
        // Fewer runs asked for, or a run finished since, is another history.
        let (one, _) = kept_history(&db, "p1", 1).unwrap();
        assert_eq!(one.runs.len(), 1);
        run(
            &db.lock().unwrap(),
            "p1",
            "col-3",
            4_000,
            &[("0000.5e00.5303", "Gi1/0/3")],
        );
        let (newer, _) = kept_history(&db, "p1", 10).unwrap();
        assert_eq!(newer.runs[0].id, "col-3");
        assert!(newer.endpoints.iter().any(|t| t.key == "00005e005303"));
    }

    #[test]
    fn unused_ports_are_those_quiet_in_enough_runs_in_a_row() {
        let c = estate();
        let h = history_of(&load(&c, "p1", 10).unwrap());
        let page = port_page_of(&h, 2, 0, 0);
        assert_eq!(page.ports_read, 3);
        let names: Vec<&str> = page.ports.iter().map(|p| p.port.as_str()).collect();
        assert_eq!(
            names,
            ["GigabitEthernet1/0/3"],
            "Gi1/0/2 learned a MAC in the newest run"
        );
        assert_eq!(page.ports[0].unused_runs, 2);
        assert_eq!(page.ports[0].unused_since_ms, Some(1_000));
        let page = port_page_of(&h, 3, 0, 0);
        assert_eq!(page.total, 0, "two runs cannot show three unused");
    }
}
