//! Which session engine each OS's sessions go through, and what session
//! shadows found.
//!
//! **The engine per OS.** The Rust session engine is the default: every
//! OS goes through the engine its catalog names, `session_engine: rust`
//! for every OS the Rust engine drives (every OS as shipped) and the
//! Python sidecar for one whose catalog says nothing, an OS the Rust
//! engine cannot drive yet. A person may choose the other engine for an
//! OS here, in Settings, with the switch on (a person's "Let me use the
//! Python sidecar" in Settings, kept as `sessionEngineSwitch`, or the
//! start-up variable). The choice is kept
//! on this computer as one setting, `sessionEngines`, which only
//! [`session_engine_set`] and [`session_engine_set_many`] write, and only
//! with `rust` or `sidecar`. A run may also ask for one engine for every
//! device, for that run alone ([`run_choice`]). Beside
//! each OS is whether the Rust engine's session for it has met hardware
//! (the catalog's `session_verified`, apart from the commands'
//! `verified:`): `unverified` until a support capture says otherwise.
//!
//! **Shadows.** A run with "Compare the two session engines" ticked logs
//! in to every device a second time, through the other engine, after its
//! first session has closed, and compares each reply
//! (`corelens_collect::shadow`). What is kept here, schema 35, is a line
//! per device (engines, how many commands were compared and differed, and
//! why the second session ended early, as a status word) and a locator per
//! difference: the command, its context, the part, the line number and a
//! keyed hash of each side. Never a reply, a prompt, a hostname read from
//! a device, or an error message, which could quote one. Every text kept
//! passes the secret scrubber unchanged, or is not kept.
//!
//! The hashes are keyed with a key derived from the vault's when it is
//! open, so its owner can check a line against them later and nobody with
//! the database alone can; with the vault locked, a key made for the run and
//! forgotten after it. Rows go with their run, and so with their project.

use std::collections::BTreeMap;

use hmac::{Hmac, Mac};
use rusqlite::{params, Connection};
use serde::Serialize;
use sha2::Sha256;
use tauri::{AppHandle, State};

use corelens_catalog::Catalog;
use corelens_collect::engine::{Choice, Kind, Switch};
use corelens_collect::scrub::scrub;
use corelens_collect::shadow::{DeviceShadow, ShadowKey};

use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

/// The setting that holds a person's engine per OS, as one JSON object.
pub const ENGINES_KEY: &str = "sessionEngines";

/// This computer's switch that lets an OS's engine be chosen (the Python
/// sidecar instead of the Rust default) and the two compared: `1` when a
/// person turned it on in Settings → Session engines, absent otherwise.
/// Every value it has ever held means the same: a copy that turned it on
/// to try the Rust engine, before that was the default, keeps it on, and
/// keeps every choice made under it. Written only by [`session_engine_switch_set`]; not a
/// key the page's general setting command, a project, a workspace or an
/// assistant can write.
pub const SWITCH_KEY: &str = "sessionEngineSwitch";

const KEY_LABEL: &[u8] = b"corelens session shadow: keyed reply lines v1";

/// Schema 35: the session shadows.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS session_shadow_devices (
            run_id TEXT NOT NULL REFERENCES collection_runs (id) ON DELETE CASCADE,
            device_id TEXT NOT NULL,
            host TEXT NOT NULL,
            os TEXT NOT NULL,
            primary_engine TEXT NOT NULL CHECK (primary_engine IN ('sidecar', 'rust')),
            shadow_engine TEXT NOT NULL CHECK (shadow_engine IN ('sidecar', 'rust') AND shadow_engine <> primary_engine),
            compared INTEGER NOT NULL,
            mismatches INTEGER NOT NULL,
            failure TEXT,
            keyed_by TEXT NOT NULL CHECK (keyed_by IN ('vault', 'run')),
            at_ms INTEGER NOT NULL,
            PRIMARY KEY (run_id, device_id)
        );
        CREATE TABLE IF NOT EXISTS session_shadow_mismatches (
            run_id TEXT NOT NULL REFERENCES collection_runs (id) ON DELETE CASCADE,
            device_id TEXT NOT NULL,
            seq INTEGER NOT NULL,
            cmd TEXT NOT NULL,
            context TEXT,
            part TEXT NOT NULL CHECK (part IN ('status', 'text', 'rows', 'error', 'contexts')),
            line INTEGER NOT NULL,
            primary_hash TEXT NOT NULL,
            shadow_hash TEXT NOT NULL,
            PRIMARY KEY (run_id, device_id, seq)
        );",
    )
}

/// What stands where a text would not pass the scrubber unchanged.
const WITHHELD: &str = "(withheld)";

/// `text` if the scrubber leaves it as it is, otherwise [`WITHHELD`].
fn passing(text: &str) -> String {
    if scrub(text) == text {
        text.to_string()
    } else {
        WITHHELD.to_string()
    }
}

/// A status word as an engine gives it, or `error` for anything that is not one.
fn status_word(word: &str) -> String {
    if !word.is_empty()
        && word.len() <= 32
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '_' || c == ' ')
    {
        word.to_string()
    } else {
        "error".to_string()
    }
}

/// A hash as a locator holds it: hex, or `absent`.
fn hash_word(h: &str) -> String {
    if h == corelens_collect::shadow::ABSENT
        || (h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
    {
        h.to_string()
    } else {
        WITHHELD.to_string()
    }
}

/// Keep one device's shadow under its run.
pub fn write(
    conn: &Connection,
    run_id: &str,
    device_id: &str,
    found: &DeviceShadow,
    keyed_by: &str,
    at_ms: i64,
) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO session_shadow_devices (run_id, device_id, host, os, primary_engine, shadow_engine, compared, mismatches, failure, keyed_by, at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![run_id, device_id, passing(&found.host), passing(&found.os), found.primary, found.shadow, found.compared as i64, found.mismatches.len() as i64, found.failure.as_deref().map(status_word), keyed_by, at_ms],
    )?;
    tx.execute(
        "DELETE FROM session_shadow_mismatches WHERE run_id = ?1 AND device_id = ?2",
        params![run_id, device_id],
    )?;
    for (seq, m) in found.mismatches.iter().enumerate() {
        tx.execute(
            "INSERT INTO session_shadow_mismatches (run_id, device_id, seq, cmd, context, part, line, primary_hash, shadow_hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![run_id, device_id, seq as i64, passing(&m.cmd), m.context.as_deref().map(passing), m.part, m.line, hash_word(&m.primary), hash_word(&m.shadow)],
        )?;
    }
    tx.commit()
}

/// The compare period, per OS: how many runs shadowed it, and of those how
/// many had no difference and no early end, how many had a difference, and
/// how many ended early with none; with the devices, commands and
/// differences behind them and the first and last time. The numbers an OS's
/// move to the Rust engine is decided on.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PeriodLine {
    pub os: String,
    pub runs: i64,
    pub clean_runs: i64,
    pub mismatched_runs: i64,
    pub failed_runs: i64,
    pub devices: i64,
    pub commands: i64,
    pub mismatches: i64,
    pub first_ms: i64,
    pub last_ms: i64,
}

/// Over one project's runs, or every run when `project_id` is `None`.
pub fn period(conn: &Connection, project_id: Option<&str>) -> rusqlite::Result<Vec<PeriodLine>> {
    let mut stmt = conn.prepare(
        "WITH per_run AS (
            SELECT d.os AS os, d.run_id AS run_id, COUNT(*) AS devices, SUM(d.compared) AS commands, SUM(d.mismatches) AS mismatches,
                   SUM(CASE WHEN d.failure IS NOT NULL THEN 1 ELSE 0 END) AS failures, MIN(d.at_ms) AS first_ms, MAX(d.at_ms) AS last_ms
              FROM session_shadow_devices d JOIN collection_runs r ON r.id = d.run_id
             WHERE ?1 IS NULL OR r.project_id = ?1
             GROUP BY d.os, d.run_id)
         SELECT os, COUNT(*),
                SUM(CASE WHEN mismatches = 0 AND failures = 0 THEN 1 ELSE 0 END),
                SUM(CASE WHEN mismatches > 0 THEN 1 ELSE 0 END),
                SUM(CASE WHEN mismatches = 0 AND failures > 0 THEN 1 ELSE 0 END),
                SUM(devices), SUM(commands), SUM(mismatches), MIN(first_ms), MAX(last_ms)
           FROM per_run GROUP BY os ORDER BY os",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok(PeriodLine {
            os: r.get(0)?,
            runs: r.get(1)?,
            clean_runs: r.get(2)?,
            mismatched_runs: r.get(3)?,
            failed_runs: r.get(4)?,
            devices: r.get(5)?,
            commands: r.get(6)?,
            mismatches: r.get(7)?,
            first_ms: r.get(8)?,
            last_ms: r.get(9)?,
        })
    })?;
    rows.collect()
}

/// Every shadow kept, as one JSON document: the compare period, each
/// device's line and each locator. Locators only; no reply text was kept to
/// export.
pub fn export(conn: &Connection, now_ms: i64) -> rusqlite::Result<String> {
    let mut devices = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT d.run_id, r.project_id, d.device_id, d.host, d.os, d.primary_engine, d.shadow_engine, d.compared, d.mismatches, d.failure, d.keyed_by, d.at_ms
               FROM session_shadow_devices d JOIN collection_runs r ON r.id = d.run_id ORDER BY d.at_ms, d.run_id, d.device_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(serde_json::json!({
                "run": r.get::<_, String>(0)?, "project": r.get::<_, String>(1)?, "device": r.get::<_, String>(2)?, "host": r.get::<_, String>(3)?, "os": r.get::<_, String>(4)?,
                "primary": r.get::<_, String>(5)?, "shadow": r.get::<_, String>(6)?, "compared": r.get::<_, i64>(7)?, "mismatches": r.get::<_, i64>(8)?,
                "failure": r.get::<_, Option<String>>(9)?, "keyedBy": r.get::<_, String>(10)?, "atMs": r.get::<_, i64>(11)?,
            }))
        })?;
        for row in rows {
            devices.push(row?);
        }
    }
    let mut locators = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT run_id, device_id, seq, cmd, context, part, line, primary_hash, shadow_hash FROM session_shadow_mismatches ORDER BY run_id, device_id, seq")?;
        let rows = stmt.query_map([], |r| {
            Ok(serde_json::json!({
                "run": r.get::<_, String>(0)?, "device": r.get::<_, String>(1)?, "seq": r.get::<_, i64>(2)?, "cmd": r.get::<_, String>(3)?, "context": r.get::<_, Option<String>>(4)?,
                "part": r.get::<_, String>(5)?, "line": r.get::<_, i64>(6)?, "primaryHash": r.get::<_, String>(7)?, "shadowHash": r.get::<_, String>(8)?,
            }))
        })?;
        for row in rows {
            locators.push(row?);
        }
    }
    let doc = serde_json::json!({
        "kind": "corelens session shadows",
        "exportedMs": now_ms,
        "about": "Each device collected by one session engine and repeated by the other. A difference is located by command, part and line, each side as a keyed hash; no reply text is kept or exported.",
        "period": period(conn, None)?,
        "devices": devices,
        "mismatches": locators,
    });
    Ok(serde_json::to_string_pretty(&doc).unwrap_or_default())
}

/// Forget every shadow kept. Returns how many device lines went.
pub fn clear(conn: &Connection) -> rusqlite::Result<usize> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM session_shadow_mismatches", [])?;
    let n = tx.execute("DELETE FROM session_shadow_devices", [])?;
    tx.commit()?;
    Ok(n)
}

/// The key a run's locators are hashed with, and what it was made from:
/// `vault` (derived from the vault's key, open now) or `run` (made for this
/// run and never written down).
pub fn run_key(state: &AppState) -> (ShadowKey, &'static str) {
    if let Ok(guard) = state.vault_key.lock() {
        if let Some(key) = guard.as_ref() {
            let bytes = corelens_discover::vault::key_bytes(key);
            if let Ok(mut mac) = <Hmac<Sha256> as Mac>::new_from_slice(&bytes) {
                mac.update(KEY_LABEL);
                let mut derived = [0u8; 32];
                derived.copy_from_slice(&mac.finalize().into_bytes());
                return (ShadowKey::new(derived), "vault");
            }
        }
    }
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("the system's random source answers");
    (ShadowKey::new(bytes), "run")
}

/// A person's engine per OS: only `rust` and `sidecar` are read back.
pub fn chosen(conn: &Connection) -> BTreeMap<String, String> {
    let all = crate::db::all_settings(conn).unwrap_or_default();
    let parsed: BTreeMap<String, String> = all
        .get(ENGINES_KEY)
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or_default();
    parsed
        .into_iter()
        .filter(|(_, e)| e == "rust" || e == "sidecar")
        .collect()
}

/// One OS as Settings lists it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OsEngine {
    pub os: String,
    pub vendor: String,
    pub name: String,
    /// What its catalog says: `rust` for every OS as shipped.
    pub catalog: &'static str,
    /// What a person chose here, if anything.
    pub chosen: Option<String>,
    /// The engine its sessions go through.
    pub engine: &'static str,
    /// Whether the Rust engine's session for it has met hardware:
    /// `unverified` or `lab`.
    pub rust_session: &'static str,
    /// The environment puts every OS on the Rust engine.
    pub environment: bool,
}

/// Every OS with a session to carry (not the Dashboard API), as Settings
/// lists it, each on the engine `switch` gives it.
pub fn engines(
    catalogs: &[Catalog],
    chosen: &BTreeMap<String, String>,
    switch: Switch,
) -> Vec<OsEngine> {
    let choice = switch.choice(catalogs, chosen);
    let environment = switch == Switch::Rust;
    let mut out: Vec<OsEngine> = catalogs
        .iter()
        .filter(|c| c.fingerprint.is_some())
        .map(|c| OsEngine {
            os: c.os.clone(),
            vendor: c.vendor.clone(),
            name: c.name.clone(),
            catalog: c.session_engine(),
            chosen: chosen.get(&c.os).cloned(),
            engine: choice.for_os(&c.os).name(),
            rust_session: if c.rust_session_met_hardware() {
                "lab"
            } else {
                "unverified"
            },
            environment,
        })
        .collect();
    out.sort_by_key(|e| (e.vendor.to_lowercase(), e.name.to_lowercase()));
    out
}

#[tauri::command(async)]
pub fn session_engines(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Vec<OsEngine>> {
    let catalogs = crate::collection::load_catalogs(&app)?;
    let conn = state.db.lock().map_err(db_err)?;
    Ok(engines(&catalogs, &chosen(&conn), switch(&conn)))
}

/// Whether a person turned the switch on in Settings on this computer.
/// Only this computer's own settings are read, and only `1` is on.
pub fn setting_on(conn: &Connection) -> bool {
    crate::db::all_settings(conn)
        .ok()
        .and_then(|all| all.get(SWITCH_KEY).cloned())
        .as_deref()
        == Some("1")
}

/// The switch in force with the start-up variable's value `variable`: the
/// Settings switch or the variable (`choose` or `rust`).
pub fn switch_of(conn: &Connection, variable: Option<&str>) -> Switch {
    Switch::effective(setting_on(conn), variable)
}

/// The switch in force now. Read where it is used, at each collection and
/// each choice, so a change in Settings applies to the next one without a
/// restart.
pub fn switch(conn: &Connection) -> Switch {
    switch_of(conn, variable().as_deref())
}

/// The switch as Settings shows it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwitchState {
    /// In force: the Settings switch or the start-up variable.
    pub on: bool,
    /// What the Settings switch itself is set to.
    pub setting: bool,
    /// `choose` or `rust` where the start-up variable turns it on.
    pub variable: Option<&'static str>,
}

/// The switch with the start-up variable's value `variable`.
pub fn switch_state(conn: &Connection, variable: Option<&str>) -> SwitchState {
    let effective = switch_of(conn, variable);
    SwitchState {
        on: effective.is_on(),
        setting: setting_on(conn),
        variable: match Switch::of(variable) {
            Switch::Off => None,
            Switch::Choose => Some("choose"),
            Switch::Rust => Some("rust"),
        },
    }
}

/// Turns the Settings switch on or off. Off forgets nothing: the choices
/// per OS are kept for when it is on again.
pub fn set_switch(conn: &Connection, on: bool) -> CmdResult<()> {
    crate::db::set_setting(conn, SWITCH_KEY, on.then_some("1")).map_err(db_err)
}

fn variable() -> Option<String> {
    std::env::var(corelens_collect::engine::ENGINE_VARIABLE).ok()
}

#[tauri::command(async)]
pub fn session_engine_switch(state: State<'_, AppState>) -> CmdResult<SwitchState> {
    let conn = state.db.lock().map_err(db_err)?;
    Ok(switch_state(&conn, variable().as_deref()))
}

/// The Settings switch, from the page alone: a person's click. No
/// assistant's tool and no import reaches it.
#[tauri::command(async)]
pub fn session_engine_switch_set(state: State<'_, AppState>, on: bool) -> CmdResult<SwitchState> {
    let conn = state.db.lock().map_err(db_err)?;
    set_switch(&conn, on)?;
    crate::applog::info(
        "settings",
        if on {
            "the Rust session engine switch was turned on in Settings"
        } else {
            "the Rust session engine switch was turned off in Settings"
        },
    );
    Ok(switch_state(&conn, variable().as_deref()))
}

/// Refused unless the switch lets an OS's engine be chosen or the two
/// compared: `what` is what was asked for.
pub fn switch_allows(switch: Switch, what: &str) -> CmdResult<()> {
    if switch.is_on() {
        Ok(())
    } else {
        Err(format!("{what} is off on this copy: every OS uses its default session engine, the Rust session engine where it drives the OS. Turn on “Let me use the Python sidecar” in Settings → Session engines to use it."))
    }
}

/// The engine each OS of a run's sessions goes through: as `switch` and
/// Settings give it, or, where the run asks for one engine (`over`), every
/// OS on that engine for this run alone, the first identification
/// included. A run's own engine is a choice of engine like any other, so
/// it needs the switch; it wins over Settings and over the start-up
/// variable, being the most particular choice made.
pub fn run_choice(
    switch: Switch,
    catalogs: &[Catalog],
    chosen: &BTreeMap<String, String>,
    over: Option<Kind>,
) -> CmdResult<Choice> {
    match over {
        None => Ok(switch.choice(catalogs, chosen)),
        Some(kind) => {
            switch_allows(switch, "Choosing the session engine for a run")?;
            Ok(match kind {
                Kind::Rust => Choice::every_os_rust(),
                Kind::Sidecar => Choice::sidecar(),
            })
        }
    }
}

/// Choose the engine for one OS: `rust`, `sidecar`, or nothing for its
/// catalog's own. A choice equal to the catalog's is not kept.
pub fn set_engine(
    conn: &Connection,
    catalogs: &[Catalog],
    os: &str,
    engine: Option<&str>,
) -> CmdResult<()> {
    set_engines(conn, catalogs, &[os.to_string()], engine)
}

/// Choose one engine for several OSes at once, as [`set_engine`] does for
/// one: every OS is checked before anything is written, and the choices
/// are written together, so a list naming an OS that is not there changes
/// none of them.
pub fn set_engines(
    conn: &Connection,
    catalogs: &[Catalog],
    oses: &[String],
    engine: Option<&str>,
) -> CmdResult<()> {
    if let Some(e) = engine {
        if e != "rust" && e != "sidecar" {
            return Err(format!(
                "{e:?} is not a session engine; it is rust or sidecar."
            ));
        }
    }
    let mut found = Vec::with_capacity(oses.len());
    for os in oses {
        let Some(catalog) = catalogs
            .iter()
            .find(|c| &c.os == os && c.fingerprint.is_some())
        else {
            return Err(format!("There is no OS {os:?} to choose an engine for."));
        };
        found.push(catalog);
    }
    if found.is_empty() {
        return Ok(());
    }
    let mut all = chosen(conn);
    for catalog in found {
        match engine {
            Some(e) if e != catalog.session_engine() => {
                all.insert(catalog.os.clone(), e.to_string());
            }
            _ => {
                all.remove(&catalog.os);
            }
        }
    }
    let value = if all.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&all).unwrap_or_default())
    };
    crate::db::set_setting(conn, ENGINES_KEY, value.as_deref()).map_err(db_err)
}

#[tauri::command(async)]
pub fn session_engine_set(
    app: AppHandle,
    state: State<'_, AppState>,
    os: String,
    engine: Option<String>,
) -> CmdResult<Vec<OsEngine>> {
    let catalogs = crate::collection::load_catalogs(&app)?;
    let conn = state.db.lock().map_err(db_err)?;
    let switch = switch(&conn);
    switch_allows(switch, "Choosing a session engine")?;
    set_engine(&conn, &catalogs, &os, engine.as_deref())?;
    Ok(engines(&catalogs, &chosen(&conn), switch))
}

/// Several OSes moved to one engine, or back to each catalog's own, in
/// one write: Settings' change to every OS or to the ones ticked.
#[tauri::command(async)]
pub fn session_engine_set_many(
    app: AppHandle,
    state: State<'_, AppState>,
    oses: Vec<String>,
    engine: Option<String>,
) -> CmdResult<Vec<OsEngine>> {
    let catalogs = crate::collection::load_catalogs(&app)?;
    let conn = state.db.lock().map_err(db_err)?;
    let switch = switch(&conn);
    switch_allows(switch, "Choosing a session engine")?;
    set_engines(&conn, &catalogs, &oses, engine.as_deref())?;
    Ok(engines(&catalogs, &chosen(&conn), switch))
}

#[tauri::command(async)]
pub fn session_shadow_report(
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> CmdResult<Vec<PeriodLine>> {
    let conn = state.db.lock().map_err(db_err)?;
    period(&conn, project_id.as_deref().filter(|p| !p.is_empty())).map_err(db_err)
}

#[tauri::command(async)]
pub fn session_shadow_export(state: State<'_, AppState>) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let conn = state.db.lock().map_err(db_err)?;
    export(&conn, crate::db::now_ms()).map_err(db_err)
}

#[tauri::command(async)]
pub fn session_shadow_clear(state: State<'_, AppState>) -> CmdResult<usize> {
    let conn = state.db.lock().map_err(db_err)?;
    clear(&conn).map_err(db_err)
}

/// Every column of the two tables as text, row after row: what a test
/// reads to see what was kept.
#[cfg(test)]
pub(crate) fn everything_kept(c: &Connection) -> String {
    let mut out = String::new();
    for table in ["session_shadow_devices", "session_shadow_mismatches"] {
        let cols: Vec<String> = c
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let sql = format!(
            "SELECT {} FROM {table}",
            cols.iter()
                .map(|c| format!("COALESCE(CAST({c} AS TEXT), '')"))
                .collect::<Vec<_>>()
                .join(" || char(31) || ")
        );
        for row in c
            .prepare(&sql)
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
        {
            out.push_str(&row.unwrap());
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_collect::shadow::{compare, Locator};

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        c
    }

    fn catalogs() -> Vec<Catalog> {
        corelens_catalog::load_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../resources/catalog"),
        )
        .unwrap()
    }

    /// The shipped catalogs with every OS but Cisco IOS put back on the
    /// sidecar: a mix of the two engines, for the tests of how a choice
    /// combines with each catalog's own.
    fn mixed() -> Vec<Catalog> {
        let mut mixed = catalogs();
        for c in &mut mixed {
            if c.os != "cisco_ios" {
                c.session_engine = Some("sidecar".into());
            }
        }
        mixed
    }

    /// The Rust session as the shipped catalogs record it: met in a lab
    /// only for the ASA (ASAv 9.24, a failover pair), unverified for the
    /// rest.
    fn shipped_rust_session(os: &str) -> &'static str {
        if os == "cisco_asa" {
            "lab"
        } else {
            "unverified"
        }
    }

    /// As shipped, every OS is listed on the Rust engine, its catalog's,
    /// with the switch off or on, and its Rust session as its catalog
    /// records it.
    #[test]
    fn every_shipped_os_is_listed_on_the_rust_engine() {
        let catalogs = catalogs();
        for switch in [Switch::Off, Switch::Choose] {
            let listed = engines(&catalogs, &BTreeMap::new(), switch);
            assert!(listed.len() >= 29, "{}", listed.len());
            assert!(
                listed.iter().all(|e| e.engine == "rust"
                    && e.catalog == "rust"
                    && e.rust_session == shipped_rust_session(&e.os)),
                "{switch:?}"
            );
        }
    }

    /// A copy with nothing in its settings, a new install, has the Rust
    /// engine for every OS it drives, whatever the switch: and an OS it
    /// does not drive yet (a catalog that does not name it) stays on the
    /// Python sidecar, which Settings shows as that OS's default.
    #[test]
    fn a_fresh_copy_has_the_rust_engine_for_every_os_it_drives() {
        let c = db();
        assert!(!crate::db::all_settings(&c)
            .unwrap()
            .contains_key(ENGINES_KEY));
        assert!(!setting_on(&c));
        let mixed = mixed();
        for switch in [switch_of(&c, None), Switch::Choose] {
            let listed = engines(&mixed, &chosen(&c), switch);
            let ios = listed.iter().find(|e| e.os == "cisco_ios").unwrap();
            assert_eq!(
                (ios.engine, ios.catalog, ios.chosen.as_deref()),
                ("rust", "rust", None)
            );
            assert!(listed
                .iter()
                .filter(|e| e.os != "cisco_ios")
                .all(|e| e.engine == "sidecar" && e.catalog == "sidecar" && e.chosen.is_none()));
            let run = run_choice(switch, &mixed, &chosen(&c), None).unwrap();
            assert_eq!(
                (run.for_os("cisco_ios"), run.for_os("cisco_nxos")),
                (Kind::Rust, Kind::Sidecar),
                "{switch:?}"
            );
        }
        let shipped = run_choice(switch_of(&c, None), &catalogs(), &chosen(&c), None).unwrap();
        assert!(
            shipped.every(),
            "every shipped OS, and so the fingerprint pass, on the Rust engine"
        );
    }

    /// A copy where a person turned the switch on and put an OS on the
    /// Python sidecar keeps that choice: the OS stays on the sidecar, and
    /// the rest stay on the Rust engine.
    #[test]
    fn a_python_choice_made_before_keeps_its_os_on_the_sidecar() {
        let c = db();
        crate::db::set_setting(&c, SWITCH_KEY, Some("1")).unwrap();
        crate::db::set_setting(&c, ENGINES_KEY, Some(r#"{"cisco_ios":"sidecar"}"#)).unwrap();
        let catalogs = catalogs();
        let switch = switch_of(&c, None);
        assert_eq!(switch, Switch::Choose);
        let listed = engines(&catalogs, &chosen(&c), switch);
        let ios = listed.iter().find(|e| e.os == "cisco_ios").unwrap();
        assert_eq!(
            (ios.engine, ios.catalog, ios.chosen.as_deref()),
            ("sidecar", "rust", Some("sidecar"))
        );
        assert!(listed
            .iter()
            .filter(|e| e.os != "cisco_ios")
            .all(|e| e.engine == "rust"));
        let run = run_choice(switch, &catalogs, &chosen(&c), None).unwrap();
        assert_eq!(
            (run.for_os("cisco_ios"), run.for_os("fortios"), run.every()),
            (Kind::Sidecar, Kind::Rust, false)
        );
    }

    fn found(
        host: &str,
        os: &str,
        mismatches: Vec<Locator>,
        failure: Option<&str>,
    ) -> DeviceShadow {
        DeviceShadow {
            host: host.into(),
            os: os.into(),
            primary: "sidecar".into(),
            shadow: "rust".into(),
            compared: 40,
            mismatches,
            failure: failure.map(Into::into),
        }
    }

    /// Two replies that differ, compared as a shadow compares them, kept,
    /// and the database read back: the command, the line and two hashes are
    /// there; not one line of either reply, nor its secret.
    #[test]
    fn no_reply_text_is_in_the_shadow_store() {
        let c = db();
        crate::collection_db::open_run(&c, "run-1", "p1", "192.0.2.1", false, None, "live")
            .unwrap();
        let first = "FAKE-SW-1 uptime is 3 weeks, 2 days\nusername admin secret 0 not-a-real-password\nSystem serial number FAKE0001X\n";
        let second = "FAKE-SW-1 uptime is 3 weeks, 3 days\nusername admin secret 0 not-a-real-password\nSystem serial number FAKE0001X\n";
        let a = corelens_collect::CommandOutcome {
            status: "ok".into(),
            raw: first.into(),
            ..Default::default()
        };
        let b = corelens_collect::CommandOutcome {
            status: "ok".into(),
            raw: second.into(),
            ..Default::default()
        };
        let key = ShadowKey::new([1; 32]);
        let m = compare("show version", None, &a, &b, &key).unwrap();
        write(
            &c,
            "run-1",
            "dev-1",
            &found("192.0.2.1", "cisco_ios", vec![m], None),
            "run",
            1_796_000_000_000,
        )
        .unwrap();
        let kept = everything_kept(&c);
        assert!(
            kept.contains("show version")
                && kept.contains(&key.hash("FAKE-SW-1 uptime is 3 weeks, 2 days")),
            "{kept}"
        );
        for line in first.lines().chain(second.lines()) {
            assert!(!kept.contains(line), "{line:?} is in the store: {kept}");
        }
        for word in [
            "FAKE-SW-1",
            "uptime",
            "not-a-real-password",
            "FAKE0001X",
            "weeks",
        ] {
            assert!(!kept.contains(word), "{word} is in the store: {kept}");
        }
        assert_eq!(
            scrub(&kept),
            kept,
            "what is kept passes the scrubber unchanged"
        );
        // The export holds what the store holds and no more.
        let exported = export(&c, 1).unwrap();
        for word in ["FAKE-SW-1", "uptime", "not-a-real-password", "FAKE0001X"] {
            assert!(!exported.contains(word), "{word} is in the export");
        }
        assert!(exported.contains(&key.hash("FAKE-SW-1 uptime is 3 weeks, 3 days")));
    }

    /// Whatever reaches the store that is not a locator's own vocabulary is
    /// not kept as it came: a failure that is a message, a hash that is
    /// text, a command carrying a secret.
    #[test]
    fn only_words_numbers_and_hashes_are_kept() {
        let c = db();
        crate::collection_db::open_run(&c, "run-1", "p1", "192.0.2.1", false, None, "live")
            .unwrap();
        let odd = Locator {
            cmd: "snmp-server community fake-community RO".into(),
            context: None,
            part: "text".into(),
            line: 3,
            primary: "FAKE-SW-1#".into(),
            shadow: corelens_collect::shadow::ABSENT.into(),
        };
        write(
            &c,
            "run-1",
            "dev-1",
            &found(
                "192.0.2.1",
                "cisco_ios",
                vec![odd],
                Some("Login incorrect for FAKE-SW-1"),
            ),
            "run",
            1,
        )
        .unwrap();
        let kept = everything_kept(&c);
        assert!(
            !kept.contains("fake-community")
                && !kept.contains("FAKE-SW-1")
                && !kept.contains("Login incorrect"),
            "{kept}"
        );
        assert!(
            kept.contains(WITHHELD) && kept.contains("absent") && kept.contains("error"),
            "{kept}"
        );
    }

    /// The compare period counts runs per OS, each run once per OS: with no
    /// difference, with one, and ended early with none; over one project or
    /// all; and Clear empties it.
    #[test]
    fn the_compare_period_counts_runs_per_os() {
        let c = db();
        let key = ShadowKey::new([2; 32]);
        let diff = compare(
            "show clock",
            None,
            &corelens_collect::CommandOutcome {
                status: "ok".into(),
                raw: "a".into(),
                ..Default::default()
            },
            &corelens_collect::CommandOutcome {
                status: "ok".into(),
                raw: "b".into(),
                ..Default::default()
            },
            &key,
        )
        .unwrap();
        for (run, project) in [("r1", "p1"), ("r2", "p1"), ("r3", "p1"), ("r4", "p2")] {
            crate::collection_db::open_run(&c, run, project, "x", false, None, "live").unwrap();
        }
        // r1: two IOS devices, both clean; an ASA clean.
        write(
            &c,
            "r1",
            "d1",
            &found("192.0.2.1", "cisco_ios", vec![], None),
            "vault",
            10,
        )
        .unwrap();
        write(
            &c,
            "r1",
            "d2",
            &found("192.0.2.2", "cisco_ios", vec![], None),
            "vault",
            11,
        )
        .unwrap();
        write(
            &c,
            "r1",
            "d3",
            &found("192.0.2.3", "cisco_asa", vec![], None),
            "vault",
            12,
        )
        .unwrap();
        // r2: one IOS device differs.
        write(
            &c,
            "r2",
            "d1",
            &found("192.0.2.1", "cisco_ios", vec![diff.clone()], None),
            "vault",
            20,
        )
        .unwrap();
        write(
            &c,
            "r2",
            "d2",
            &found("192.0.2.2", "cisco_ios", vec![], None),
            "vault",
            21,
        )
        .unwrap();
        // r3: an IOS device's second session ended early.
        write(
            &c,
            "r3",
            "d1",
            &found("192.0.2.1", "cisco_ios", vec![], Some("timeout")),
            "run",
            30,
        )
        .unwrap();
        // r4, another project: clean.
        write(
            &c,
            "r4",
            "d9",
            &found("192.0.2.9", "cisco_ios", vec![], None),
            "run",
            40,
        )
        .unwrap();
        let all = period(&c, None).unwrap();
        let ios = all.iter().find(|l| l.os == "cisco_ios").unwrap();
        assert_eq!(
            (
                ios.runs,
                ios.clean_runs,
                ios.mismatched_runs,
                ios.failed_runs,
                ios.devices,
                ios.mismatches
            ),
            (4, 2, 1, 1, 6, 1)
        );
        assert_eq!((ios.first_ms, ios.last_ms), (10, 40));
        let asa = all.iter().find(|l| l.os == "cisco_asa").unwrap();
        assert_eq!((asa.runs, asa.clean_runs, asa.mismatched_runs), (1, 1, 0));
        let p2 = period(&c, Some("p2")).unwrap();
        assert_eq!(p2.len(), 1);
        assert_eq!(
            (p2[0].os.as_str(), p2[0].runs, p2[0].clean_runs),
            ("cisco_ios", 1, 1)
        );
        // A run deleted takes its shadows with it.
        c.execute("DELETE FROM collection_runs WHERE id = 'r4'", [])
            .unwrap();
        assert!(period(&c, Some("p2")).unwrap().is_empty());
        assert_eq!(clear(&c).unwrap(), 6);
        assert!(period(&c, None).unwrap().is_empty());
        let n: i64 = c
            .query_row("SELECT count(*) FROM session_shadow_mismatches", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(n, 0);
    }

    /// A person's choice moves one OS and is kept only as `rust` or
    /// `sidecar`; choosing the catalog's own forgets the choice; an OS that
    /// is not there, or a word that is not an engine, is refused. Every OS
    /// is listed on its catalog's engine, Cisco IOS's the Rust engine and
    /// the rest's the sidecar, with its Rust session unverified until then.
    #[test]
    fn an_engine_is_chosen_per_os_and_the_default_is_the_catalogs() {
        let c = db();
        let catalogs = mixed();
        let listed = engines(&catalogs, &chosen(&c), Switch::Choose);
        assert!(listed.len() >= 29, "{}", listed.len());
        assert!(listed.iter().all(|e| e.engine == e.catalog
            && e.rust_session == shipped_rust_session(&e.os)
            && e.chosen.is_none()));
        let catalog_of = |os: &str| listed.iter().find(|e| e.os == os).unwrap().catalog;
        assert_eq!(
            (catalog_of("cisco_ios"), catalog_of("cisco_nxos")),
            ("rust", "sidecar")
        );
        // The sidecar chosen for an OS whose catalog names the Rust engine
        // is a choice, and is kept until the catalog's own is chosen again.
        set_engine(&c, &catalogs, "cisco_ios", Some("sidecar")).unwrap();
        assert_eq!(
            chosen(&c),
            [("cisco_ios".to_string(), "sidecar".to_string())].into()
        );
        let ios = engines(&catalogs, &chosen(&c), Switch::Choose)
            .into_iter()
            .find(|e| e.os == "cisco_ios")
            .unwrap();
        assert_eq!((ios.engine, ios.catalog), ("sidecar", "rust"));
        set_engine(&c, &catalogs, "cisco_ios", Some("rust")).unwrap();
        assert!(chosen(&c).is_empty());
        assert!(
            !listed.iter().any(|e| e.os == "meraki"),
            "the Dashboard API has no session"
        );
        set_engine(&c, &catalogs, "cisco_asa", Some("rust")).unwrap();
        let listed = engines(&catalogs, &chosen(&c), Switch::Choose);
        let asa = listed.iter().find(|e| e.os == "cisco_asa").unwrap();
        assert_eq!(
            (asa.engine, asa.chosen.as_deref(), asa.rust_session),
            ("rust", Some("rust"), "lab"),
            "the Rust engine chosen is as verified as its catalog says"
        );
        assert!(listed
            .iter()
            .filter(|e| e.os != "cisco_asa")
            .all(|e| e.engine == e.catalog));
        assert!(set_engine(&c, &catalogs, "cisco_asa", Some("python")).is_err());
        assert!(set_engine(&c, &catalogs, "nonesuch", Some("rust")).is_err());
        assert!(set_engine(&c, &catalogs, "meraki", Some("rust")).is_err());
        set_engine(&c, &catalogs, "cisco_asa", Some("sidecar")).unwrap();
        assert!(
            chosen(&c).is_empty(),
            "the catalog's own engine is no choice to keep"
        );
        assert_eq!(crate::db::all_settings(&c).unwrap().get(ENGINES_KEY), None);
        // A setting written by something else is read only for its engines.
        crate::db::set_setting(
            &c,
            ENGINES_KEY,
            Some(r#"{"cisco_ios":"rust","panos":"turbo"}"#),
        )
        .unwrap();
        assert_eq!(
            chosen(&c),
            [("cisco_ios".to_string(), "rust".to_string())].into()
        );
        // The environment moves every OS, and Settings says so.
        assert!(engines(&catalogs, &BTreeMap::new(), Switch::Rust)
            .iter()
            .all(|e| e.engine == "rust"
                && e.environment
                && e.rust_session == shipped_rust_session(&e.os)));
    }

    /// With the switch off, the default, a choice kept in Settings moves
    /// no OS from its catalog's engine, none can be made, and no run may
    /// compare the two engines.
    #[test]
    fn with_the_switch_off_no_choice_or_comparison_takes_effect() {
        let c = db();
        let catalogs = mixed();
        set_engine(&c, &catalogs, "cisco_asa", Some("rust")).unwrap();
        let listed = engines(&catalogs, &chosen(&c), Switch::Off);
        assert!(
            listed
                .iter()
                .all(|e| e.engine == e.catalog && !e.environment),
            "an OS moved with the switch off"
        );
        let refused = switch_allows(Switch::Off, "Choosing a session engine").unwrap_err();
        assert!(
            refused.starts_with("Choosing a session engine is off")
                && refused.contains("Settings → Session engines")
                && refused.contains("Let me use the Python sidecar")
                && !refused.contains("CORELENS_SESSION_ENGINE"),
            "{refused}"
        );
        let compare = switch_allows(Switch::Off, "Comparing the session engines").unwrap_err();
        assert!(
            compare.starts_with("Comparing the session engines is off")
                && compare.contains("Settings → Session engines"),
            "{compare}"
        );
        assert!(
            switch_allows(Switch::Choose, "x").is_ok() && switch_allows(Switch::Rust, "x").is_ok()
        );
    }

    /// The switch in force is the Settings switch or the start-up variable,
    /// read from the database each time it is asked for: off with neither,
    /// on (choose) with the Settings switch alone, and as the variable says
    /// where it says choose or rust.
    #[test]
    fn the_switch_in_force_is_the_setting_or_the_variable() {
        let c = db();
        assert!(!setting_on(&c));
        for (setting, variable, expected) in [
            (false, None, Switch::Off),
            (false, Some("choose"), Switch::Choose),
            (false, Some("rust"), Switch::Rust),
            (true, None, Switch::Choose),
            (true, Some("choose"), Switch::Choose),
            (true, Some("rust"), Switch::Rust),
        ] {
            set_switch(&c, setting).unwrap();
            assert_eq!(setting_on(&c), setting);
            assert_eq!(switch_of(&c, variable), expected, "{setting} {variable:?}");
            let state = switch_state(&c, variable);
            assert_eq!(
                (state.on, state.setting, state.variable),
                (
                    expected.is_on(),
                    setting,
                    match variable {
                        Some("choose") => Some("choose"),
                        Some("rust") => Some("rust"),
                        _ => None,
                    }
                ),
                "{setting} {variable:?}"
            );
        }
        // Off is no row at all, as for every other switch of this table.
        set_switch(&c, false).unwrap();
        assert_eq!(crate::db::all_settings(&c).unwrap().get(SWITCH_KEY), None);
    }

    /// Turned off, every OS is back on its catalog's engine at the next collection,
    /// and the choices made are kept for when it is turned on again.
    #[test]
    fn turning_the_switch_off_keeps_the_choices() {
        let c = db();
        let catalogs = mixed();
        set_switch(&c, true).unwrap();
        set_engine(&c, &catalogs, "cisco_asa", Some("rust")).unwrap();
        let rust_for = |c: &Connection| {
            switch_of(c, None)
                .choice(&catalogs, &chosen(c))
                .for_os("cisco_asa")
        };
        assert_eq!(rust_for(&c), corelens_collect::engine::Kind::Rust);
        set_switch(&c, false).unwrap();
        assert_eq!(rust_for(&c), corelens_collect::engine::Kind::Sidecar);
        assert!(engines(&catalogs, &chosen(&c), switch_of(&c, None))
            .iter()
            .all(|e| e.engine == e.catalog));
        assert_eq!(
            chosen(&c).get("cisco_asa").map(String::as_str),
            Some("rust")
        );
        set_switch(&c, true).unwrap();
        assert_eq!(rust_for(&c), corelens_collect::engine::Kind::Rust);
    }

    /// Several OSes are moved at once with one write: every one to the
    /// engine named, or back to its catalog's own; a list naming an OS
    /// that is not there, or a word that is not an engine, changes none.
    #[test]
    fn several_oses_are_chosen_at_once_or_none_is() {
        let c = db();
        let catalogs = mixed();
        let two = ["cisco_asa".to_string(), "fortios".to_string()];
        set_engines(&c, &catalogs, &two, Some("rust")).unwrap();
        assert_eq!(
            chosen(&c),
            [
                ("cisco_asa".to_string(), "rust".to_string()),
                ("fortios".to_string(), "rust".to_string())
            ]
            .into()
        );
        let listed = engines(&catalogs, &chosen(&c), Switch::Choose);
        assert_eq!(
            listed.iter().filter(|e| e.engine != e.catalog).count(),
            2,
            "only the two named moved"
        );
        // One unknown OS in the list: nothing at all is changed.
        let with_unknown = ["cisco_ios".to_string(), "nonesuch".to_string()];
        assert!(set_engines(&c, &catalogs, &with_unknown, Some("rust")).is_err());
        assert!(set_engines(&c, &catalogs, &["meraki".to_string()], Some("rust")).is_err());
        assert!(set_engines(&c, &catalogs, &two, Some("python")).is_err());
        assert_eq!(chosen(&c).len(), 2, "a refused list changed something");
        assert!(!chosen(&c).contains_key("cisco_ios"));
        // The sidecar, these two catalogs' own, is no choice to keep.
        set_engines(&c, &catalogs, &two[..1], Some("sidecar")).unwrap();
        assert_eq!(
            chosen(&c),
            [("fortios".to_string(), "rust".to_string())].into()
        );
        // Back to each catalog's own: every choice named is forgotten, and
        // with none left there is no setting at all.
        set_engines(&c, &catalogs, &two, None).unwrap();
        assert!(chosen(&c).is_empty());
        assert_eq!(crate::db::all_settings(&c).unwrap().get(ENGINES_KEY), None);
        // An empty list changes nothing and is no error.
        set_engines(&c, &catalogs, &[], Some("rust")).unwrap();
        assert!(chosen(&c).is_empty());
    }

    /// A run's own session engine, chosen for that run alone, needs the
    /// switch like every other choice of engine: off, it is refused
    /// whichever engine it names, and a run with none has each OS on its
    /// catalog's engine.
    #[test]
    fn a_run_override_needs_the_switch() {
        let c = db();
        let catalogs = mixed();
        set_engine(&c, &catalogs, "cisco_asa", Some("rust")).unwrap();
        for over in [Kind::Rust, Kind::Sidecar] {
            let refused = run_choice(Switch::Off, &catalogs, &chosen(&c), Some(over)).unwrap_err();
            assert!(
                refused.starts_with("Choosing the session engine for a run is off")
                    && refused.contains("Settings → Session engines"),
                "{refused}"
            );
        }
        let none = run_choice(Switch::Off, &catalogs, &chosen(&c), None).unwrap();
        assert_eq!(
            (none.for_os("cisco_asa"), none.for_os("cisco_ios")),
            (Kind::Sidecar, Kind::Rust),
            "the switch off moved an OS from its catalog's engine"
        );
    }

    /// With the switch on, a run's own engine puts every OS on it for that
    /// run, whatever Settings or the start-up variable chose; with none
    /// given, each OS is as Settings has it.
    #[test]
    fn a_run_override_puts_every_os_on_one_engine() {
        let c = db();
        let catalogs = mixed();
        set_engine(&c, &catalogs, "cisco_asa", Some("rust")).unwrap();
        let settings = run_choice(Switch::Choose, &catalogs, &chosen(&c), None).unwrap();
        assert_eq!(
            (
                settings.for_os("cisco_asa"),
                settings.for_os("cisco_nxos"),
                settings.for_os("cisco_ios")
            ),
            (Kind::Rust, Kind::Sidecar, Kind::Rust)
        );
        let sidecar =
            run_choice(Switch::Choose, &catalogs, &chosen(&c), Some(Kind::Sidecar)).unwrap();
        assert_eq!(sidecar.for_os("cisco_asa"), Kind::Sidecar);
        assert!(!sidecar.any_rust());
        let rust = run_choice(Switch::Choose, &catalogs, &chosen(&c), Some(Kind::Rust)).unwrap();
        assert!(rust.every(), "the first identification too");
        assert_eq!(rust.for_os("cisco_ios"), Kind::Rust);
        // The start-up variable's every-OS-on-Rust gives way to a run that
        // asked for the sidecar.
        let under_variable =
            run_choice(Switch::Rust, &catalogs, &chosen(&c), Some(Kind::Sidecar)).unwrap();
        assert!(!under_variable.any_rust());
        assert!(run_choice(Switch::Rust, &catalogs, &chosen(&c), None)
            .unwrap()
            .every());
    }

    /// Only this computer's own setting, written by the Settings switch,
    /// turns it on: not the same key in a project's settings (which a
    /// project brought in from a file or the shared folder carries), not
    /// a workspace's, and not the page's general setting command, an AI
    /// setting or anything an assistant can call.
    #[test]
    fn nothing_but_the_settings_switch_turns_it_on() {
        let c = db();
        c.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'P', 1, 1)",
            [],
        )
        .unwrap();
        crate::db::set_project_setting(&c, "p1", SWITCH_KEY, Some("1")).unwrap();
        assert!(!crate::db::is_project_key(SWITCH_KEY));
        assert!(crate::workspace_settings::set(&c, "w1", SWITCH_KEY, Some("1")).is_err());
        assert!(!crate::commands::SETTABLE.contains(&SWITCH_KEY));
        assert!(!crate::ai::KEYS.contains(&SWITCH_KEY));
        assert_eq!(switch_of(&c, None), Switch::Off);
        // A value other than the switch's own is not on either.
        crate::db::set_setting(&c, SWITCH_KEY, Some("true")).unwrap();
        assert_eq!(switch_of(&c, None), Switch::Off);
        // No tool an assistant is offered names the switch or a setting.
        let tools = include_str!("../../crates/corelens-mcp/src/tools.rs");
        assert!(!tools.contains(SWITCH_KEY) && !tools.contains("session_engine"));
    }

    /// The vault's key gives the same locators each time it is open; with
    /// it locked a run gets a key of its own.
    #[test]
    fn the_key_is_the_vaults_when_open_and_the_runs_otherwise() {
        let open = crate::mcp::roundtrip::app_state_as("unused", true);
        let (k1, by1) = run_key(&open);
        let (k2, _) = run_key(&open);
        assert_eq!((by1, k1.hash("x")), ("vault", k2.hash("x")));
        let locked = crate::mcp::roundtrip::app_state_as("unused", false);
        let (r1, by) = run_key(&locked);
        let (r2, _) = run_key(&locked);
        assert_eq!(by, "run");
        assert_ne!(r1.hash("x"), r2.hash("x"));
    }
}
