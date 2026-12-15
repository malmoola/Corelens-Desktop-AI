//! Where a fact came from, and why a table is empty.
//!
//! A fact of a collection run is named by an evidence handle that says
//! what the fact is, never where SQLite keeps it, so no rowid appears and
//! compacting the database cannot change what a handle names:
//!
//! - a row of a typed table: `ev:<run>/<device>/<seq>/<table>/<h12>`, where
//!   `seq` is the row's line in the command log (0 for a row no line stands
//!   behind) and `h12` the first 12 hex digits of the SHA-256 of the row's
//!   columns and extra as canonical JSON;
//! - a link Corelens derived: `ev:<run>/link/<a_dev>:<a_if>~<b_dev>:<b_if>/<h12>`,
//!   and a layer-3 adjacency the same way under `l3`. Those rows are
//!   rewritten whenever the topology is, so they too are found by what
//!   they say.
//!
//! A handle resolves to the row whose hash matches, or to "evidence
//! changed since it was cited", never to a neighbouring row. Identical rows
//! are the same fact.
//!
//! `coverage` says why a table holds nothing for a device: it was asked
//! and answered with nothing, it failed, it was not asked and why, or no
//! command feeds it on that platform.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::collection_db as cdb;
use crate::commands::AppState;

// The types a cite is made of, and the hash a handle names a row by, are
// shared with the questions asked of a run (`corelens_query`).
pub use corelens_query::cite::{h12, row_hash, AtKind, Cite, Coverage};

const PREFIX: &str = "ev:";

/// The reply a cited row was read from.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state"
)]
pub enum RawReply {
    Kept {
        text: String,
    },
    /// A reply was received, and has gone with the run's age: only the
    /// newest `kept_runs` runs of a project, and those pinned, keep theirs,
    /// and the run's diagnostic folder, where it had one, no longer holds
    /// it either.
    NotKept {
        kept_runs: usize,
    },
    /// No reply stands behind the fact: it was derived, or written
    /// without a command log line.
    None,
}

/// What a handle names now.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state"
)]
pub enum Resolved {
    Found {
        cite: Box<Cite>,
        row: Value,
        raw: RawReply,
        /// For a derived link, the rows it was derived from: the device,
        /// the step (`command`) and the builder's note, with the command as
        /// sent (`cmd`), its command log line (`seq`) and its time (`at`)
        /// where the run's log has that step. An adjacency records none.
        derived_from: Vec<Value>,
    },
    /// Nothing in the run says that any more.
    Changed { handle: String },
}

/// A handle taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handle {
    Row {
        run: String,
        device: String,
        seq: i64,
        table: String,
        h12: String,
    },
    Derived {
        run: String,
        kind: Derived,
        ends: String,
        h12: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Derived {
    Link,
    L3,
}

impl Derived {
    fn word(self) -> &'static str {
        match self {
            Derived::Link => "link",
            Derived::L3 => "l3",
        }
    }
}

impl std::fmt::Display for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Handle::Row {
                run,
                device,
                seq,
                table,
                h12,
            } => write!(f, "{PREFIX}{run}/{device}/{seq}/{table}/{h12}"),
            Handle::Derived {
                run,
                kind,
                ends,
                h12,
            } => write!(f, "{PREFIX}{run}/{}/{ends}/{h12}", kind.word()),
        }
    }
}

const NOT_A_HANDLE: &str = "That is not an evidence handle.";

fn is_h12(s: &str) -> bool {
    s.len() == 12
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn parse(handle: &str) -> Result<Handle, String> {
    let rest = handle.trim().strip_prefix(PREFIX).ok_or(NOT_A_HANDLE)?;
    let (run, rest) = rest.split_once('/').ok_or(NOT_A_HANDLE)?;
    if run.is_empty() {
        return Err(NOT_A_HANDLE.into());
    }
    for kind in [Derived::Link, Derived::L3] {
        if let Some(tail) = rest
            .strip_prefix(kind.word())
            .and_then(|t| t.strip_prefix('/'))
        {
            let (ends, h12) = tail.rsplit_once('/').ok_or(NOT_A_HANDLE)?;
            if !is_h12(h12) || !ends.contains('~') {
                return Err(NOT_A_HANDLE.into());
            }
            return Ok(Handle::Derived {
                run: run.into(),
                kind,
                ends: ends.into(),
                h12: h12.into(),
            });
        }
    }
    let parts: Vec<&str> = rest.split('/').collect();
    let [device, seq, table, h12] = parts.as_slice() else {
        return Err(NOT_A_HANDLE.into());
    };
    let seq: i64 = seq.parse().map_err(|_| NOT_A_HANDLE)?;
    if device.is_empty() || seq < 0 || !is_h12(h12) || !cdb::TABLES.iter().any(|(t, _)| t == table)
    {
        return Err(NOT_A_HANDLE.into());
    }
    Ok(Handle::Row {
        run: run.into(),
        device: (*device).into(),
        seq,
        table: (*table).into(),
        h12: (*h12).into(),
    })
}

/// The handle of a row as `read_table` returns it.
pub fn row_handle(run: &str, table: &str, row: &Value) -> Option<String> {
    let device = row.get("_device")?.as_str()?;
    let h = row.get("_h")?.as_str()?;
    let seq = row.get("_seq").and_then(Value::as_i64).unwrap_or(0);
    Some(format!("{PREFIX}{run}/{device}/{seq}/{table}/{h}"))
}

/// The cite of a row as `read_table` returns it, for a run opened from
/// `source` at `started_ms`: its handle, the command as sent, its command
/// log line and its time, an import's time for a run read from files.
pub fn row_cite(
    run: &str,
    source: &str,
    started_ms: i64,
    table: &str,
    row: &Value,
) -> Option<Cite> {
    let handle = row_handle(run, table, row)?;
    let of = RunOf {
        project: String::new(),
        source: source.to_string(),
        started_ms,
        diagnostic_dir: None,
    };
    Some(Cite {
        run: run.to_string(),
        run_source: source.to_string(),
        device: row.get("_device")?.as_str()?.to_string(),
        name: None,
        table: table.to_string(),
        command: row.get("_cmd").and_then(Value::as_str).map(str::to_string),
        seq: row.get("_seq").and_then(Value::as_i64).filter(|s| *s > 0),
        at: of.at(row.get("_ran_at").and_then(Value::as_i64)),
        at_kind: of.at_kind(),
        handle,
    })
}

/// What `d_link.kind` holds for the way out: the one kind of link that
/// is no cable (`corelens_topology::LinkKind::is_cable`). A reader that
/// wants cables leaves these rows out.
pub(crate) const WAY_OUT_KIND: &str = "default_route";

/// Whether a derived link's row is the way out: where a device's default
/// route leaves the network, which is no cable and whose far end is no
/// neighbour.
pub fn is_way_out(row: &Value) -> bool {
    row.get("kind").and_then(Value::as_str) == Some(WAY_OUT_KIND)
}

/// Every derived link or adjacency of a run, each with its handle and the
/// row. The way out is among the links: what it rests on (the default
/// route, the ARP entry) is cited like any link's, and its row says which
/// it is (`is_way_out`).
pub fn derived_rows(
    conn: &Connection,
    run: &str,
    kind: Derived,
) -> rusqlite::Result<Vec<(String, Value)>> {
    let sql = match kind {
        Derived::Link => "SELECT a_dev, a_if, b_dev, b_if, kind, confidence, both_directions, lag_group, evidence FROM d_link WHERE run_id = ?1 ORDER BY a_dev, a_if, b_dev, b_if",
        Derived::L3 => "SELECT a_dev, a_if, b_dev, b_if, a_vrf, b_vrf, subnet, proto, confidence FROM d_l3_adjacency WHERE run_id = ?1 ORDER BY a_dev, a_if, b_dev, b_if",
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![run], |r| {
        let (a_dev, a_if, b_dev, b_if): (String, Option<String>, String, Option<String>) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        let row = match kind {
            Derived::Link => {
                let evidence: String = r.get(8)?;
                serde_json::json!({
                    "a_dev": a_dev, "a_if": a_if, "b_dev": b_dev, "b_if": b_if,
                    "kind": r.get::<_, String>(4)?, "confidence": r.get::<_, f64>(5)?,
                    "both_directions": r.get::<_, i64>(6)? != 0, "lag_group": r.get::<_, Option<String>>(7)?,
                    "evidence": serde_json::from_str::<Value>(&evidence).unwrap_or(Value::Array(Vec::new())),
                })
            }
            Derived::L3 => serde_json::json!({
                "a_dev": a_dev, "a_if": a_if, "b_dev": b_dev, "b_if": b_if,
                "a_vrf": r.get::<_, Option<String>>(4)?, "b_vrf": r.get::<_, Option<String>>(5)?,
                "subnet": r.get::<_, String>(6)?, "proto": r.get::<_, Option<String>>(7)?, "confidence": r.get::<_, f64>(8)?,
            }),
        };
        let ends = format!("{a_dev}:{}~{b_dev}:{}", a_if.as_deref().unwrap_or(""), b_if.as_deref().unwrap_or(""));
        let handle = format!("{PREFIX}{run}/{}/{ends}/{}", kind.word(), h12(&row));
        Ok((handle, row))
    })?;
    rows.collect()
}

struct RunOf {
    project: String,
    source: String,
    started_ms: i64,
    diagnostic_dir: Option<String>,
}

impl RunOf {
    fn at_kind(&self) -> AtKind {
        if self.source == "import" {
            AtKind::Import
        } else {
            AtKind::Reply
        }
    }

    /// When a fact was had: for an import, when the files were imported,
    /// which is when the run was opened, since a capture file does not say
    /// when the device answered; otherwise when its reply arrived.
    fn at(&self, ran_at: Option<i64>) -> Option<i64> {
        match self.at_kind() {
            AtKind::Import => Some(self.started_ms),
            AtKind::Reply => ran_at,
        }
    }

    /// A reply from the run's own copy in the database, or else from its
    /// diagnostic folder, the way `collection_raw` reads one.
    fn reply(&self, conn: &Connection, run: &str, raw_ref: &str) -> rusqlite::Result<RawReply> {
        if let Some(text) = cdb::read_raw(conn, run, raw_ref)? {
            return Ok(RawReply::Kept { text });
        }
        let in_folder = self
            .diagnostic_dir
            .as_deref()
            .filter(|_| crate::collection::raw_ref_is_inside_the_run(raw_ref))
            .and_then(|dir| std::fs::read_to_string(std::path::Path::new(dir).join(raw_ref)).ok());
        Ok(match in_folder {
            Some(text) => RawReply::Kept { text },
            None => RawReply::NotKept {
                kept_runs: cdb::RAW_KEPT_RUNS,
            },
        })
    }
}

fn run_of(conn: &Connection, run: &str) -> rusqlite::Result<Option<RunOf>> {
    conn.query_row(
        "SELECT project_id, source, started_ms, diagnostic_dir FROM collection_runs WHERE id = ?1",
        params![run],
        |r| {
            Ok(RunOf {
                project: r.get(0)?,
                source: r.get(1)?,
                started_ms: r.get(2)?,
                diagnostic_dir: r.get(3)?,
            })
        },
    )
    .optional()
}

/// A link's evidence entry with the command as sent, the command log line
/// and the time of the step it names, where the run's log has that step.
fn with_log_line(
    conn: &Connection,
    run: &str,
    of: &RunOf,
    mut e: Value,
) -> rusqlite::Result<Value> {
    let (Some(device), Some(step)) = (
        e.get("device").and_then(Value::as_str),
        e.get("command").and_then(Value::as_str),
    ) else {
        return Ok(e);
    };
    let line: Option<(i64, String, Option<i64>)> = conn
        .query_row(
            "SELECT seq, cmd, ran_at FROM command_log WHERE run_id = ?1 AND device_id = ?2 AND step_id = ?3 ORDER BY seq LIMIT 1",
            params![run, device, step],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let (Some((seq, cmd, ran_at)), Some(m)) = (line, e.as_object_mut()) {
        m.insert("cmd".into(), Value::String(cmd));
        m.insert("seq".into(), Value::from(seq));
        m.insert(
            "at".into(),
            of.at(ran_at).map(Value::from).unwrap_or(Value::Null),
        );
    }
    Ok(e)
}

/// What `handle` names in `project`'s runs. A handle of another project's
/// run is refused; one whose fact is no longer there answers `Changed`.
pub fn resolve(conn: &Connection, project: &str, handle: &str) -> Result<Resolved, String> {
    let parsed = parse(handle)?;
    let wanted = parsed.to_string();
    let run = match &parsed {
        Handle::Row { run, .. } | Handle::Derived { run, .. } => run.clone(),
    };
    let err = |e: rusqlite::Error| e.to_string();
    let Some(of) = run_of(conn, &run).map_err(err)? else {
        return Err("That collection run no longer exists.".into());
    };
    if of.project != project.trim() {
        return Err("That evidence belongs to a project other than this one.".into());
    }
    let at_kind = of.at_kind();
    let changed = || -> Result<Resolved, String> {
        Ok(Resolved::Changed {
            handle: wanted.clone(),
        })
    };
    match parsed {
        Handle::Row {
            device, seq, table, ..
        } => {
            let rows = cdb::read_table(conn, &run, &table, Some(&device)).map_err(err)?;
            let Some(row) = rows
                .into_iter()
                .find(|r| row_handle(&run, &table, r).as_deref() == Some(wanted.as_str()))
            else {
                return changed();
            };
            let raw_ref: Option<String> = if seq > 0 {
                conn.query_row("SELECT raw_ref FROM command_log WHERE run_id = ?1 AND device_id = ?2 AND seq = ?3", params![run, device, seq], |r| r.get(0)).optional().map_err(err)?.flatten()
            } else {
                None
            };
            let raw = match raw_ref {
                None => RawReply::None,
                Some(raw_ref) => of.reply(conn, &run, &raw_ref).map_err(err)?,
            };
            let cite = Cite {
                handle: wanted.clone(),
                run,
                run_source: of.source.clone(),
                device,
                name: None,
                table,
                command: row.get("_cmd").and_then(Value::as_str).map(str::to_string),
                seq: (seq > 0).then_some(seq),
                at: of.at(row.get("_ran_at").and_then(Value::as_i64)),
                at_kind,
            };
            Ok(Resolved::Found {
                cite: Box::new(cite),
                row,
                raw,
                derived_from: Vec::new(),
            })
        }
        Handle::Derived { kind, .. } => {
            let Some((h, row)) = derived_rows(conn, &run, kind)
                .map_err(err)?
                .into_iter()
                .find(|(h, _)| *h == wanted)
            else {
                return changed();
            };
            let evidence = row
                .get("evidence")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let derived_from = evidence
                .into_iter()
                .map(|e| with_log_line(conn, &run, &of, e))
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(err)?;
            let cite = Cite {
                handle: h,
                run,
                run_source: of.source.clone(),
                device: row["a_dev"].as_str().unwrap_or_default().to_string(),
                name: None,
                table: kind.word().to_string(),
                command: None,
                seq: None,
                at: None,
                at_kind,
            };
            Ok(Resolved::Found {
                cite: Box::new(cite),
                row,
                raw: RawReply::None,
                derived_from,
            })
        }
    }
}

/// `run`'s `table` for `device`, from its rows, the command log lines
/// that feed it, and the device's plan. `catalogs` gives the tables a
/// command the plan skipped would have fed.
pub fn coverage(
    conn: &Connection,
    run: &str,
    device: &str,
    table: &str,
    catalogs: &[corelens_catalog::Catalog],
) -> Result<Coverage, String> {
    let err = |e: rusqlite::Error| e.to_string();
    if !cdb::TABLES.iter().any(|(t, _)| *t == table) {
        return Err(format!("There is no table called {table}."));
    }
    let Some(of) = run_of(conn, run).map_err(err)? else {
        return Err("That collection run no longer exists.".into());
    };
    let rows: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM d_{table} WHERE run_id = ?1 AND device_id = ?2"),
            params![run, device],
            |r| r.get(0),
        )
        .map_err(err)?;
    if rows > 0 {
        return Ok(Coverage::Collected { rows });
    }
    let log = cdb::list_log(conn, run, Some(device)).map_err(err)?;
    let dev = cdb::list_devices(conn, run)
        .map_err(err)?
        .into_iter()
        .find(|d| d.device_id == device);
    coverage_of(
        &of.source,
        of.started_ms,
        0,
        &log,
        dev.as_ref(),
        table,
        catalogs,
    )
}

/// `coverage` from what has already been read: the run's source and start,
/// how many rows `table` holds for the device, the device's command log
/// lines and its record (`None` when it is not in the run). A caller
/// that asks about many devices and tables reads those once.
pub fn coverage_of(
    source: &str,
    started_ms: i64,
    rows: i64,
    log: &[cdb::LogEntry],
    dev: Option<&cdb::DeviceSummary>,
    table: &str,
    catalogs: &[corelens_catalog::Catalog],
) -> Result<Coverage, String> {
    let of = RunOf {
        project: String::new(),
        source: source.to_string(),
        started_ms,
        diagnostic_dir: None,
    };
    if rows > 0 {
        return Ok(Coverage::Collected { rows });
    }
    let feeding: Vec<&cdb::LogEntry> = log
        .iter()
        .filter(|l| l.kind != "probe" && l.feeds.iter().any(|f| f == table))
        .collect();
    let not_run = |s: &str| matches!(s, "skipped" | "refused" | "unsupported");
    if let Some(l) = feeding
        .iter()
        .find(|l| l.status != "ok" && !not_run(&l.status))
    {
        return Ok(Coverage::Failed {
            command: l.cmd.clone(),
            status: l.status.clone(),
            error: l.error.clone(),
        });
    }
    if let Some(l) = feeding.iter().find(|l| l.status == "ok") {
        return Ok(Coverage::RanEmpty {
            command: l.cmd.clone(),
            at: of.at(l.ran_at),
            at_kind: of.at_kind(),
        });
    }
    if let Some(l) = feeding.first() {
        return Ok(Coverage::NotRun {
            command: Some(l.cmd.clone()),
            status: l.status.clone(),
            reason: l.error.clone(),
        });
    }
    let dev = dev.ok_or("That device is not in this run.")?;
    if let Some(failure) = &dev.failure {
        return Ok(Coverage::NotRun {
            command: None,
            status: "deviceFailed".into(),
            reason: Some(failure.clone()),
        });
    }
    let plan = dev.plan.as_ref().unwrap_or(&Value::Null);
    let feeds = |v: &Value| {
        v.get("feeds")
            .and_then(Value::as_array)
            .is_some_and(|f| f.iter().any(|x| x.as_str() == Some(table)))
    };
    if let Some(step) = plan
        .get("steps")
        .and_then(Value::as_array)
        .and_then(|s| s.iter().find(|s| feeds(s)))
    {
        // An import reads every planned command it has a file for, so a
        // step without a line was not in the files, not cut short.
        let status = if of.at_kind() == AtKind::Import {
            "notCaptured"
        } else {
            "notSent"
        };
        return Ok(Coverage::NotRun {
            command: step.get("cmd").and_then(Value::as_str).map(str::to_string),
            status: status.into(),
            reason: None,
        });
    }
    let catalog = dev
        .os
        .as_deref()
        .and_then(|os| catalogs.iter().find(|c| c.os == os));
    for skipped in plan
        .get("skipped")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = skipped
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if catalog.is_some_and(|c| {
            c.commands
                .iter()
                .any(|c| c.id == id && c.feeds.iter().any(|f| f == table))
        }) {
            return Ok(Coverage::NotRun {
                command: skipped
                    .get("cmd")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                status: "planSkipped".into(),
                reason: skipped
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            });
        }
    }
    Ok(Coverage::NotPlanned)
}

/// What an evidence handle names, in the open project.
#[tauri::command(async)]
pub fn cite_resolve(
    state: State<'_, AppState>,
    project_id: String,
    handle: String,
) -> Result<Resolved, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    resolve(&conn, &project_id, &handle)
}

/// Why a run's table holds what it does for one device, in the open project.
#[tauri::command(async)]
pub fn cite_coverage(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    run_id: String,
    device_id: String,
    table: String,
) -> Result<Coverage, String> {
    let catalogs = corelens_catalog::load_dir(&crate::collection::catalog_dir(&app)?)
        .map_err(|e| format!("The discovery catalogs could not be read: {e}"))?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let of = run_of(&conn, &run_id)
        .map_err(|e| e.to_string())?
        .ok_or("That collection run no longer exists.")?;
    crate::commands::not_another_project(&state, &of.project)?;
    coverage(&conn, &run_id, &device_id, &table, &catalogs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cdb::{open_run, write_device, write_log, write_raw, write_row, LogEntry, Source};
    use corelens_collect::tables::normalise;
    use serde_json::json;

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
            "cv-cite-{name}-{}-{}",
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
        at: Option<i64>,
        raw_ref: Option<&str>,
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
            raw_ref: raw_ref.map(str::to_string),
            error: error.map(str::to_string),
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: at,
        }
    }

    /// One run of two switches: an ARP table, interfaces and neighbours,
    /// each fact with its command log line and its kept reply. An import
    /// is written as the importer writes it: a capture file does not say
    /// when the device answered, so no line or row has a reply time.
    fn a_run(c: &Connection, run: &str, project: &str, source: &str, base_at: i64) {
        open_run(c, run, project, "192.0.2.1", false, None, source).unwrap();
        for (dev, host, name, peer, local, remote) in [
            ("dev-a", "192.0.2.1", "SW-A", "SW-B", "Gi1/0/1", "Gi1/0/2"),
            ("dev-b", "192.0.2.2", "SW-B", "SW-A", "Gi1/0/2", "Gi1/0/1"),
        ] {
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
            let entries: [(i64, &str, &str, &str, serde_json::Value); 3] = [
                (
                    1,
                    "show_version",
                    "show version",
                    "device",
                    json!({"hostname": name, "serial": format!("FAKE-{name}")}),
                ),
                (
                    2,
                    "show_cdp_neighbors_detail",
                    "show cdp neighbors detail",
                    "neighbor",
                    json!({"neighbor_name": peer, "local_interface": local, "neighbor_interface": remote}),
                ),
                (
                    3,
                    "show_ip_arp",
                    "show ip arp",
                    "arp",
                    json!({"address": "192.0.2.50", "mac": "0200.0000.0050", "interface": "Vlan10"}),
                ),
            ];
            for (seq, step, cmd, table, v) in entries {
                let at = (source != "import").then_some(base_at + seq);
                let raw_ref = format!("{host}/{seq:03}-{}.txt", cmd.replace(' ', "-"));
                write_log(
                    c,
                    run,
                    dev,
                    seq,
                    &line(
                        dev,
                        seq,
                        step,
                        cmd,
                        &[table],
                        "ok",
                        1,
                        at,
                        Some(&raw_ref),
                        None,
                    ),
                )
                .unwrap();
                write_raw(c, run, &raw_ref, &format!("{name}# {cmd}\n...")).unwrap();
                let mut n = normalise(table, &v);
                if table == "neighbor" {
                    n.columns.insert("proto".into(), "cdp".into());
                }
                write_row(
                    c,
                    run,
                    dev,
                    Source {
                        step_id: step,
                        seq,
                        ran_at: at,
                    },
                    &n,
                )
                .unwrap();
            }
        }
    }

    fn started(c: &Connection, run: &str) -> i64 {
        c.query_row(
            "SELECT started_ms FROM collection_runs WHERE id = ?1",
            [run],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn found(r: Resolved) -> (Cite, Value, RawReply, Vec<Value>) {
        match r {
            Resolved::Found {
                cite,
                row,
                raw,
                derived_from,
            } => (*cite, row, raw, derived_from),
            other => panic!("not found: {other:?}"),
        }
    }

    /// The way out keeps a handle, since what it rests on can be cited
    /// like any link's, and whoever reads the evidence is told what it
    /// is: where a default route leaves, no cable and no neighbour.
    #[test]
    fn the_way_out_is_cited_as_the_way_out_and_a_cable_as_a_link() {
        let d = db("wayout");
        let c = &d.conn;
        a_run(c, "col-1", "p1", "live", 1_796_000_000_000);
        write_row(
            c,
            "col-1",
            "dev-a",
            Source {
                step_id: "show_ip_route",
                seq: 4,
                ran_at: Some(1_796_000_000_004),
            },
            &normalise(
                "route",
                &json!({"protocol": "S", "network": "0.0.0.0", "prefix_length": "0", "nexthop_ip": "203.0.113.1"}),
            ),
        )
        .unwrap();
        let graph = corelens_topology::build(&cdb::topology_input(c, "col-1").unwrap());
        cdb::write_topology(c, "col-1", &graph).unwrap();
        let links = derived_rows(c, "col-1", Derived::Link).unwrap();
        assert_eq!(links.len(), 2, "{links:#?}");
        let (mut ways_out, mut cables) = (0, 0);
        for (handle, _) in &links {
            let (cite, row, _, derived_from) = found(resolve(c, "p1", handle).unwrap());
            assert!(!derived_from.is_empty(), "{row}");
            let said = crate::ai::grounding::origin_line(&cite, &row);
            if row["kind"] == "default_route" {
                ways_out += 1;
                assert!(is_way_out(&row));
                assert!(
                    said.contains("the way out") && said.contains("not a cable"),
                    "{said}"
                );
            } else {
                cables += 1;
                assert!(!is_way_out(&row));
                assert!(said.ends_with("table link"), "{said}");
            }
        }
        assert_eq!((ways_out, cables), (1, 1));
        assert_eq!(
            serde_json::to_value(corelens_topology::LinkKind::DefaultRoute).unwrap(),
            WAY_OUT_KIND
        );
    }

    #[test]
    fn handles_parse_and_refuse_what_is_not_one() {
        assert_eq!(
            parse("ev:col-1/dev-a/3/arp/0123456789ab").unwrap(),
            Handle::Row {
                run: "col-1".into(),
                device: "dev-a".into(),
                seq: 3,
                table: "arp".into(),
                h12: "0123456789ab".into()
            }
        );
        // Interface names keep their slashes and colons.
        assert_eq!(
            parse("ev:col-1/link/SW-A:Gi1/0/1~SW-B:ge-0/0/0:1/0123456789ab").unwrap(),
            Handle::Derived {
                run: "col-1".into(),
                kind: Derived::Link,
                ends: "SW-A:Gi1/0/1~SW-B:ge-0/0/0:1".into(),
                h12: "0123456789ab".into()
            }
        );
        for bad in [
            "",
            "col-1/dev-a/3/arp/0123456789ab",
            "ev:col-1/dev-a/3/nosuch/0123456789ab",
            "ev:col-1/dev-a/x/arp/0123456789ab",
            "ev:col-1/dev-a/3/arp/0123",
            "ev:col-1/dev-a/3/arp/0123456789AB",
            "ev:/dev-a/3/arp/0123456789ab",
            "ev:col-1/link/nowhere/0123456789ab",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} parsed");
        }
    }

    #[test]
    fn the_hash_ignores_key_order_and_absent_columns() {
        let a = row_hash(
            &[
                ("ip", Some("192.0.2.5".into())),
                ("mac", Some("0200.0000.0005".into())),
                ("vrf", None),
            ],
            &json!({"b": 1, "a": [1, {"y": 2, "x": 1}]}),
        );
        let b = row_hash(
            &[
                ("mac", Some("0200.0000.0005".into())),
                ("ip", Some("192.0.2.5".into())),
            ],
            &serde_json::from_str(r#"{"a":[1,{"x":1,"y":2}],"b":1}"#).unwrap(),
        );
        assert_eq!(a, b);
        assert!(is_h12(&a));
        assert_ne!(a, row_hash(&[("ip", Some("192.0.2.6".into()))], &json!({})));
    }

    /// Every row of both runs, read as the page reads them, resolves to
    /// the device, the command sent and the time its reply arrived.
    #[test]
    fn every_rows_handle_resolves_to_its_device_command_and_time() {
        let d = db("every");
        let c = &d.conn;
        a_run(c, "col-1", "p1", "live", 1_796_000_000_000);
        a_run(c, "col-2", "p1", "live", 1_796_100_000_000);
        let mut seen = 0;
        for run in ["col-1", "col-2"] {
            for (table, _) in cdb::TABLES {
                for row in cdb::read_table(c, run, table, None).unwrap() {
                    let handle = row_handle(run, table, &row).expect("every row has a handle");
                    let (cite, back, raw, _) = found(resolve(c, "p1", &handle).unwrap());
                    assert_eq!(cite.handle, handle);
                    assert_eq!(
                        (cite.run.as_str(), cite.device.as_str(), cite.table.as_str()),
                        (run, row["_device"].as_str().unwrap(), *table)
                    );
                    assert_eq!(cite.command.as_deref(), row["_cmd"].as_str());
                    assert_eq!(cite.seq, row["_seq"].as_i64());
                    assert_eq!(cite.at, row["_ran_at"].as_i64());
                    assert_eq!(
                        (cite.at_kind, cite.run_source.as_str()),
                        (AtKind::Reply, "live")
                    );
                    assert_eq!(back, row);
                    assert!(
                        matches!(raw, RawReply::Kept { ref text } if text.contains(cite.command.as_deref().unwrap())),
                        "{raw:?}"
                    );
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 12);
        // The same fact in two runs is two handles, one per run.
        let one = cdb::read_table(c, "col-1", "arp", Some("dev-a")).unwrap();
        let two = cdb::read_table(c, "col-2", "arp", Some("dev-a")).unwrap();
        assert_eq!(one[0]["_h"], two[0]["_h"]);
        assert_ne!(
            row_handle("col-1", "arp", &one[0]),
            row_handle("col-2", "arp", &two[0])
        );
    }

    #[test]
    fn a_changed_row_answers_that_the_evidence_changed() {
        let d = db("changed");
        let c = &d.conn;
        a_run(c, "col-1", "p1", "live", 1_796_000_000_000);
        let row = cdb::read_table(c, "col-1", "arp", Some("dev-a"))
            .unwrap()
            .remove(0);
        let handle = row_handle("col-1", "arp", &row).unwrap();
        c.execute("UPDATE d_arp SET mac = '0200.0000.0099' WHERE run_id = 'col-1' AND device_id = 'dev-a'", []).unwrap();
        assert_eq!(
            resolve(c, "p1", &handle).unwrap(),
            Resolved::Changed {
                handle: handle.clone()
            }
        );
        // Never a neighbouring row: another row of the same command is not it.
        write_row(
            c,
            "col-1",
            "dev-a",
            Source {
                step_id: "show_ip_arp",
                seq: 3,
                ran_at: Some(1),
            },
            &normalise(
                "arp",
                &json!({"address": "192.0.2.51", "mac": "0200.0000.0051"}),
            ),
        )
        .unwrap();
        assert!(matches!(
            resolve(c, "p1", &handle).unwrap(),
            Resolved::Changed { .. }
        ));
        // Two identical rows are one fact.
        let twin = normalise(
            "arp",
            &json!({"address": "192.0.2.51", "mac": "0200.0000.0051"}),
        );
        write_row(
            c,
            "col-1",
            "dev-a",
            Source {
                step_id: "show_ip_arp",
                seq: 3,
                ran_at: Some(1),
            },
            &twin,
        )
        .unwrap();
        let rows = cdb::read_table(c, "col-1", "arp", Some("dev-a")).unwrap();
        assert_eq!(rows[1]["_h"], rows[2]["_h"]);
        assert!(matches!(
            resolve(c, "p1", &row_handle("col-1", "arp", &rows[2]).unwrap()).unwrap(),
            Resolved::Found { .. }
        ));
    }

    #[test]
    fn a_handle_from_another_project_is_refused() {
        let d = db("other");
        let c = &d.conn;
        a_run(c, "col-9", "p2", "live", 1_796_000_000_000);
        let row = cdb::read_table(c, "col-9", "device", Some("dev-a"))
            .unwrap()
            .remove(0);
        let handle = row_handle("col-9", "device", &row).unwrap();
        let e = resolve(c, "p1", &handle).unwrap_err();
        assert!(
            e.contains("another project") || e.contains("other than this one"),
            "{e}"
        );
        assert!(matches!(
            resolve(c, "p2", &handle).unwrap(),
            Resolved::Found { .. }
        ));
        assert!(resolve(c, "p1", "ev:col-gone/dev-a/1/device/0123456789ab")
            .unwrap_err()
            .contains("no longer exists"));
    }

    #[test]
    fn an_imported_runs_cite_says_imported() {
        let d = db("import");
        let c = &d.conn;
        a_run(c, "imp-1", "p1", "import", 1_796_000_000_000);
        let row = cdb::read_table(c, "imp-1", "arp", Some("dev-b"))
            .unwrap()
            .remove(0);
        let (cite, ..) =
            found(resolve(c, "p1", &row_handle("imp-1", "arp", &row).unwrap()).unwrap());
        assert_eq!(
            (cite.run_source.as_str(), cite.at_kind),
            ("import", AtKind::Import)
        );
        let json = serde_json::to_value(&cite).unwrap();
        assert_eq!(
            (json["atKind"].as_str(), json["runSource"].as_str()),
            (Some("import"), Some("import"))
        );
        assert_eq!(
            row["_ran_at"],
            Value::Null,
            "an import records no reply time"
        );
        assert_eq!(
            cite.at,
            Some(started(c, "imp-1")),
            "an import is timed by when it was imported"
        );
    }

    /// A run whose replies were also written to its diagnostic folder
    /// still gives them once the database no longer keeps them.
    #[test]
    fn a_reply_kept_in_the_runs_folder_is_given_from_there() {
        let d = db("folder");
        let c = &d.conn;
        a_run(c, "col-1", "p1", "live", 1_796_000_000_000);
        let folder = d.dir.join("diagnostic");
        c.execute(
            "UPDATE collection_runs SET diagnostic_dir = ?2 WHERE id = ?1",
            params!["col-1", folder.to_string_lossy()],
        )
        .unwrap();
        let handle = row_handle(
            "col-1",
            "arp",
            &cdb::read_table(c, "col-1", "arp", Some("dev-a")).unwrap()[0],
        )
        .unwrap();
        let raw_ref: String = c.query_row("SELECT raw_ref FROM command_log WHERE run_id = 'col-1' AND device_id = 'dev-a' AND seq = 3", [], |r| r.get(0)).unwrap();
        let path = folder.join(&raw_ref);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "SW-A# show ip arp\nfrom the folder").unwrap();
        c.execute("DELETE FROM command_raw WHERE run_id = 'col-1'", [])
            .unwrap();
        assert_eq!(
            found(resolve(c, "p1", &handle).unwrap()).2,
            RawReply::Kept {
                text: "SW-A# show ip arp\nfrom the folder".into()
            }
        );
        // Gone from the folder too: not kept.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            found(resolve(c, "p1", &handle).unwrap()).2,
            RawReply::NotKept {
                kept_runs: cdb::RAW_KEPT_RUNS
            }
        );
        // A reference that would leave the folder is never followed.
        std::fs::write(d.dir.join("outside.txt"), "outside").unwrap();
        c.execute("UPDATE command_log SET raw_ref = '../outside.txt' WHERE run_id = 'col-1' AND device_id = 'dev-a' AND seq = 3", []).unwrap();
        assert_eq!(
            found(resolve(c, "p1", &handle).unwrap()).2,
            RawReply::NotKept {
                kept_runs: cdb::RAW_KEPT_RUNS
            }
        );
    }

    #[test]
    fn a_run_past_the_kept_runs_says_its_reply_was_not_kept() {
        let d = db("kept");
        let c = &d.conn;
        let runs: Vec<String> = (0..=cdb::RAW_KEPT_RUNS)
            .map(|n| format!("col-{n:02}"))
            .collect();
        for (n, run) in runs.iter().enumerate() {
            a_run(c, run, "p1", "live", 1_796_000_000_000 + n as i64 * 1000);
            c.execute(
                "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
                params![run, 1000 + n as i64],
            )
            .unwrap();
        }
        cdb::prune_raw(c, "p1", cdb::RAW_KEPT_RUNS).unwrap();
        let handle_of = |run: &str| {
            row_handle(
                run,
                "arp",
                &cdb::read_table(c, run, "arp", Some("dev-a")).unwrap()[0],
            )
            .unwrap()
        };
        let (cite, _, raw, _) = found(resolve(c, "p1", &handle_of(&runs[0])).unwrap());
        assert_eq!(raw, RawReply::NotKept { kept_runs: 10 });
        assert_eq!(
            cite.command.as_deref(),
            Some("show ip arp"),
            "the fact still cites its command"
        );
        assert!(matches!(
            found(resolve(c, "p1", &handle_of(&runs[1])).unwrap()).2,
            RawReply::Kept { .. }
        ));
        // A row no command log line stands behind has no reply at all.
        write_row(
            c,
            &runs[1],
            "dev-a",
            "show_ip_arp",
            &normalise(
                "arp",
                &json!({"address": "192.0.2.77", "mac": "0200.0000.0077"}),
            ),
        )
        .unwrap();
        let rows = cdb::read_table(c, &runs[1], "arp", Some("dev-a")).unwrap();
        let bare = row_handle(&runs[1], "arp", rows.last().unwrap()).unwrap();
        assert!(bare.contains("/dev-a/0/arp/"), "{bare}");
        let (cite, _, raw, _) = found(resolve(c, "p1", &bare).unwrap());
        assert_eq!((raw, cite.seq, cite.command), (RawReply::None, None, None));
    }

    /// Each of the five states from the command log rows that make it.
    #[test]
    fn coverage_says_why_a_table_is_empty() {
        let d = db("coverage");
        let c = &d.conn;
        let catalogs = corelens_catalog::load_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../resources/catalog"),
        )
        .unwrap();
        let ios = catalogs.iter().find(|c| c.os == "cisco_ios").unwrap();
        // A command of the IOS catalog and a table it feeds, for the plan's skipped list.
        let skipped_cmd = ios
            .commands
            .iter()
            .find(|c| c.feeds.iter().any(|f| f == "vrf"))
            .expect("an IOS command feeds vrf");
        let feeds_nothing_on_ios = cdb::TABLES
            .iter()
            .map(|(t, _)| *t)
            .find(|t| !ios.commands.iter().any(|c| c.feeds.iter().any(|f| f == t)))
            .expect("a table IOS never feeds");

        open_run(c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        let plan = json!({
            "steps": [{"id": "show_lldp", "cmd": "show lldp neighbors detail", "feeds": ["neighbor"]}],
            "skipped": [{"id": skipped_cmd.id, "cmd": skipped_cmd.cmd, "reason": "gate `cap.vrf` is not met"}],
        });
        write_device(
            c,
            "col-1",
            "dev-a",
            "192.0.2.1",
            Some("cisco_ios"),
            Some("switch"),
            &[],
            "",
            "SW-A#",
            None,
            &[],
            None,
            &[],
            Some(&plan),
        )
        .unwrap();
        let at = 1_796_000_000_500;
        write_log(
            c,
            "col-1",
            "dev-a",
            1,
            &line(
                "dev-a",
                1,
                "show_ip_arp",
                "show ip arp",
                &["arp"],
                "ok",
                1,
                Some(at),
                None,
                None,
            ),
        )
        .unwrap();
        write_row(
            c,
            "col-1",
            "dev-a",
            Source {
                step_id: "show_ip_arp",
                seq: 1,
                ran_at: Some(at),
            },
            &normalise(
                "arp",
                &json!({"address": "192.0.2.5", "mac": "0200.0000.0005"}),
            ),
        )
        .unwrap();
        write_log(
            c,
            "col-1",
            "dev-a",
            2,
            &line(
                "dev-a",
                2,
                "show_mac",
                "show mac address-table",
                &["mac_table"],
                "ok",
                0,
                Some(at + 1),
                None,
                None,
            ),
        )
        .unwrap();
        write_log(
            c,
            "col-1",
            "dev-a",
            3,
            &line(
                "dev-a",
                3,
                "show_ip_route",
                "show ip route",
                &["route"],
                "timeout",
                0,
                None,
                None,
                Some("no reply in 30 s"),
            ),
        )
        .unwrap();
        write_log(
            c,
            "col-1",
            "dev-a",
            4,
            &line(
                "dev-a",
                4,
                "show_etherchannel",
                "show etherchannel summary",
                &["lag"],
                "unsupported",
                0,
                None,
                None,
                Some("% Invalid input detected"),
            ),
        )
        .unwrap();
        write_log(
            c,
            "col-1",
            "dev-a",
            5,
            &line(
                "dev-a",
                5,
                "show_standby",
                "show standby",
                &["fhrp"],
                "refused",
                0,
                None,
                None,
                None,
            ),
        )
        .unwrap();
        write_log(
            c,
            "col-1",
            "dev-a",
            6,
            &line(
                "dev-a",
                6,
                "show_vlan",
                "show vlan brief",
                &["vlan"],
                "error",
                0,
                None,
                None,
                Some("parse failed"),
            ),
        )
        .unwrap();
        // One feeder of a table empty and another failed: the failure is what is said.
        write_log(
            c,
            "col-1",
            "dev-a",
            7,
            &line(
                "dev-a",
                7,
                "show_vlan_2",
                "show vlan",
                &["vlan"],
                "ok",
                0,
                Some(at + 7),
                None,
                None,
            ),
        )
        .unwrap();
        let cov = |table: &str| coverage(c, "col-1", "dev-a", table, &catalogs).unwrap();

        assert_eq!(cov("arp"), Coverage::Collected { rows: 1 });
        assert_eq!(
            cov("mac_table"),
            Coverage::RanEmpty {
                command: "show mac address-table".into(),
                at: Some(at + 1),
                at_kind: AtKind::Reply
            }
        );
        assert_eq!(
            cov("route"),
            Coverage::Failed {
                command: "show ip route".into(),
                status: "timeout".into(),
                error: Some("no reply in 30 s".into())
            }
        );
        assert_eq!(
            cov("vlan"),
            Coverage::Failed {
                command: "show vlan brief".into(),
                status: "error".into(),
                error: Some("parse failed".into())
            }
        );
        assert_eq!(
            cov("lag"),
            Coverage::NotRun {
                command: Some("show etherchannel summary".into()),
                status: "unsupported".into(),
                reason: Some("% Invalid input detected".into())
            }
        );
        assert_eq!(
            cov("fhrp"),
            Coverage::NotRun {
                command: Some("show standby".into()),
                status: "refused".into(),
                reason: None
            }
        );
        assert_eq!(
            cov("neighbor"),
            Coverage::NotRun {
                command: Some("show lldp neighbors detail".into()),
                status: "notSent".into(),
                reason: None
            }
        );
        assert_eq!(
            cov("vrf"),
            Coverage::NotRun {
                command: Some(skipped_cmd.cmd.clone()),
                status: "planSkipped".into(),
                reason: Some("gate `cap.vrf` is not met".into())
            }
        );
        assert_eq!(cov(feeds_nothing_on_ios), Coverage::NotPlanned);
        assert!(coverage(c, "col-1", "dev-a", "nosuch", &catalogs).is_err());
        assert!(coverage(c, "col-1", "dev-zz", "tunnel", &catalogs)
            .unwrap_err()
            .contains("not in this run"));

        // A device that could not be collected says so.
        write_device(
            c,
            "col-1",
            "dev-b",
            "192.0.2.2",
            None,
            None,
            &[],
            "",
            "",
            None,
            &[],
            Some("auth"),
            &[],
            None,
        )
        .unwrap();
        assert_eq!(
            coverage(c, "col-1", "dev-b", "arp", &catalogs).unwrap(),
            Coverage::NotRun {
                command: None,
                status: "deviceFailed".into(),
                reason: Some("auth".into())
            }
        );

        // An imported run's empty answer is timed by the import, whose
        // lines carry no reply time; a planned command with no file was
        // not captured, which is not a run that ended early.
        open_run(c, "imp-1", "p1", "/captures", false, None, "import").unwrap();
        let imp_plan = json!({
            "steps": [
                {"id": "show_mac", "cmd": "show mac address-table", "feeds": ["mac_table"]},
                {"id": "show_ip_route", "cmd": "show ip route", "feeds": ["route"]},
            ],
            "skipped": [],
        });
        write_device(
            c,
            "imp-1",
            "dev-a",
            "SW-A",
            Some("cisco_ios"),
            None,
            &[],
            "",
            "SW-A#",
            None,
            &[],
            None,
            &[],
            Some(&imp_plan),
        )
        .unwrap();
        write_log(
            c,
            "imp-1",
            "dev-a",
            1,
            &line(
                "dev-a",
                1,
                "show_mac",
                "show mac address-table",
                &["mac_table"],
                "ok",
                0,
                None,
                None,
                None,
            ),
        )
        .unwrap();
        assert_eq!(
            coverage(c, "imp-1", "dev-a", "mac_table", &catalogs).unwrap(),
            Coverage::RanEmpty {
                command: "show mac address-table".into(),
                at: Some(started(c, "imp-1")),
                at_kind: AtKind::Import
            }
        );
        assert_eq!(
            coverage(c, "imp-1", "dev-a", "route", &catalogs).unwrap(),
            Coverage::NotRun {
                command: Some("show ip route".into()),
                status: "notCaptured".into(),
                reason: None
            }
        );

        let json = serde_json::to_value(cov("mac_table")).unwrap();
        assert_eq!(
            json,
            json!({"state": "ranEmpty", "command": "show mac address-table", "at": at + 1, "atKind": "reply"})
        );
        assert_eq!(
            serde_json::to_value(Coverage::NotPlanned).unwrap(),
            json!({"state": "notPlanned"})
        );
    }

    /// Links are rewritten whenever the topology is: an identical rewrite
    /// keeps their handles, a moved end does not.
    #[test]
    fn link_handles_survive_an_identical_rewrite_and_not_a_moved_end() {
        let d = db("links");
        let c = &d.conn;
        a_run(c, "col-1", "p1", "live", 1_796_000_000_000);
        let graph = corelens_topology::build(&cdb::topology_input(c, "col-1").unwrap());
        assert_eq!(graph.links.len(), 1);
        cdb::write_topology(c, "col-1", &graph).unwrap();
        let links = derived_rows(c, "col-1", Derived::Link).unwrap();
        assert_eq!(links.len(), 1);
        let handle = links[0].0.clone();
        assert!(
            handle
                .starts_with("ev:col-1/link/SW-A:GigabitEthernet1/0/1~SW-B:GigabitEthernet1/0/2/"),
            "{handle}"
        );
        assert!(parse(&handle).is_ok());
        let (cite, row, raw, derived_from) = found(resolve(c, "p1", &handle).unwrap());
        assert_eq!(
            (cite.table.as_str(), cite.command.as_ref(), raw),
            ("link", None, RawReply::None)
        );
        assert!(
            !derived_from.is_empty(),
            "the link names the rows it was derived from: {row}"
        );
        // Each names the command as sent, its command log line and its time.
        for e in &derived_from {
            assert_eq!(e["cmd"], "show cdp neighbors detail", "{e}");
            assert_eq!(e["seq"], 2, "{e}");
            assert_eq!(e["at"], 1_796_000_000_002_i64, "{e}");
        }

        // Rewritten from the same rows: the same handle.
        let again = corelens_topology::build(&cdb::topology_input(c, "col-1").unwrap());
        cdb::write_topology(c, "col-1", &again).unwrap();
        assert!(matches!(
            resolve(c, "p1", &handle).unwrap(),
            Resolved::Found { .. }
        ));

        // One end moves to another port: the handle says the evidence changed.
        c.execute("UPDATE d_neighbor SET rem_port_id = 'Gi1/0/9' WHERE run_id = 'col-1' AND device_id = 'dev-a'", []).unwrap();
        c.execute("UPDATE d_neighbor SET local_if = 'Gi1/0/9' WHERE run_id = 'col-1' AND device_id = 'dev-b'", []).unwrap();
        let moved = corelens_topology::build(&cdb::topology_input(c, "col-1").unwrap());
        cdb::write_topology(c, "col-1", &moved).unwrap();
        assert_eq!(derived_rows(c, "col-1", Derived::Link).unwrap().len(), 1);
        assert_eq!(
            resolve(c, "p1", &handle).unwrap(),
            Resolved::Changed { handle }
        );
    }

    /// `_h` is the page's and the handles' only; the topology builder and
    /// the fact diff never see it as a column.
    #[test]
    fn the_row_hash_is_not_a_column_to_the_builder() {
        let d = db("builder");
        let c = &d.conn;
        a_run(c, "col-1", "p1", "live", 1_796_000_000_000);
        let rows = cdb::read_table(c, "col-1", "arp", None).unwrap();
        assert!(rows.iter().all(|r| r["_h"].as_str().is_some_and(is_h12)));
        for dev in cdb::topology_input(c, "col-1").unwrap() {
            for rows in dev.tables.values() {
                assert!(rows.iter().all(|r| !r.columns.contains_key("_h")));
            }
        }
    }
}
