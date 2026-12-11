//! Ping sweeps, kept with their project.
//!
//! A sweep's rows used to live only in the window, and went when the project
//! closed: nothing could say what is new on a subnet since last week, which
//! addresses went quiet, or which one now answers with another MAC. The
//! sweep is written here when it ends, by the backend that ran it, so the
//! page never sends a list of hosts to store.
//!
//! What is kept is what the sweep heard and nothing it was given: the
//! subnets, when, how many addresses were tried, whether it ran to the end,
//! and per answering address its MAC, the MAC's vendor, its name, its open
//! ports and how long it took to answer. A project keeps its
//! [`SWEEP_RUNS_KEPT`] newest sweeps; an older one goes with its hosts.
//! A sweep is read only from the project it belongs to, and goes with it.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::State;

use corelens_probe::sweep::SweepHit;

use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

/// How many sweeps a project keeps.
pub const SWEEP_RUNS_KEPT: i64 = 10;

/// Schema 36: the kept sweeps and the addresses that answered each.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sweep_runs (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            taken_at INTEGER NOT NULL,
            -- The subnets as swept, a JSON array of CIDR text.
            subnets TEXT NOT NULL,
            -- How many addresses it set out to try.
            scanned INTEGER NOT NULL,
            alive INTEGER NOT NULL,
            -- 0 when the sweep was stopped before it reached the end.
            complete INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_sweep_runs_project ON sweep_runs(project_id, taken_at DESC);
        CREATE TABLE IF NOT EXISTS sweep_hosts (
            run_id TEXT NOT NULL REFERENCES sweep_runs(id) ON DELETE CASCADE,
            ip TEXT NOT NULL,
            mac TEXT,
            vendor TEXT,
            hostname TEXT,
            -- The open ports, a JSON array of {port, service}.
            ports TEXT NOT NULL DEFAULT '[]',
            rtt_ms REAL,
            PRIMARY KEY (run_id, ip)
        );",
    )
}

/// A kept sweep, without its hosts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepRunRow {
    pub id: String,
    pub taken_at: i64,
    pub subnets: Vec<String>,
    pub scanned: i64,
    pub alive: i64,
    pub complete: bool,
}

/// One address that answered a kept sweep.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepHostRow {
    pub ip: String,
    pub mac: Option<String>,
    pub vendor: Option<String>,
    pub hostname: Option<String>,
    pub ports: Vec<corelens_probe::ports::OpenPort>,
    pub rtt_ms: Option<f64>,
}

/// A finished sweep as it is written.
pub struct NewSweep<'a> {
    pub id: &'a str,
    pub project_id: &'a str,
    pub taken_at: i64,
    pub subnets: &'a [String],
    pub scanned: u32,
    pub complete: bool,
    pub hits: &'a [SweepHit],
}

/// Keeps a finished sweep and what answered it, and lets the project's
/// oldest go past [`SWEEP_RUNS_KEPT`]. One transaction: a sweep is kept
/// whole or not at all.
pub fn insert(conn: &Connection, sweep: &NewSweep<'_>) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    let subnets = serde_json::to_string(sweep.subnets).unwrap_or_else(|_| "[]".into());
    tx.execute(
        "INSERT INTO sweep_runs (id, project_id, taken_at, subnets, scanned, alive, complete)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            sweep.id,
            sweep.project_id,
            sweep.taken_at,
            subnets,
            i64::from(sweep.scanned),
            sweep.hits.len() as i64,
            sweep.complete,
        ],
    )?;
    {
        let mut add = tx.prepare(
            "INSERT OR IGNORE INTO sweep_hosts (run_id, ip, mac, vendor, hostname, ports, rtt_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for h in sweep.hits {
            let ports = serde_json::to_string(&h.ports).unwrap_or_else(|_| "[]".into());
            add.execute(params![
                sweep.id, h.ip, h.mac, h.vendor, h.hostname, ports, h.rtt_ms
            ])?;
        }
    }
    // The hosts of a sweep that is let go are deleted by hand as well as by
    // the cascade, so the limit holds on a connection with foreign keys off.
    let keep = "SELECT id FROM sweep_runs WHERE project_id = ?1 ORDER BY taken_at DESC, rowid DESC LIMIT ?2";
    tx.execute(
        &format!(
            "DELETE FROM sweep_hosts WHERE run_id IN (
                SELECT id FROM sweep_runs WHERE project_id = ?1 AND id NOT IN ({keep}))"
        ),
        params![sweep.project_id, SWEEP_RUNS_KEPT],
    )?;
    tx.execute(
        &format!("DELETE FROM sweep_runs WHERE project_id = ?1 AND id NOT IN ({keep})"),
        params![sweep.project_id, SWEEP_RUNS_KEPT],
    )?;
    tx.commit()
}

/// A project's kept sweeps, newest first.
pub fn list(conn: &Connection, project_id: &str) -> rusqlite::Result<Vec<SweepRunRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, taken_at, subnets, scanned, alive, complete FROM sweep_runs
         WHERE project_id = ?1 ORDER BY taken_at DESC, rowid DESC",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        let subnets: String = r.get(2)?;
        Ok(SweepRunRow {
            id: r.get(0)?,
            taken_at: r.get(1)?,
            subnets: serde_json::from_str(&subnets).unwrap_or_default(),
            scanned: r.get(3)?,
            alive: r.get(4)?,
            complete: r.get(5)?,
        })
    })?;
    rows.collect()
}

/// The addresses that answered a sweep, in address order. `None` when the
/// sweep is not kept, or is another project's: a sweep id from a different
/// project reads as not kept rather than as somebody else's estate.
pub fn hosts(
    conn: &Connection,
    id: &str,
    project_id: &str,
) -> rusqlite::Result<Option<Vec<SweepHostRow>>> {
    let ours: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sweep_runs WHERE id = ?1 AND project_id = ?2",
            params![id, project_id],
            |r| r.get(0),
        )
        .optional()?;
    if ours.is_none() {
        return Ok(None);
    }
    let mut stmt = conn.prepare(
        "SELECT ip, mac, vendor, hostname, ports, rtt_ms FROM sweep_hosts WHERE run_id = ?1",
    )?;
    let mut rows: Vec<SweepHostRow> = stmt
        .query_map(params![id], |r| {
            let ports: String = r.get(4)?;
            Ok(SweepHostRow {
                ip: r.get(0)?,
                mac: r.get(1)?,
                vendor: r.get(2)?,
                hostname: r.get(3)?,
                ports: serde_json::from_str(&ports).unwrap_or_default(),
                rtt_ms: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    rows.sort_by_key(|h| {
        h.ip.parse::<std::net::Ipv4Addr>()
            .map(u32::from)
            .unwrap_or(u32::MAX)
    });
    Ok(Some(rows))
}

/// What a deleted project's sweeps leave: nothing.
pub fn clear(conn: &Connection, project_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM sweep_hosts WHERE run_id IN (SELECT id FROM sweep_runs WHERE project_id = ?1)",
        params![project_id],
    )?;
    conn.execute(
        "DELETE FROM sweep_runs WHERE project_id = ?1",
        params![project_id],
    )?;
    Ok(())
}

/// Sweeps whose project is already gone, and hosts whose sweep is.
pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    let mut removed = conn.execute(
        "DELETE FROM sweep_hosts WHERE run_id NOT IN (
            SELECT id FROM sweep_runs WHERE project_id IN (SELECT id FROM projects))",
        [],
    )?;
    removed += conn.execute(
        "DELETE FROM sweep_runs WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )?;
    Ok(removed)
}

/// The open project's kept sweeps, newest first.
#[tauri::command(async)]
pub fn list_sweep_runs(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<SweepRunRow>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    list(&conn, project_id.trim()).map_err(db_err)
}

/// What answered one kept sweep of the open project.
#[tauri::command(async)]
pub fn sweep_run_hosts(
    state: State<'_, AppState>,
    id: String,
    project_id: String,
) -> CmdResult<Vec<SweepHostRow>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    hosts(&conn, &id, project_id.trim())
        .map_err(db_err)?
        .ok_or_else(|| "That sweep is no longer kept.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        for p in ["p1", "p2"] {
            c.execute(
                "INSERT INTO projects (id, name, created_at, updated_at, document) VALUES (?1, ?1, 0, 0, '{}')",
                params![p],
            )
            .unwrap();
        }
        c
    }

    fn hit(ip: &str, mac: Option<&str>) -> SweepHit {
        serde_json::from_value(serde_json::json!({
            "ip": ip,
            "rttMs": 1.5,
            "hostname": "printer-test",
            "mac": mac,
            "vendor": "Example Vendor",
            "ports": [{ "port": 443, "service": "HTTPS" }],
        }))
        .unwrap()
    }

    fn keep(c: &Connection, id: &str, project: &str, at: i64, hits: &[SweepHit]) {
        insert(
            c,
            &NewSweep {
                id,
                project_id: project,
                taken_at: at,
                subnets: &["192.0.2.0/24".to_string()],
                scanned: 254,
                complete: true,
                hits,
            },
        )
        .unwrap();
    }

    #[test]
    fn a_sweep_is_kept_and_read_back_whole() {
        let c = conn();
        let hits = [
            hit("192.0.2.20", Some("00:00:5e:00:53:20")),
            hit("192.0.2.3", None),
        ];
        keep(&c, "sweep-1", "p1", 100, &hits);
        let runs = list(&c, "p1").unwrap();
        assert_eq!(
            runs,
            vec![SweepRunRow {
                id: "sweep-1".into(),
                taken_at: 100,
                subnets: vec!["192.0.2.0/24".into()],
                scanned: 254,
                alive: 2,
                complete: true,
            }]
        );
        let got = hosts(&c, "sweep-1", "p1").unwrap().unwrap();
        // In address order, not text order: .3 before .20.
        assert_eq!(got[0].ip, "192.0.2.3");
        assert_eq!(got[0].mac, None);
        assert_eq!(got[1].ip, "192.0.2.20");
        assert_eq!(got[1].mac.as_deref(), Some("00:00:5e:00:53:20"));
        assert_eq!(got[1].vendor.as_deref(), Some("Example Vendor"));
        assert_eq!(got[1].hostname.as_deref(), Some("printer-test"));
        assert_eq!(got[1].ports.len(), 1);
        assert_eq!(got[1].ports[0].port, 443);
        assert_eq!(got[1].rtt_ms, Some(1.5));
    }

    #[test]
    fn a_stopped_sweep_says_so() {
        let c = conn();
        insert(
            &c,
            &NewSweep {
                id: "s",
                project_id: "p1",
                taken_at: 1,
                subnets: &["192.0.2.0/24".to_string(), "198.51.100.0/24".to_string()],
                scanned: 40,
                complete: false,
                hits: &[],
            },
        )
        .unwrap();
        let run = &list(&c, "p1").unwrap()[0];
        assert!(!run.complete);
        assert_eq!(run.scanned, 40);
        assert_eq!(run.subnets.len(), 2);
    }

    #[test]
    fn a_sweep_is_read_only_from_its_own_project() {
        let c = conn();
        keep(&c, "sweep-1", "p1", 1, &[hit("192.0.2.5", None)]);
        assert!(list(&c, "p2").unwrap().is_empty());
        assert_eq!(hosts(&c, "sweep-1", "p2").unwrap(), None);
        assert_eq!(hosts(&c, "no-such", "p1").unwrap(), None);
    }

    #[test]
    fn a_project_keeps_its_newest_sweeps_and_lets_the_rest_go_with_their_hosts() {
        let c = conn();
        for i in 0..(SWEEP_RUNS_KEPT + 3) {
            keep(&c, &format!("s{i}"), "p1", i, &[hit("192.0.2.9", None)]);
        }
        keep(&c, "other", "p2", 0, &[hit("192.0.2.9", None)]);
        let runs = list(&c, "p1").unwrap();
        assert_eq!(runs.len() as i64, SWEEP_RUNS_KEPT);
        assert_eq!(runs[0].id, format!("s{}", SWEEP_RUNS_KEPT + 2));
        assert!(runs.iter().all(|r| r.id != "s0" && r.id != "s2"));
        let orphaned: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sweep_hosts WHERE run_id IN ('s0', 's1', 's2')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(orphaned, 0);
        // Another project's sweep is not counted against this one's limit.
        assert_eq!(list(&c, "p2").unwrap().len(), 1);
    }

    #[test]
    fn deleting_a_project_takes_its_sweeps() {
        let c = conn();
        keep(&c, "s1", "p1", 1, &[hit("192.0.2.9", None)]);
        keep(&c, "s2", "p2", 1, &[hit("192.0.2.9", None)]);
        crate::db::delete_project(&c, "p1").unwrap();
        assert!(list(&c, "p1").unwrap().is_empty());
        let left: i64 = c
            .query_row("SELECT COUNT(*) FROM sweep_hosts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 1, "only the other project's host is left");
        assert_eq!(list(&c, "p2").unwrap().len(), 1);
    }

    #[test]
    fn what_a_gone_project_left_is_purged() {
        let c = conn();
        c.pragma_update(None, "foreign_keys", "OFF").unwrap();
        keep(&c, "s1", "p1", 1, &[hit("192.0.2.9", None)]);
        c.execute("DELETE FROM projects WHERE id = 'p1'", [])
            .unwrap();
        assert_eq!(purge_orphans(&c).unwrap(), 2);
        let runs: i64 = c
            .query_row("SELECT COUNT(*) FROM sweep_runs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(runs, 0);
    }
}
