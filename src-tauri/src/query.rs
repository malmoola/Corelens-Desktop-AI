//! Questions asked of the open project's collection runs, in the window
//! (`query_run`) and by an assistant (`ask_network`).
//!
//! The questions are `corelens_query`'s: closed, with typed arguments,
//! answered from what a run already collected. Nothing here asks a device.
//! Every fact names the rows it rests on by device, command, command log
//! line, time and evidence handle (`cite`), every table a device in scope
//! holds nothing of says why, and a device or VLAN the run does not hold is
//! refused with what it could be.
//!
//! Secrets: every string a device supplied is gated on its own before the
//! answer is assembled, since the keyword rules look at the start of a line
//! and a value inside JSON is never there; one that still looks like a
//! secret is replaced by a word saying so. An assistant's answer passes the
//! final gate as well.

use corelens_diagnose::report::counted;
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::State;

use corelens_diagnose::model::TopoLink;
use corelens_query::cite::Coverage;
use corelens_query::{Answer, Query};

use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::mcp::redact::{self, Secrets};

/// A run that collected something and is not still running: one a
/// question can be asked of.
pub(crate) fn answerable(r: &cdb::RunSummary) -> bool {
    !r.plan_only && r.devices > 0 && r.status != "running"
}

/// The run of `project` named, or its newest one a question can be asked
/// of; why not where there is none.
fn run_of(
    conn: &Connection,
    project: &str,
    named: Option<&str>,
) -> Result<cdb::RunSummary, String> {
    let runs = cdb::list_runs(conn, project).map_err(|e| e.to_string())?;
    match named.map(str::trim).filter(|r| !r.is_empty()) {
        Some(id) => {
            let r = runs.into_iter().find(|r| r.id == id).ok_or_else(|| format!("{id} is not a collection run of the open project."))?;
            if !answerable(&r) {
                return Err(format!("{id} cannot be asked: it {}.", if r.status == "running" { "is still running" } else if r.plan_only { "only planned its commands" } else { "reached no device" }));
            }
            Ok(r)
        }
        None => runs.into_iter().find(answerable).ok_or_else(|| "The open project has no collection run to ask. The engineer collects first (Discover → Collect).".to_string()),
    }
}

/// The run's cables, between devices by name: what a question compares
/// the two ends of. The way out is none of them; its far end is a
/// provider's address, with no port and nothing collected to compare.
fn links_of(conn: &Connection, run: &str) -> Result<Vec<TopoLink>, String> {
    let mut st = conn.prepare("SELECT a_dev, COALESCE(a_if, ''), b_dev, COALESCE(b_if, '') FROM d_link WHERE run_id = ?1 AND kind != ?2 ORDER BY a_dev, a_if, b_dev, b_if").map_err(|e| e.to_string())?;
    let rows = st
        .query_map(params![run, crate::cite::WAY_OUT_KIND], |r| {
            Ok(TopoLink {
                a: r.get(0)?,
                a_port: r.get(1)?,
                b: r.get(2)?,
                b_port: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

fn clean(s: &mut String, secrets: &Secrets) {
    if !s.is_empty() {
        *s = redact::gate(s, secrets).unwrap_or_else(|_| "withheld".into());
    }
}

fn clean_coverage(c: &mut Coverage, secrets: &Secrets) {
    match c {
        Coverage::RanEmpty { command, .. } => clean(command, secrets),
        Coverage::Failed { command, error, .. } => {
            clean(command, secrets);
            if let Some(e) = error.as_mut() {
                clean(e, secrets);
            }
        }
        Coverage::NotRun {
            command, reason, ..
        } => {
            for s in [command.as_mut(), reason.as_mut()].into_iter().flatten() {
                clean(s, secrets);
            }
        }
        Coverage::Collected { .. } | Coverage::NotPlanned => {}
    }
}

/// Every string of the answer through the gate on its own.
fn cleaned(mut a: Answer, secrets: &Secrets) -> Answer {
    for f in &mut a.facts {
        clean(&mut f.device, secrets);
        clean(&mut f.says, secrets);
        for v in f.fields.values_mut() {
            clean(v, secrets);
        }
        for c in &mut f.cites {
            if let Some(cmd) = c.command.as_mut() {
                clean(cmd, secrets);
            }
        }
    }
    for g in &mut a.coverage {
        clean(&mut g.device, secrets);
        clean(&mut g.says, secrets);
        clean_coverage(&mut g.coverage, secrets);
    }
    for n in &mut a.notes {
        clean(n, secrets);
    }
    a
}

/// `query` with `args` asked of `project`'s run `run` (its newest when
/// none is named), made safe.
pub fn answer(
    conn: &Connection,
    project: &str,
    run: Option<&str>,
    query: &str,
    args: &Value,
    catalogs: &[corelens_catalog::Catalog],
    secrets: &Secrets,
) -> Result<Answer, String> {
    answer_with(conn, project, run, query, args, catalogs, secrets, false)
}

/// [`answer`], with every fact when `whole`: for the tool, which hands a
/// long answer over in parts.
#[allow(clippy::too_many_arguments)]
fn answer_with(
    conn: &Connection,
    project: &str,
    run: Option<&str>,
    query: &str,
    args: &Value,
    catalogs: &[corelens_catalog::Catalog],
    secrets: &Secrets,
    whole: bool,
) -> Result<Answer, String> {
    let q = Query::parse(query, args)?;
    let r = run_of(conn, project, run)?;
    let devices = cdb::query_input(conn, &r.id).map_err(|e| e.to_string())?;
    let links = links_of(conn, &r.id)?;
    let summaries = cdb::list_devices(conn, &r.id).map_err(|e| e.to_string())?;
    let logs: std::collections::BTreeMap<String, Vec<cdb::LogEntry>> = summaries
        .iter()
        .map(|d| {
            Ok((
                d.device_id.clone(),
                cdb::list_log(conn, &r.id, Some(&d.device_id))?,
            ))
        })
        .collect::<rusqlite::Result<_>>()
        .map_err(|e| e.to_string())?;
    let coverage = |device: &str, table: &str| {
        let dev = summaries.iter().find(|d| d.device_id == device);
        let log = logs.get(device).map(Vec::as_slice).unwrap_or(&[]);
        crate::cite::coverage_of(&r.source, r.started_ms, 0, log, dev, table, catalogs)
            .unwrap_or(Coverage::NotPlanned)
    };
    let run = corelens_query::Run {
        id: &r.id,
        source: &r.source,
        started_ms: r.started_ms,
        devices: &devices,
        links: &links,
        coverage: &coverage,
    };
    if whole {
        corelens_query::ask_all(&run, &q)
    } else {
        corelens_query::ask(&run, &q)
    }
    .map(|a| cleaned(a, secrets))
}

/// A question asked from the window, of one of the open project's runs
/// (its newest when none is named).
#[tauri::command(async)]
pub fn query_run(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    run_id: Option<String>,
    query: String,
    args: Option<Value>,
) -> Result<Answer, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    let catalogs = crate::asbuilt::catalogs(Some(&app))?;
    // The vault before the database, as everywhere else.
    let secrets = crate::mcp::vault_secrets(&state);
    crate::db::reading(&state.db, |conn| {
        answer(
            conn,
            &project_id,
            run_id.as_deref(),
            &query,
            &args.unwrap_or(Value::Null),
            &catalogs,
            &secrets,
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskArgs {
    query: String,
    #[serde(default)]
    args: Option<Value>,
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    part: Option<usize>,
}

/// The `ask_network` tool: `list`, or one of the questions over the open
/// project's newest collection run (or `run`).
pub(crate) fn ask_tool(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    project: &str,
    arguments: &Value,
) -> Result<String, String> {
    let a: AskArgs = serde_json::from_value(arguments.clone()).map_err(|e| {
        format!("ask_network takes query, and args and run where the query needs them ({e}).")
    })?;
    if a.query.trim() == "list" {
        if a.args
            .as_ref()
            .is_some_and(|v| !v.is_null() && v.as_object().is_none_or(|m| !m.is_empty()))
            || a.run.is_some()
        {
            return Err("ask_network: list takes no args and no run.".into());
        }
        return serde_json::to_string(&json!({ "queries": corelens_query::queries::list() }))
            .map_err(|e| e.to_string());
    }
    let catalogs = crate::asbuilt::catalogs(app)?;
    let secrets = crate::mcp::vault_secrets(state);
    let answer = crate::db::reading(&state.db, |conn| {
        answer_with(
            conn,
            project,
            a.run.as_deref(),
            &a.query,
            &a.args.unwrap_or(Value::Null),
            &catalogs,
            &secrets,
            true,
        )
    })?;
    paged(answer, ANSWER_CHARS, a.part.unwrap_or(1))
}

/// The most one part of an assistant's answer holds: whole JSON, under
/// what the application's own chat hands its model at a time and under
/// the tool result's cap.
const ANSWER_CHARS: usize = crate::mcp::tools::PART_CHARS;

/// Part `part` (from 1) of `a` as JSON of about `budget` characters. Every
/// fact is in exactly one part, in order; an answer that is one part says
/// nothing of parts. What the run does not cover and the notes are given
/// with the first part.
fn paged(mut a: Answer, budget: usize, part: usize) -> Result<String, String> {
    let facts = std::mem::take(&mut a.facts);
    let text = |a: &Answer| serde_json::to_string(a).map_err(|e| e.to_string());
    // What a part weighs before its facts, with room for the line that
    // says which part it is.
    let base = text(&a)?.len() + 160;
    let room = budget.saturating_sub(base).max(budget / 4);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let (mut from, mut held) = (0usize, 0usize);
    for (i, f) in facts.iter().enumerate() {
        let len = serde_json::to_string(f).map_err(|e| e.to_string())?.len() + 1;
        if held + len > room && i > from {
            runs.push((from, i));
            from = i;
            held = 0;
        }
        held += len;
    }
    if from < facts.len() || runs.is_empty() {
        runs.push((from, facts.len()));
    }
    let n = runs.len();
    let part = part.max(1);
    let Some(&(from, to)) = runs.get(part - 1) else {
        return Err(format!(
            "ask_network: this answer has {}; part {part} is past the end.",
            counted(n, "part", "parts")
        ));
    };
    a.facts = facts[from..to].to_vec();
    a.shown = a.facts.len();
    if n > 1 {
        a.more = Some(if part < n {
            format!("part {part} of {n}: pass part: {} for the next, or narrow the question (a device, a state, a VLAN or a longer prefix).", part + 1)
        } else {
            format!("part {n} of {n}: the end.")
        });
        if part > 1 {
            a.coverage.clear();
            a.notes = vec!["What the run does not cover and the notes are in part 1.".to_string()];
        }
    }
    text(&a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_collect::run::{DeviceRun, RunOptions};
    use std::path::PathBuf;
    use std::sync::Arc;

    fn campus(scenario: Option<&str>) -> Vec<DeviceRun> {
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
                    1_767_225_600_000 + i as u64 * 1000,
                )
            })
            .collect()
    }

    /// The window's state with a run of the campus (with VLAN 30 taken off
    /// DIST-1's port-channel to ACC-3) in project p1.
    fn with_run() -> (AppState, String) {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let run = {
            let conn = state.db.lock().unwrap();
            crate::collection::write_offline_run(
                &conn,
                "p1",
                &campus(Some("vlan-missing-on-trunk")),
            )
            .unwrap()
        };
        (state, run)
    }

    fn chat() -> crate::mcp::Source {
        crate::mcp::Source::Chat {
            provider: "ollama".into(),
            model: "m".into(),
        }
    }

    fn call(state: &AppState, source: crate::mcp::Source, args: Value) -> corelens_mcp::Outcome {
        let emit = |_: &crate::mcp::Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let host = crate::mcp::Host {
            state,
            templates: None,
            ssh_port: 22,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source,
            app: None,
        };
        tauri::async_runtime::block_on(crate::mcp::execute(&host, "ask_network", args))
    }

    fn json_of(out: &corelens_mcp::Outcome) -> Value {
        assert!(!out.is_error, "{}", out.text);
        serde_json::from_str(&out.text).unwrap_or_else(|e| panic!("{e}: {}", out.text))
    }

    /// The links a question is asked of are cables, each with a device
    /// at both ends to compare. The way out has a provider's address at
    /// its far end and is none of them.
    #[test]
    fn the_way_out_is_not_among_the_cables_a_question_is_asked_of() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        cdb::open_run(&c, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        for (far, far_port, kind) in [
            ("SW-B", Some("Gi1/0/2"), "cdp"),
            ("203.0.113.1", None, "default_route"),
        ] {
            c.execute(
                "INSERT INTO d_link (run_id, a_dev, a_if, b_dev, b_if, kind, confidence, both_directions) VALUES ('col-1', 'SW-A', 'Gi1/0/1', ?1, ?2, ?3, 1.0, 0)",
                params![far, far_port, kind],
            )
            .unwrap();
        }
        let links = links_of(&c, "col-1").unwrap();
        assert_eq!(links.len(), 1, "{}", links.len());
        assert_eq!(
            (
                links[0].a.as_str(),
                links[0].b.as_str(),
                links[0].b_port.as_str()
            ),
            ("SW-A", "SW-B", "Gi1/0/2")
        );
    }

    /// Asked through the chat, a host's MAC is answered with the rows of
    /// the run it rests on, and each row's handle resolves to the same
    /// device, command and time.
    #[test]
    fn the_chat_gets_cited_rows_whose_handles_resolve() {
        let (state, run) = with_run();
        let a = json_of(&call(
            &state,
            chat(),
            json!({ "query": "locate", "args": { "what": "0210.0101.0001" } }),
        ));
        assert_eq!(a["run"], run.as_str());
        let facts = a["facts"].as_array().unwrap();
        let first = &facts[0];
        assert_eq!(
            (
                first["device"].as_str(),
                first["fields"]["port"].as_str(),
                first["likeliest"].as_bool()
            ),
            (Some("ACC-1"), Some("Gi1/0/1"), Some(true)),
            "{a}"
        );
        let conn = state.db.lock().unwrap();
        for f in facts {
            let cites = f["cites"].as_array().unwrap();
            assert!(!cites.is_empty(), "{f}");
            for c in cites {
                let handle = c["handle"].as_str().unwrap();
                match crate::cite::resolve(&conn, "p1", handle).unwrap() {
                    crate::cite::Resolved::Found { cite, .. } => {
                        assert_eq!(
                            (
                                cite.device.as_str(),
                                cite.command.as_deref(),
                                cite.at,
                                cite.table.as_str()
                            ),
                            (
                                c["device"].as_str().unwrap(),
                                c["command"].as_str(),
                                c["at"].as_i64(),
                                c["table"].as_str().unwrap()
                            ),
                            "{c}"
                        );
                        assert!(
                            cite.command
                                .as_deref()
                                .is_some_and(|cmd| cmd.starts_with("show "))
                                && cite.at.is_some(),
                            "{cite:?}"
                        );
                    }
                    other => panic!("{handle}: {other:?}"),
                }
            }
        }
        // The trunk missing VLAN 30, from both ends.
        drop(conn);
        let a = json_of(&call(
            &state,
            chat(),
            json!({ "query": "trunk_vlan_not_on_far_side", "args": { "vlan": 30 } }),
        ));
        let facts = a["facts"].as_array().unwrap();
        assert!(
            facts.iter().any(|f| f["device"] == "DIST-1"
                && f["fields"]["port"]
                    .as_str()
                    .is_some_and(|p| corelens_diagnose::analyses::canon_port(p) == "po13")
                && f["fields"]["peer"] == "ACC-3"),
            "{a}"
        );
        assert!(facts.iter().all(|f| f["device"] == "DIST-1"), "{a}");
    }

    /// A long answer is read to its end in parts: every fact in exactly
    /// one part, each part whole JSON that says which it is.
    #[test]
    fn a_long_answer_is_read_in_parts_with_every_fact_once() {
        let (state, _run) = with_run();
        let ask = |part: Option<usize>| {
            let mut args = json!({ "query": "interfaces" });
            if let Some(p) = part {
                args["part"] = json!(p);
            }
            call(&state, chat(), args)
        };
        let first = json_of(&ask(None));
        let total = first["total"].as_u64().unwrap() as usize;
        let n: usize = first["more"]
            .as_str()
            .and_then(|m| m.strip_prefix("part 1 of "))
            .and_then(|m| m.split(':').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("the first part says how many there are: {}", first["more"]));
        assert!(n > 1, "the campus has more interfaces than one part holds");
        assert!(first["more"]
            .as_str()
            .unwrap()
            .contains("pass part: 2 for the next"));
        let mut seen: Vec<String> = Vec::new();
        for part in 1..=n {
            let out = ask(Some(part));
            assert!(
                out.text.len() <= crate::mcp::tools::PART_CHARS * 2,
                "part {part} is {} long",
                out.text.len()
            );
            let a = json_of(&out);
            assert_eq!(a["total"].as_u64().unwrap() as usize, total);
            let facts = a["facts"].as_array().unwrap();
            assert_eq!(a["shown"].as_u64().unwrap() as usize, facts.len());
            assert!(!facts.is_empty(), "part {part} holds facts");
            let more = a["more"].as_str().unwrap();
            if part < n {
                assert!(
                    more.starts_with(&format!("part {part} of {n}: pass part: {}", part + 1)),
                    "{more}"
                );
            } else {
                assert_eq!(more, format!("part {n} of {n}: the end."));
            }
            seen.extend(facts.iter().map(Value::to_string));
        }
        assert_eq!(seen.len(), total, "every fact is in a part");
        let mut once = seen.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), total, "and in one part only");
        let past = ask(Some(n + 1));
        assert!(
            past.is_error && past.text.contains("past the end"),
            "{}",
            past.text
        );
        // An answer that fits is one part and says nothing of parts.
        let small = json_of(&call(&state, chat(), json!({ "query": "devices" })));
        assert!(small["more"].is_null(), "{}", small["more"]);
        assert_eq!(small["shown"], small["total"]);
    }

    /// A keyword secret no vault holds and a vault secret, planted in what
    /// the run collected, are removed; the facts around them stay.
    #[test]
    fn a_planted_secret_is_removed() {
        let (state, run) = with_run();
        {
            let conn = state.db.lock().unwrap();
            let acc1 = "(SELECT device_id FROM collection_devices WHERE run_id = ?1 AND prompt = 'ACC-1#')";
            let n = conn.execute(&format!("UPDATE d_interface SET descr = 'snmp-server community fixture-kw-0001 RO' WHERE run_id = ?1 AND device_id = {acc1} AND name IN ('Gi1/0/1', 'GigabitEthernet1/0/1')"), params![run]).unwrap();
            assert!(n >= 1);
            let n = conn.execute(&format!("UPDATE d_interface SET descr = ?2 WHERE run_id = ?1 AND device_id = {acc1} AND name IN ('Gi1/0/2', 'GigabitEthernet1/0/2')"), params![run, format!("desk {}", crate::mcp::fake_device::PASSWORD)]).unwrap();
            assert!(n >= 1);
        }
        let out = call(
            &state,
            chat(),
            json!({ "query": "interfaces", "args": { "on": "ACC-1" } }),
        );
        let a = json_of(&out);
        // More than fits: the first ports are kept and the answer is whole JSON.
        assert!(
            a["shown"].as_u64() < a["total"].as_u64()
                && a["more"].as_str().is_some_and(|m| m.contains("narrow")),
            "{}",
            a["more"]
        );
        for gone in ["fixture-kw-0001", crate::mcp::fake_device::PASSWORD] {
            assert!(!out.text.contains(gone), "{gone} survived: {}", out.text);
        }
        // The ports are still there, each with what was left of its description.
        for port in ["gi1/0/1", "gi1/0/2"] {
            let f = a["facts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| {
                    f["fields"]["port"]
                        .as_str()
                        .is_some_and(|p| corelens_diagnose::analyses::canon_port(p) == port)
                })
                .unwrap_or_else(|| panic!("{port}: {a}"));
            assert!(
                f["fields"]["description"]
                    .as_str()
                    .is_some_and(|d| !d.is_empty()),
                "{f}"
            );
        }
    }

    /// A device the run does not hold is refused with the devices it does,
    /// and so is a VLAN.
    #[test]
    fn an_invented_device_is_refused_with_the_real_names() {
        let (state, run) = with_run();
        let out = call(
            &state,
            chat(),
            json!({ "query": "neighbors_of", "args": { "name": "DIST-7" } }),
        );
        assert!(out.is_error, "{}", out.text);
        assert!(out.text.starts_with(&format!("neighbors_of: \"DIST-7\" is not a device of run {run}. It could be: DIST-1, DIST-2")), "{}", out.text);
        for real in ["CORE-1", "ACC-3"] {
            assert!(out.text.contains(real), "{}", out.text);
        }
        let out = call(
            &state,
            chat(),
            json!({ "query": "ports_in_vlan", "args": { "vlan": 77 } }),
        );
        assert!(
            out.is_error
                && out.text.contains("VLAN 77 is in no VLAN table")
                && out.text.contains("99"),
            "{}",
            out.text
        );
        // Not a question it has: no SQL, no free text.
        let out = call(&state, chat(), json!({ "query": "SELECT * FROM d_arp" }));
        assert!(
            out.is_error && out.text.contains("There is no query called"),
            "{}",
            out.text
        );
        let out = call(
            &state,
            chat(),
            json!({ "query": "locate", "args": { "what": "x" }, "sql": "1" }),
        );
        assert!(out.is_error, "{}", out.text);
    }

    /// `list` gives every question with its typed arguments.
    #[test]
    fn list_gives_the_questions_and_their_arguments() {
        let (state, _) = with_run();
        let a = json_of(&call(
            &state,
            crate::mcp::Source::Mcp { client: None },
            json!({ "query": "list" }),
        ));
        let names: Vec<&str> = a["queries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| q["query"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            corelens_query::QUERIES
                .iter()
                .map(|q| q.name)
                .collect::<Vec<_>>()
        );
        assert!(a["queries"][0]["args"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["type"].is_string() && x["required"].is_boolean()));
        // The tool's own list of queries is the crate's.
        let schema = (corelens_mcp::tools::find("ask_network").unwrap().schema)();
        let offered: Vec<&str> = schema["properties"]["query"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(offered[0], "list");
        assert_eq!(&offered[1..], names.as_slice());
    }

    /// A table a device holds nothing of says why: asked and empty.
    #[test]
    fn an_empty_table_reads_as_asked_and_empty() {
        let (state, run) = with_run();
        {
            let conn = state.db.lock().unwrap();
            conn.execute("DELETE FROM d_mac_table WHERE run_id = ?1 AND device_id = (SELECT device_id FROM collection_devices WHERE run_id = ?1 AND prompt = 'CORE-2#')", params![run]).unwrap();
        }
        let a = json_of(&call(
            &state,
            chat(),
            json!({ "query": "locate", "args": { "what": "0210.0101.0001" } }),
        ));
        let gap = a["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["device"] == "CORE-2" && g["table"] == "mac_table")
            .unwrap_or_else(|| panic!("{a}"));
        assert_eq!(gap["coverage"]["state"], "ranEmpty", "{gap}");
        assert!(
            gap["says"]
                .as_str()
                .unwrap()
                .starts_with("none found by `show mac"),
            "{gap}"
        );
    }

    /// The tool reads only: it is no device tool, the read-only licence
    /// leaves it open, the chat is offered it as MCP is, and local only
    /// refuses it over the bridge as it does every tool.
    #[test]
    fn it_reads_only_and_is_held_like_every_tool() {
        let t = corelens_mcp::tools::find("ask_network").unwrap();
        assert!(!t.open_world && !t.changes && !t.records && !t.long_running);
        assert!(!crate::licence::DEVICE_TOOLS.contains(&"ask_network"));
        assert!(crate::ai::chat::tool_defs()
            .iter()
            .any(|d| d.name == "ask_network"));
        let (state, _) = with_run();
        assert!(crate::mcp::refusal(&state, "ask_network").is_none());
        crate::db::set_setting(&state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
        assert!(crate::mcp::refusal(&state, "ask_network").is_some_and(|o| o.is_error));
        let out = call(
            &state,
            crate::mcp::Source::Mcp { client: None },
            json!({ "query": "list" }),
        );
        assert!(out.is_error, "{}", out.text);
        // Nothing in this module can open a session or send a command.
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/query.rs"),
        )
        .unwrap();
        let body = &source[..source.find("#[cfg(test)]").unwrap()];
        for name in [
            "run_show",
            "ssh_send",
            "terminal::",
            "changes::",
            "diagnose::tool",
            "Shell",
            "rust_session",
            "CollectorSession",
        ] {
            assert!(!body.contains(name), "query.rs names {name}");
        }
    }

    /// A run of another project is refused by name.
    #[test]
    fn a_run_of_another_project_is_refused() {
        let (state, run) = with_run();
        let conn = state.db.lock().unwrap();
        let e = answer(
            &conn,
            "p2",
            Some(&run),
            "devices",
            &Value::Null,
            &[],
            &Secrets::default(),
        )
        .unwrap_err();
        assert_eq!(
            e,
            format!("{run} is not a collection run of the open project.")
        );
        let e = answer(
            &conn,
            "p2",
            None,
            "devices",
            &Value::Null,
            &[],
            &Secrets::default(),
        )
        .unwrap_err();
        assert!(
            e.starts_with("The open project has no collection run to ask."),
            "{e}"
        );
    }
}
