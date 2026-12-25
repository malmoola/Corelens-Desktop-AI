//! Golden configurations kept per project, and each device's newest
//! configuration judged against the ones its group has.
//!
//! The comparing is `corelens_discover::baseline`; this keeps the
//! baselines and finds the configurations to judge: the newest backup of
//! each device in the project's backup folder, and the newest whole
//! configuration a collection run kept of each device (the replies kept
//! in the database, already scrubbed). Judged when asked, so each new
//! backup or collection is judged the next time anything asks.
//!
//! A baseline's text is a configuration, so it is scrubbed of secrets
//! with the same scrub as the kept collection replies before it is kept,
//! and both sides are scrubbed before they are compared: no baseline
//! holds a device's secret and no result shows one. Baselines live in the
//! local database, never in the document, so they do not travel when a
//! project is exported or kept in a shared folder.

use std::collections::HashMap;

use corelens_discover::backup::BackupKind;
use corelens_discover::baseline::{self, DeviceKeys, GroupKind, Judged};
use rusqlite::{params, Connection, OptionalExtension};
use tauri::State;

use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

/// Longest name a baseline keeps.
const MAX_NAME: usize = 120;
/// Most baselines one project keeps.
const MAX_BASELINES: usize = 200;

/// Schema 37: the golden configurations, per project.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS config_baselines (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            name TEXT NOT NULL,
            group_kind TEXT NOT NULL,
            group_value TEXT NOT NULL DEFAULT '',
            ignore TEXT NOT NULL DEFAULT '[]',
            body TEXT NOT NULL,
            updated_ms INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS config_baselines_project ON config_baselines (project_id);",
    )
}

/// A project's baselines go with it.
pub fn forget(conn: &Connection, project_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM config_baselines WHERE project_id = ?1",
        params![project_id],
    )?;
    Ok(())
}

/// Baselines whose project is gone.
pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM config_baselines WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )
}

/// A baseline as the page sends it to be kept. An empty `id` is a new one.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BaselineInput {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub group_kind: GroupKind,
    #[serde(default)]
    pub group_value: String,
    #[serde(default)]
    pub ignore: Vec<String>,
    pub text: String,
}

/// A baseline as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Baseline {
    pub id: String,
    pub name: String,
    pub group_kind: GroupKind,
    pub group_value: String,
    pub ignore: Vec<String>,
    /// Scrubbed.
    pub text: String,
    pub updated_ms: i64,
}

/// A baseline made ready to keep: checked, and its text scrubbed.
pub fn prepare(input: BaselineInput, now_ms: i64) -> Result<Baseline, String> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err("A golden configuration needs a name.".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!(
            "A golden configuration's name is at most {MAX_NAME} characters."
        ));
    }
    let group_value = input.group_value.trim().to_string();
    if input.group_kind != GroupKind::All && group_value.is_empty() {
        return Err(format!(
            "Say which {} the golden configuration is for.",
            input.group_kind.slug()
        ));
    }
    let ignore: Vec<String> = input
        .ignore
        .iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    baseline::compile_ignore(&ignore)?;
    if input.text.trim().is_empty() {
        return Err("A golden configuration needs the configuration itself.".into());
    }
    if input.text.len() > baseline::MAX_TEXT {
        return Err("That is larger than a configuration.".into());
    }
    let id = if input.id.trim().is_empty() {
        format!("baseline-{}", uuid::Uuid::new_v4())
    } else {
        input.id.trim().to_string()
    };
    Ok(Baseline {
        id,
        name,
        group_kind: input.group_kind,
        group_value: if input.group_kind == GroupKind::All {
            String::new()
        } else {
            group_value
        },
        ignore,
        text: corelens_collect::scrub::scrub(&input.text),
        updated_ms: now_ms,
    })
}

pub fn list(conn: &Connection, project_id: &str) -> rusqlite::Result<Vec<Baseline>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, group_kind, group_value, ignore, body, updated_ms FROM config_baselines
         WHERE project_id = ?1 ORDER BY name COLLATE NOCASE, id",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        let kind: String = r.get(2)?;
        let ignore: String = r.get(4)?;
        Ok(Baseline {
            id: r.get(0)?,
            name: r.get(1)?,
            group_kind: GroupKind::from_slug(&kind).unwrap_or(GroupKind::Device),
            group_value: r.get(3)?,
            ignore: serde_json::from_str(&ignore).unwrap_or_default(),
            text: r.get(5)?,
            updated_ms: r.get(6)?,
        })
    })?;
    rows.collect()
}

/// Keeps a baseline. One of another project's, by its id, is refused.
pub fn save(conn: &Connection, project_id: &str, b: &Baseline) -> CmdResult<()> {
    let owner: Option<String> = conn
        .query_row(
            "SELECT project_id FROM config_baselines WHERE id = ?1",
            params![b.id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    match owner {
        Some(p) if p != project_id => {
            return Err("That golden configuration belongs to another project.".into())
        }
        None => {
            let n: i64 = conn
                .query_row(
                    "SELECT count(*) FROM config_baselines WHERE project_id = ?1",
                    params![project_id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if n as usize >= MAX_BASELINES {
                return Err(format!(
                    "A project keeps at most {MAX_BASELINES} golden configurations."
                ));
            }
        }
        _ => {}
    }
    conn.execute(
        "INSERT INTO config_baselines (id, project_id, name, group_kind, group_value, ignore, body, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (id) DO UPDATE SET name = ?3, group_kind = ?4, group_value = ?5, ignore = ?6, body = ?7, updated_ms = ?8",
        params![
            b.id,
            project_id,
            b.name,
            b.group_kind.slug(),
            b.group_value,
            serde_json::to_string(&b.ignore).unwrap_or_else(|_| "[]".into()),
            b.text,
            b.updated_ms
        ],
    )
    .map_err(db_err)?;
    Ok(())
}

/// Where a configuration judged came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Backup,
    Collection,
}

/// One device's newest configuration, from a backup or a collection run.
#[derive(Debug, Clone)]
pub struct Config {
    pub source: Source,
    pub device: String,
    pub address: Option<String>,
    /// The backup's folder and file, for opening it.
    pub folder: Option<String>,
    pub file: Option<String>,
    /// When it was taken: the backup's stamp, or the collection's time in
    /// milliseconds as text.
    pub taken: String,
    pub text: String,
}

/// One device's configuration against one baseline.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub baseline_id: String,
    pub baseline_name: String,
    pub device: String,
    pub address: Option<String>,
    pub source: Source,
    pub folder: Option<String>,
    pub file: Option<String>,
    pub taken: String,
    #[serde(flatten)]
    pub judged: Judged,
}

/// The newest whole configuration each device's collection runs kept, by
/// device. The replies are scrubbed and redacted when they are kept; only
/// those of the runs that still keep their replies are there.
pub fn collected_configs(conn: &Connection, project_id: &str) -> rusqlite::Result<Vec<Config>> {
    let mut stmt = conn.prepare(
        "SELECT d.host, l.run_id, l.raw_ref, l.collected_at,
                (SELECT t.hostname FROM d_device t WHERE t.run_id = l.run_id AND t.device_id = l.device_id
                   AND t.hostname IS NOT NULL AND t.hostname <> '' LIMIT 1)
         FROM command_log l
         JOIN collection_devices d ON d.run_id = l.run_id AND d.device_id = l.device_id
         JOIN collection_runs r ON r.id = l.run_id
         WHERE r.project_id = ?1 AND r.plan_only = 0 AND l.status = 'ok' AND l.raw_ref IS NOT NULL
           AND l.feeds LIKE '%\"raw_config\"%' AND (l.context_name IS NULL OR l.context_name = '')
         ORDER BY l.collected_at DESC, l.run_id DESC, l.seq DESC",
    )?;
    let rows: Vec<(String, String, String, i64, Option<String>)> = stmt
        .query_map(params![project_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (host, run, raw_ref, at, hostname) in rows {
        if seen.contains(&host) {
            continue;
        }
        let Some(text) = crate::collection_db::read_raw(conn, &run, &raw_ref)? else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        seen.insert(host.clone());
        out.push(Config {
            source: Source::Collection,
            device: hostname.unwrap_or_else(|| host.clone()),
            address: Some(host),
            folder: None,
            file: None,
            taken: at.to_string(),
            text,
        });
    }
    Ok(out)
}

/// The newest running configuration of each backed-up device.
pub fn backed_up_configs(root: &std::path::Path) -> Vec<Config> {
    let (read, _, _) = corelens_discover::configsearch::newest_configs(root, BackupKind::Running);
    read.into_iter()
        .map(|(device, folder, file, address, text)| Config {
            source: Source::Backup,
            taken: corelens_discover::backup::stamp_in(&file)
                .unwrap_or_default()
                .to_string(),
            device,
            address,
            folder: Some(folder),
            file: Some(file),
            text,
        })
        .collect()
}

/// Every configuration against every baseline its device's group has.
pub fn judge_all(
    baselines: &[Baseline],
    configs: &[Config],
    drawn: &HashMap<String, DeviceKeys>,
) -> Vec<Verdict> {
    let ready: Vec<(&Baseline, Vec<regex::Regex>, String)> = baselines
        .iter()
        .filter_map(|b| {
            // Kept scrubbed, and scrubbed again: a rule added since it was
            // kept reaches it too.
            let ignore = baseline::compile_ignore(&b.ignore).ok()?;
            Some((b, ignore, corelens_collect::scrub::scrub(&b.text)))
        })
        .collect();
    let mut out = Vec::new();
    for c in configs {
        let keys = baseline::keys_of(&c.device, c.address.as_deref(), drawn);
        let mine: Vec<_> = ready
            .iter()
            .filter(|(b, _, _)| {
                baseline::applies(
                    b.group_kind,
                    &b.group_value,
                    &c.device,
                    c.address.as_deref(),
                    keys,
                )
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        let text = corelens_collect::scrub::scrub(&c.text);
        for (b, ignore, golden) in mine {
            out.push(Verdict {
                baseline_id: b.id.clone(),
                baseline_name: b.name.clone(),
                device: c.device.clone(),
                address: c.address.clone(),
                source: c.source,
                folder: c.folder.clone(),
                file: c.file.clone(),
                taken: c.taken.clone(),
                judged: baseline::judge(golden, ignore, &text),
            });
        }
    }
    out.sort_by(|a, b| {
        a.device
            .to_lowercase()
            .cmp(&b.device.to_lowercase())
            .then_with(|| a.baseline_name.cmp(&b.baseline_name))
            .then_with(|| (a.source as u8).cmp(&(b.source as u8)))
    });
    out
}

// ---------------------------------------------------------------- commands

#[tauri::command(async)]
pub fn list_baselines(state: State<'_, AppState>, project_id: String) -> CmdResult<Vec<Baseline>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    list(&conn, &project_id).map_err(db_err)
}

/// Keeps a baseline, scrubbed, and gives it back as kept.
#[tauri::command(async)]
pub fn save_baseline(
    state: State<'_, AppState>,
    baseline: BaselineInput,
    project_id: String,
) -> CmdResult<Baseline> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    crate::commands::not_another_project(&state, &project_id)?;
    if project_id.trim().is_empty() {
        return Err("No project is open to keep a golden configuration in.".into());
    }
    let b = prepare(baseline, crate::db::now_ms())?;
    let conn = state.db.lock().map_err(db_err)?;
    save(&conn, &project_id, &b)?;
    Ok(b)
}

#[tauri::command(async)]
pub fn delete_baseline(
    state: State<'_, AppState>,
    id: String,
    project_id: String,
) -> CmdResult<()> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    conn.execute(
        "DELETE FROM config_baselines WHERE id = ?1 AND project_id = ?2",
        params![id, project_id],
    )
    .map_err(db_err)?;
    Ok(())
}

/// One backup, scrubbed, to start a baseline from. Takes a device and a
/// file name, never a path, as reading a capture does.
#[tauri::command(async)]
pub fn baseline_from_capture(
    state: State<'_, AppState>,
    device: String,
    filename: String,
    project_id: String,
) -> CmdResult<String> {
    let text = crate::discovery::read_capture(state, device, filename, project_id)?;
    Ok(corelens_collect::scrub::scrub(&text))
}

/// Every device's newest configuration, from its backups and from the
/// collection runs, against the baselines its group has. `devices` is what
/// the diagram says of each drawn device, keyed by its name as drawn and by
/// each of its addresses.
#[tauri::command(async)]
pub fn judge_baselines(
    state: State<'_, AppState>,
    devices: HashMap<String, DeviceKeys>,
    project_id: String,
) -> CmdResult<Vec<Verdict>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let (baselines, mut configs) = {
        let conn = state.db.lock().map_err(db_err)?;
        let baselines = list(&conn, &project_id).map_err(db_err)?;
        if baselines.is_empty() {
            return Ok(Vec::new());
        }
        (
            baselines,
            collected_configs(&conn, &project_id).map_err(db_err)?,
        )
    };
    // No backup folder chosen is not a failure here: the collection runs
    // may still have configurations to judge.
    if let Ok(root) = crate::discovery::backup_root(&state, &project_id) {
        configs.extend(backed_up_configs(&root));
    }
    Ok(judge_all(&baselines, &configs, &devices))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str, kind: GroupKind, value: &str, text: &str) -> BaselineInput {
        BaselineInput {
            id: String::new(),
            name: name.into(),
            group_kind: kind,
            group_value: value.into(),
            ignore: vec![],
            text: text.into(),
        }
    }

    // Made up for the tests; every secret is an obviously fake string.
    const GOLDEN: &str = "hostname {{host}}\nenable secret 9 not-a-real-secret\nsnmp-server community not-a-real-community RO\nntp server 192.0.2.123\n";

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        c
    }

    #[test]
    fn a_baseline_is_kept_scrubbed_of_its_secrets() {
        let b = prepare(input("Access", GroupKind::Role, " access ", GOLDEN), 1).unwrap();
        assert!(!b.text.contains("not-a-real-secret"), "{}", b.text);
        assert!(!b.text.contains("not-a-real-community"), "{}", b.text);
        assert!(b.text.contains("ntp server 192.0.2.123"));
        assert_eq!(b.group_value, "access");
        assert!(b.id.starts_with("baseline-"));
        let c = db();
        save(&c, "p1", &b).unwrap();
        let kept = list(&c, "p1").unwrap();
        assert_eq!(kept, std::slice::from_ref(&b));
        let raw: String = c
            .query_row("SELECT body FROM config_baselines", [], |r| r.get(0))
            .unwrap();
        assert!(!raw.contains("not-a-real"), "{raw}");
        assert!(list(&c, "p2").unwrap().is_empty());
    }

    #[test]
    fn what_cannot_be_a_baseline_is_refused() {
        assert!(prepare(input(" ", GroupKind::All, "", GOLDEN), 1).is_err());
        assert!(prepare(input("Sites", GroupKind::Site, " ", GOLDEN), 1).is_err());
        assert!(prepare(input("Empty", GroupKind::All, "", "\n \n"), 1).is_err());
        let mut bad = input("Bad", GroupKind::All, "", GOLDEN);
        bad.ignore = vec!["(open".into()];
        assert!(prepare(bad, 1).unwrap_err().contains("`(open`"));
        // Every device: no value is kept for it.
        let all = prepare(input("All", GroupKind::All, "ignored", GOLDEN), 1).unwrap();
        assert_eq!(all.group_value, "");
    }

    #[test]
    fn another_projects_baseline_is_not_overwritten_and_deleting_a_project_takes_its_own() {
        let c = db();
        let mut b = prepare(input("Access", GroupKind::All, "", GOLDEN), 1).unwrap();
        save(&c, "p1", &b).unwrap();
        b.name = "Taken".into();
        assert!(save(&c, "p2", &b).is_err());
        assert_eq!(list(&c, "p1").unwrap()[0].name, "Access");
        // Edited in its own project, it is kept under the same id.
        save(&c, "p1", &b).unwrap();
        assert_eq!(list(&c, "p1").unwrap().len(), 1);
        assert_eq!(list(&c, "p1").unwrap()[0].name, "Taken");
        forget(&c, "p1").unwrap();
        assert!(list(&c, "p1").unwrap().is_empty());
    }

    fn config(source: Source, device: &str, address: &str, text: &str) -> Config {
        Config {
            source,
            device: device.into(),
            address: Some(address.into()),
            folder: None,
            file: None,
            taken: String::new(),
            text: text.into(),
        }
    }

    #[test]
    fn each_device_is_judged_against_its_groups_baselines_only() {
        let access = prepare(input("Access", GroupKind::Role, "access", GOLDEN), 1).unwrap();
        let every = prepare(
            input(
                "Every device",
                GroupKind::All,
                "",
                "ntp server 192.0.2.123\n",
            ),
            1,
        )
        .unwrap();
        let mut drawn = HashMap::new();
        drawn.insert(
            "EXAMPLE-SW-A".to_string(),
            DeviceKeys {
                role: "Access".into(),
                ..DeviceKeys::default()
            },
        );
        drawn.insert(
            "192.0.2.12".to_string(),
            DeviceKeys {
                role: "Core".into(),
                ..DeviceKeys::default()
            },
        );
        // A different secret on the device is not a difference: both
        // sides are scrubbed.
        let a = "hostname EXAMPLE-SW-A\nenable secret 9 another-fake-secret\nsnmp-server community another-fake-community RO\nntp server 192.0.2.123\n";
        let b = "hostname EXAMPLE-SW-B\nntp server 192.0.2.124\n";
        let v = judge_all(
            &[access, every],
            &[
                config(Source::Backup, "EXAMPLE-SW-A", "192.0.2.11", a),
                config(Source::Collection, "EXAMPLE-SW-B", "192.0.2.12", b),
            ],
            &drawn,
        );
        let seen: Vec<(&str, &str, usize, usize)> = v
            .iter()
            .map(|v| {
                (
                    v.device.as_str(),
                    v.baseline_name.as_str(),
                    v.judged.missing_count,
                    v.judged.extra_count,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("EXAMPLE-SW-A", "Access", 0, 0),
                ("EXAMPLE-SW-A", "Every device", 0, 3),
                ("EXAMPLE-SW-B", "Every device", 1, 2),
            ]
        );
        let text = serde_json::to_string(&v).unwrap();
        assert!(
            !text.contains("fake-secret") && !text.contains("fake-community"),
            "{text}"
        );
        assert!(text.contains("\"missingCount\""), "{text}");
    }

    /// One device, unchanged: its backup made the golden configuration, and
    /// the same text as its collection run kept it, now and as earlier
    /// versions did. Neither differs, and each says what was not compared.
    #[test]
    fn an_unchanged_device_shows_no_drift_from_a_backup_or_a_collection() {
        let text = "version 17.9\nservice timestamps log datetime msec\nservice password-encryption\nhostname EXAMPLE-SW-A\nenable secret 9 not-a-real-secret\nusername ops privilege 15 secret 9 not-a-real-hash\nsnmp-server community not-a-real-community RO 10\nrouter bgp 65000\n neighbor 192.0.2.2 password 7 not-a-real-key\n neighbor 192.0.2.2 send-community both\nend\n";
        let golden = prepare(input("A", GroupKind::Device, "EXAMPLE-SW-A", text), 1).unwrap();
        let scrubbed = corelens_collect::scrub::scrub(text);
        let configs = [
            config(Source::Backup, "EXAMPLE-SW-A", "192.0.2.11", text),
            config(
                Source::Collection,
                "EXAMPLE-SW-A",
                "192.0.2.11",
                &corelens_discover::support::redact_scrubbed(&scrubbed, &[]),
            ),
            config(
                Source::Collection,
                "EXAMPLE-SW-A",
                "192.0.2.11",
                &corelens_discover::support::redact(&scrubbed, &[]),
            ),
        ];
        let v = judge_all(&[golden], &configs, &HashMap::new());
        assert_eq!(v.len(), 3);
        for v in &v {
            assert_eq!(
                (v.judged.missing_count, v.judged.extra_count),
                (0, 0),
                "{v:?}"
            );
            assert!(v.judged.secrets >= 4, "{v:?}");
        }
    }

    #[test]
    fn the_newest_kept_collection_configuration_of_each_device_is_judged() {
        use crate::collection_db as cdb;
        let c = db();
        let log = |seq: i64, feeds: &[&str], raw: Option<&str>| cdb::LogEntry {
            device_id: "dev-192-0-2-11".into(),
            seq,
            step_id: "show_running_config".into(),
            cmd: "show running-config".into(),
            kind: "show".into(),
            context_kind: None,
            context_name: None,
            gate: "always".into(),
            parser: "raw".into(),
            feeds: feeds.iter().map(|s| s.to_string()).collect(),
            status: "ok".into(),
            duration_ms: 1,
            rows: 0,
            raw_ref: raw.map(str::to_string),
            error: None,
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: None,
        };
        for (run, text) in [
            ("run-old", "hostname EXAMPLE-SW-A\nntp server 192.0.2.9\n"),
            ("run-new", "hostname EXAMPLE-SW-A\nntp server 192.0.2.123\n"),
        ] {
            cdb::open_run(&c, run, "p1", "192.0.2.11", false, None, "live").unwrap();
            cdb::write_device(
                &c,
                run,
                "dev-192-0-2-11",
                "192.0.2.11",
                Some("cisco_ios"),
                None,
                &[],
                "",
                "",
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            cdb::write_log(
                &c,
                run,
                "dev-192-0-2-11",
                1,
                &log(1, &["raw_config"], Some("r1")),
            )
            .unwrap();
            // A show command's reply is not a configuration.
            cdb::write_log(
                &c,
                run,
                "dev-192-0-2-11",
                2,
                &log(2, &["interface"], Some("r2")),
            )
            .unwrap();
            cdb::write_raw(&c, run, "r1", text).unwrap();
            cdb::write_raw(&c, run, "r2", "Interface  Status\n").unwrap();
            // Written in order, a millisecond apart at least.
            c.execute(
                "UPDATE command_log SET collected_at = ?1 WHERE run_id = ?2",
                params![if run == "run-new" { 2_000 } else { 1_000 }, run],
            )
            .unwrap();
        }
        // Another project's run is never read.
        cdb::open_run(&c, "run-other", "p2", "192.0.2.11", false, None, "live").unwrap();
        let got = collected_configs(&c, "p1").unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].address.as_deref(), Some("192.0.2.11"));
        assert_eq!(got[0].source, Source::Collection);
        assert!(got[0].text.contains("192.0.2.123"), "{}", got[0].text);
        assert_eq!(got[0].taken, "2000");
        assert!(collected_configs(&c, "p2").unwrap().is_empty());
    }
}
