//! The guardrails every tool that reads Corelens's collection runs keeps,
//! held over all of them at once: `history`, `get_evidence`,
//! `write_report`, `ask_network`, `what_if` and `intents`.
//!
//! Each reads what Corelens already holds and asks no device; none can
//! change a device, wait on a person or reach the network; each is refused
//! over the bridge while local only is on and while the open project's
//! workspace keeps assistants out; none reaches a run, a handle or an
//! investigation of another project; what each returns cites the device,
//! command and time of its facts and carries no secret; a read stays open
//! while the application is read-only, and what offers something for the
//! document or asks a model is refused then; and the largest answer each
//! gives over the simulator fits a tool result or says how to narrow it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use corelens_collect::run::{DeviceRun, RunOptions};
use corelens_mcp::bridge::{self, Client, Endpoint};
use corelens_mcp::tools::{self as mcp_tools, MAX_RESULT_CHARS};
use corelens_mcp::{Backend, Outcome};
use rusqlite::params;
use serde_json::{json, Value};

use super::local_only_tests::{open, two_workspaces, Two};
use super::*;
use crate::workspace_settings::{self, LOCAL_ONLY, MCP_ALLOWED};

/// The tools that read the collection runs, in the order they were added
/// at the end of the list.
const READERS: &[&str] = &[
    "history",
    "get_evidence",
    "write_report",
    "ask_network",
    "what_if",
    "intents",
];

const T_BASE: u64 = 1_767_225_600_000;
const T_AFTER: u64 = 1_767_312_000_000;

/// A keyword secret no vault holds.
const KEYWORD_SECRET: &str = "fixture-kw-6801";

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

/// The ASA site's devices as a collection reads them, each with its own
/// platform's catalog.
fn site_asa(at: u64) -> Vec<DeviceRun> {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let net =
        corelens_sim::Network::load(repo.join("crates/corelens-sim/networks/site-asa")).unwrap();
    let catalogs = corelens_catalog::load_dir(&repo.join("resources/catalog")).unwrap();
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
            let os = if d.spec.platform == corelens_sim::platform::Platform::CiscoAsa {
                "cisco_asa"
            } else {
                "cisco_ios"
            };
            let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
            let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
            corelens_collect::reply::device_run_from_replies(
                catalog,
                &d.spec.address,
                &format!("{}#", d.spec.name),
                reply,
                &options,
                at + i as u64 * 1000,
            )
        })
        .collect()
}

/// The ASA's zones, each to the FortiGate port it becomes.
fn asa_map() -> Value {
    json!({ "outside": "port1", "inside": "port2", "dmz": "port3", "management": "mgmt" })
}

/// Two workspaces, A holding `p1` (open) and B holding `p2`, both letting
/// assistants in and neither local only. `p1` has the campus as built and,
/// a day later, with VLAN 30 gone from one end of DIST-1's Po13, where
/// DIST-1's interface descriptions hold a vault secret and a keyword
/// secret; it has two assertions saved and an approved investigation,
/// and, a day before the campus, a run of the ASA site for a migration.
/// `p2` has a run of its own and an investigation approved for it.
struct World {
    t: Two,
    base: String,
    after: String,
    other: String,
    asa: String,
}

fn world() -> World {
    let t = two_workspaces();
    let (base, after, other, asa) = {
        let conn = t.state.db.lock().unwrap();
        workspace_settings::set(&conn, &t.a, LOCAL_ONLY, None).unwrap();
        let asa = crate::collection::write_offline_run(&conn, "p1", &site_asa(T_BASE - 86_400_000))
            .unwrap();
        conn.execute(
            "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
            params![asa, (T_BASE - 86_400_000) as i64],
        )
        .unwrap();
        let base =
            crate::collection::write_offline_run(&conn, "p1", &campus(None, T_BASE)).unwrap();
        let after = crate::collection::write_offline_run(
            &conn,
            "p1",
            &campus(Some("vlan-missing-on-trunk"), T_AFTER),
        )
        .unwrap();
        let other =
            crate::collection::write_offline_run(&conn, "p2", &campus(None, T_BASE)).unwrap();
        for (run, at) in [(&base, T_BASE), (&after, T_AFTER), (&other, T_BASE)] {
            conn.execute(
                "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
                params![run, at as i64],
            )
            .unwrap();
        }
        conn.execute(
            "UPDATE d_interface SET descr = ?2 WHERE run_id = ?1 AND device_id = (SELECT device_id FROM collection_devices WHERE run_id = ?1 AND prompt = 'DIST-1#')",
            params![after, format!("snmp-server community {KEYWORD_SECRET} RO {}", super::fake_device::PASSWORD)],
        )
        .unwrap();
        let mut pkg = db::load_project(&conn, "p1").unwrap().unwrap();
        pkg.document["assertions"] = json!({ "version": 1, "assertions": [
            { "id": "a1", "kind": "trunk_ends_agree" },
            { "id": "a2", "kind": "fact", "table": "interface", "devices": ["DIST-1"], "where": [{ "column": "descr", "op": "contains", "value": "community" }], "count": { "op": "eq", "n": 0 } }
        ] });
        pkg.meta.updated_at = 1_767_400_000_000;
        db::upsert_project(&conn, &pkg).unwrap();
        let mut theirs = investigations::get(&conn, investigations::TEST_ID)
            .unwrap()
            .unwrap();
        theirs.id = "i-approved-p2".into();
        theirs.project_id = "p2".into();
        investigations::put(&conn, &theirs).unwrap();
        (base, after, other, asa)
    };
    World {
        t,
        base,
        after,
        other,
        asa,
    }
}

fn bridge_source() -> Source {
    Source::Mcp {
        client: Some("guardrail test".into()),
    }
}

fn chat_source() -> Source {
    Source::Chat {
        provider: "ollama".into(),
        model: "m".into(),
    }
}

/// One call, as the window runs it, with the fake switch's port to dial
/// and a count of the tools that started.
async fn call_on(
    state: &AppState,
    source: Source,
    ssh_port: u16,
    tool: &str,
    args: Value,
) -> (Outcome, usize) {
    let started = AtomicUsize::new(0);
    let emit = |a: &Activity| {
        if a.running {
            started.fetch_add(1, Ordering::SeqCst);
        }
    };
    static NO_CHANGE: fn(&changes::Change) = |_| {};
    let host = Host {
        state,
        templates: None,
        ssh_port,
        emit: &emit,
        changes: None,
        emit_change: &NO_CHANGE,
        source,
        app: None,
    };
    let out = execute(&host, tool, args).await;
    (out, started.load(Ordering::SeqCst))
}

async fn call(state: &AppState, tool: &str, args: Value) -> Outcome {
    call_on(state, bridge_source(), 9, tool, args).await.0
}

/// A call of every reader, with what it is asked in the world.
fn one_call_each(w: &World, handle: &str) -> Vec<(&'static str, Value)> {
    vec![
        (
            "history",
            json!({ "op": "what_changed", "since": w.base, "at": w.after }),
        ),
        ("get_evidence", json!({ "handle": handle })),
        ("write_report", json!({ "kind": "asbuilt", "run": w.after })),
        (
            "ask_network",
            json!({ "query": "interfaces", "args": { "on": "DIST-1" }, "run": w.after }),
        ),
        (
            "what_if",
            json!({ "op": "failure", "run_id": w.after, "down_devices": ["DIST-1"] }),
        ),
        ("intents", json!({ "op": "evaluate", "run": w.after })),
        // Each other kind of answer the same tools give.
        (
            "write_report",
            json!({ "kind": "incident", "investigation": investigations::TEST_ID }),
        ),
        (
            "write_report",
            json!({ "kind": "migration", "run": w.asa, "firewall": "FW-1", "to": "fortios", "map": asa_map() }),
        ),
        (
            "what_if",
            json!({ "op": "change", "run_id": w.after, "on": "DIST-1", "lines": ["interface Vlan30", "shutdown"] }),
        ),
    ]
}

fn answer(tool: &str, out: &Outcome) -> String {
    assert!(!out.is_error, "{tool}: {}", out.text);
    out.text.clone()
}

/// The first evidence handle in `text`.
fn first_handle(text: &str) -> String {
    let at = text
        .find("ev:")
        .unwrap_or_else(|| panic!("no handle in {text}"));
    text[at..]
        .chars()
        .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | ',' | ']' | ')' | '\\'))
        .collect()
}

/// A handle of DIST-1's interface rows in the run after.
async fn dist_handle(w: &World) -> String {
    let out = call(
        &w.t.state,
        "ask_network",
        json!({ "query": "interfaces", "args": { "on": "DIST-1" }, "run": w.after }),
    )
    .await;
    first_handle(&answer("ask_network", &out))
}

// ------------------------------------------------------------ the list

/// The readers are the tools at the end of the list, after the runbook's
/// record, so a tool added there is added here too. None changes a device,
/// reaches the network or waits on a person; only the report records, and
/// only into the project's own reports folder; none is a tool the
/// licence's device gate holds; the chat is offered every one, and the
/// terminal copilot every one but the report.
#[test]
fn every_reader_reads_reaches_nothing_and_is_offered_as_it_should_be() {
    let names: Vec<&str> = mcp_tools::TOOLS.iter().map(|t| t.name).collect();
    let after_record = &names[names.iter().position(|n| *n == "record_step").unwrap() + 1
        ..=names.iter().position(|n| *n == "intents").unwrap()];
    assert_eq!(
        after_record, READERS,
        "a tool appended to the list is held by these tests too"
    );
    // After the readers come the connected-devices and discovery tools,
    // each refused until the engineer allows it in Settings, then the
    // Meraki Dashboard tools and the FMC and ISE tools, each answered by
    // its own module.
    let mut after: Vec<&str> = vec![
        "list_connected_devices",
        "export_connected_devices",
        "propose_discovery",
        "get_discovery_status",
    ];
    after.extend(crate::mcp::meraki_tools::TOOLS);
    after.extend(crate::managers::TOOLS);
    // Last, the diagram: one tool that reads it and two that change it in
    // the window, each change one step the engineer can undo.
    after.push("get_diagram");
    after.extend(crate::mcp::diagram::TOOLS);
    assert_eq!(
        &names[names.iter().position(|n| *n == "intents").unwrap() + 1..],
        after.as_slice(),
        "a tool appended to the list is held by a test too"
    );
    let reads = mcp_tools::find("get_diagram").unwrap();
    assert!(
        !reads.open_world && !reads.changes && !reads.records && !reads.long_running,
        "get_diagram only reads"
    );
    assert!(crate::ai::copilot::offered(reads));
    for name in crate::mcp::diagram::TOOLS {
        let t = mcp_tools::find(name).unwrap();
        assert!(
            t.records && !t.open_world && !t.changes && !t.long_running,
            "{name} writes the project and touches no device"
        );
        assert!(
            !crate::licence::DEVICE_TOOLS.contains(name),
            "{name}: the licence refuses it in view only by what it does, an edit"
        );
        assert!(
            !crate::ai::copilot::offered(t),
            "{name} is not the terminal copilot's to call"
        );
    }
    // The Meraki, FMC and ISE tools reach the network the engineer saved a
    // login for, and change nothing: the one that runs a live tool waits for
    // the engineer's approval in the window.
    for name in crate::mcp::meraki_tools::TOOLS
        .iter()
        .chain(crate::managers::TOOLS)
    {
        let t = mcp_tools::find(name).unwrap();
        assert!(t.open_world && !t.changes && !t.records, "{name}");
        assert!(!READERS.contains(name), "{name}");
    }
    for name in READERS {
        let t = mcp_tools::find(name).unwrap();
        assert!(!t.changes && !t.open_world && !t.long_running, "{name}");
        assert_eq!(t.records, *name == "write_report", "{name}");
        assert!(!crate::licence::DEVICE_TOOLS.contains(name), "{name}");
        assert!(
            crate::ai::chat::tool_defs().iter().any(|d| d.name == *name),
            "the chat is offered {name}"
        );
        assert_eq!(
            crate::ai::copilot::tool_defs()
                .iter()
                .any(|d| d.name == *name),
            *name != "write_report",
            "the copilot and {name}"
        );
    }
    let listed = mcp_tools::list();
    for t in listed
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| READERS.contains(&t["name"].as_str().unwrap()))
    {
        let a = &t["annotations"];
        assert_eq!(a["destructiveHint"], false, "{}", t["name"]);
        assert_eq!(a["openWorldHint"], false, "{}", t["name"]);
        assert_eq!(
            a["readOnlyHint"],
            t["name"] != "write_report",
            "{}",
            t["name"]
        );
    }
    // The report takes no path and no file name: Corelens chooses both.
    let report = (mcp_tools::find("write_report").unwrap().schema)();
    let mut args: Vec<&str> = report["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    args.sort_unstable();
    assert_eq!(
        args,
        ["firewall", "investigation", "kind", "map", "run", "to"]
    );
}

/// What an external assistant is told names every reader, how to cite,
/// why a table may be empty, and that its answers are not checked.
#[test]
fn the_instructions_name_the_readers_the_cites_the_coverage_and_that_answers_are_not_checked() {
    for name in READERS {
        assert!(mcp_tools::INSTRUCTIONS.contains(name), "{name}");
    }
    for must in [
        "device, command and time",
        "evidence handle",
        "never write one no tool returned",
        "collected, ranEmpty, failed, notRun or notPlanned",
        "never a pass",
        "your answers are not checked",
    ] {
        assert!(mcp_tools::INSTRUCTIONS.contains(must), "{must}");
    }
}

/// The body of the function that begins at `head`, up to the next item.
fn body<'a>(source: &'a str, head: &str) -> &'a str {
    let from = source.find(head).unwrap_or_else(|| panic!("{head}"));
    let rest = &source[from..];
    let end = rest[1..].find("\n}\n").map(|e| e + 3).unwrap_or(rest.len());
    &rest[..end]
}

/// No reader's call goes the way of a show command, a diagnosis, a change
/// or the investigation gate of the tools that reach a device, in the one
/// place calls are routed; and the modules behind them name none of those,
/// nor a session's input.
#[test]
fn no_reader_is_routed_to_a_device_a_change_or_the_device_gate() {
    let routing = body(include_str!("mod.rs"), "pub(crate) async fn execute_in(");
    let expected = [
        ("history", "crate::timetravel::history_tool("),
        ("get_evidence", "crate::ai::grounding::evidence_tool("),
        ("write_report", "crate::asbuilt::report_tool("),
        ("ask_network", "crate::query::ask_tool("),
        ("what_if", "crate::whatif::what_if_tool("),
        ("intents", "crate::intent::intents_tool("),
    ];
    for (name, handler) in expected {
        let quoted = format!("\"{name}\"");
        let arms: Vec<&str> = routing.lines().filter(|l| l.contains(&quoted)).collect();
        assert_eq!(arms.len(), 1, "{name} is routed once: {arms:?}");
        let arm = arms[0];
        assert!(
            arm.trim_start()
                .starts_with(&format!("Some(p) if tool == {quoted} =>"))
                && arm.contains(handler),
            "{name}: {arm}"
        );
        for never in [
            "run_show",
            "diagnose::",
            "changes::",
            "needs_investigation",
            "investigated(",
            "spend(",
        ] {
            assert!(!arm.contains(never), "{name} is routed by way of {never}");
        }
    }
    for line in routing.lines().filter(|l| {
        [
            "run_show",
            "diagnose::tool",
            "changes::",
            "needs_investigation",
        ]
        .iter()
        .any(|n| l.contains(n))
    }) {
        for name in READERS {
            assert!(
                !line.contains(&format!("\"{name}\"")),
                "{name} on a device's way: {line}"
            );
        }
    }

    let modules = [
        ("timetravel.rs", include_str!("../timetravel.rs")),
        ("ai/grounding.rs", include_str!("../ai/grounding.rs")),
        ("cite.rs", include_str!("../cite.rs")),
        ("asbuilt.rs", include_str!("../asbuilt.rs")),
        ("query.rs", include_str!("../query.rs")),
        ("whatif.rs", include_str!("../whatif.rs")),
        ("intent.rs", include_str!("../intent.rs")),
        ("ai/copilot.rs", include_str!("../ai/copilot.rs")),
        // The kinds of report write_report hands to these.
        ("incident.rs", include_str!("../incident.rs")),
        ("migrate.rs", include_str!("../migrate.rs")),
    ];
    for (file, text) in modules {
        let shipped = &text[..text.find("#[cfg(test)]").unwrap_or(text.len())];
        // The what-if reads the run a proposal's impact is read from, and
        // models proposed lines with the change module's pure readers: the
        // platform's name, its verify catalog and the map from lines to the
        // objects they touch. Nothing else of the change module.
        let shipped = shipped
            .replace("crate::mcp::changes::{impact_source, objects, verify}", "")
            .replace("crate::mcp::changes::platform::Platform", "")
            .replace("crate::mcp::changes::impact_source", "")
            .replace("impact_source::", "")
            .replace("verify::catalog_of(", "")
            .replace("objects::map_lines(", "")
            .replace("objects::Mapped::", "")
            // The incident report reads the change records the ledger
            // keeps, and finds an assistant's show commands in the AI
            // audit record by the tool's name.
            .replace("crate::mcp::changes::record", "")
            .replace("\"run_show_command\"", "");
        // The keystroke command is spelled in two halves: the window's source
        // scan holds that no MCP module names it, this test included.
        for never in [
            "run_show",
            concat!("ssh", "_send"),
            "Instruction",
            "diagnose::tool",
            "changes::",
            "needs_investigation",
            "propose_config_change",
            "propose_save_config",
        ] {
            assert!(!shipped.contains(never), "{file} names {never}");
        }
    }
}

// ------------------------------------------------- answered, and how

/// Over the bridge, each reader answers about the open project: every
/// fact cites its device, command and time by an evidence handle, neither
/// secret DIST-1's descriptions hold comes back, and the report written
/// into the project holds neither either. A switch at the project's
/// address is asked nothing, no run is started, no audit row names an
/// address or a command, and no change is proposed.
#[tokio::test(flavor = "multi_thread")]
async fn each_reader_answers_cited_without_a_secret_and_asks_no_device() {
    let w = world();
    let fake = super::fake_device::FakeDevice::start().await;
    let state = &w.t.state;
    let runs = |s: &AppState| -> i64 {
        s.db.lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM collection_runs", [], |r| r.get(0))
            .unwrap()
    };
    let runs_before = runs(state);
    let handle = dist_handle(&w).await;
    for (tool, args) in one_call_each(&w, &handle) {
        let (out, _) = call_on(state, bridge_source(), fake.port, tool, args.clone()).await;
        let text = answer(tool, &out);
        for gone in [KEYWORD_SECRET, super::fake_device::PASSWORD] {
            assert!(!text.contains(gone), "{tool} gave back {gone}: {text}");
        }
        match tool {
            "write_report" => {
                let kind = args["kind"].as_str().unwrap();
                let path = text
                    .split(" to ")
                    .filter_map(|r| r.split(".md").next().filter(|p| p.contains("reports")))
                    .next()
                    .map(|p| format!("{p}.md"))
                    .unwrap_or_else(|| panic!("{kind}: {text}"));
                let report =
                    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
                assert!(
                    PathBuf::from(&path).starts_with(
                        crate::asbuilt::tests::scratch_projects()
                            .join("p1")
                            .join("reports")
                    ),
                    "{path}"
                );
                for gone in [KEYWORD_SECRET, super::fake_device::PASSWORD] {
                    assert!(!report.contains(gone), "the {kind} report holds {gone}");
                }
                match kind {
                    "asbuilt" => {
                        assert!(
                            text.contains("evidence handle")
                                && text.contains("No model wrote any of it"),
                            "{text}"
                        );
                        assert!(
                            report.contains("ev:") && report.contains("show "),
                            "the report cites its rows"
                        );
                    }
                    "incident" => assert!(
                        text.contains("cites the device, command and time")
                            && text.contains("No device was asked and no model wrote any of it"),
                        "{text}"
                    ),
                    _ => {
                        assert!(
                            text.contains("evidence handles") && text.contains("command and time"),
                            "{text}"
                        );
                        assert!(
                            report.contains("ev:") && report.contains("show "),
                            "the migration cites its rows: {report}"
                        );
                    }
                }
            }
            _ => {
                // A diff and a what-if cite each side of a fact by the
                // command its rows were read from, and say so; the rest
                // cite the rows themselves by their handles.
                let by_command = text.contains("\"citedTo\":\"command\"");
                assert!(
                    by_command || text.contains("ev:"),
                    "{tool} cites no handle: {text}"
                );
                // The evidence tool names the device by its id in the run.
                let device = if tool == "get_evidence" {
                    " · device dev-"
                } else {
                    "DIST-1"
                };
                assert!(
                    text.contains("show ") && text.contains(device),
                    "{tool} names no device and command: {text}"
                );
                assert!(
                    text.contains("imported"),
                    "{tool} does not say whose clock its times are: {text}"
                );
                assert!(
                    text.contains("\"at\":") || text.contains("UTC"),
                    "{tool} gives no time: {text}"
                );
            }
        }
    }
    // A handle a tool gave resolves to the same project's row.
    let opened = answer(
        "get_evidence",
        &call(state, "get_evidence", json!({ "handle": handle })).await,
    );
    assert!(
        opened.starts_with(&handle)
            && opened.contains("table interface")
            && opened.contains("Command: show "),
        "{opened}"
    );

    assert!(fake.asked_all().is_empty(), "{:?}", fake.asked_all());
    assert_eq!(runs(state), runs_before, "no run was started");
    let conn = state.db.lock().unwrap();
    for tool in READERS {
        let rows: Vec<(String, String, String)> = conn
            .prepare("SELECT address, command, outcome FROM mcp_audit WHERE tool = ?1")
            .unwrap()
            .query_map([tool], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(!rows.is_empty(), "{tool} was not written down");
        assert!(
            rows.iter()
                .all(|(a, c, o)| a.is_empty() && c.is_empty() && o == "ok"),
            "{tool}: {rows:?}"
        );
    }
    let changes: i64 = conn
        .query_row("SELECT COUNT(*) FROM config_changes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(changes, 0, "nothing was proposed");
}

/// With `p1` open, a run, a handle or an investigation of `p2` is refused
/// by every reader, and nothing of `p2`'s run is given; the same handle is
/// answered once `p2` is open.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_a_handle_or_an_investigation_of_another_project_is_refused() {
    let w = world();
    let state = &w.t.state;
    open(state, Some("p2"));
    let theirs = first_handle(&answer(
        "ask_network",
        &call(
            state,
            "ask_network",
            json!({ "query": "interfaces", "args": { "on": "DIST-1" } }),
        )
        .await,
    ));
    assert!(theirs.contains(&w.other), "{theirs}");
    open(state, Some("p1"));
    let asks = [
        (
            "history",
            json!({ "op": "diff", "before": w.other, "after": w.after }),
        ),
        (
            "history",
            json!({ "op": "diff", "before": w.base, "after": w.other }),
        ),
        (
            "history",
            json!({ "op": "what_changed", "since": w.other, "at": w.after }),
        ),
        (
            "history",
            json!({ "op": "what_changed", "since": w.base, "at": w.other }),
        ),
        ("get_evidence", json!({ "handle": theirs })),
        ("write_report", json!({ "kind": "asbuilt", "run": w.other })),
        ("ask_network", json!({ "query": "devices", "run": w.other })),
        (
            "what_if",
            json!({ "op": "failure", "run_id": w.other, "down_devices": ["DIST-1"] }),
        ),
        (
            "what_if",
            json!({ "op": "change", "run_id": w.other, "on": "DIST-1", "lines": ["interface Vlan30", "shutdown"] }),
        ),
        ("intents", json!({ "op": "evaluate", "run": w.other })),
        (
            "intents",
            json!({ "op": "draft", "investigation_id": "i-approved-p2", "assertion": { "kind": "no_half_duplex" } }),
        ),
        (
            "write_report",
            json!({ "kind": "incident", "investigation": "i-approved-p2" }),
        ),
        (
            "write_report",
            json!({ "kind": "migration", "run": w.other, "firewall": "FW-1", "to": "fortios", "map": asa_map() }),
        ),
    ];
    for (tool, args) in asks {
        let out = call(state, tool, args.clone()).await;
        assert!(out.is_error, "{tool} {args} reached p2: {}", out.text);
        assert!(
            !out.text.contains("ev:"),
            "{tool} {args} gave a fact: {}",
            out.text
        );
        // Refused for being another project's, not for anything else.
        if args["kind"].is_string() || args["op"] == "change" {
            assert!(
                out.text.contains("open project") || out.text.contains("the one that is open"),
                "{tool} {args}: {}",
                out.text
            );
        }
    }
    // No report of p2's was written into either project.
    for p in ["p1", "p2"] {
        let written: Vec<String> = std::fs::read_dir(crate::asbuilt::reports_dir(p))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !written
                .iter()
                .any(|f| f.contains("i-approved-p2") || f.contains(w.other.as_str())),
            "{p}: {written:?}"
        );
    }
    // No draft was kept for either project.
    assert!(
        crate::intent::drafts_of(state, "p1").is_empty()
            && crate::intent::drafts_of(state, "p2").is_empty(),
        "a draft was kept"
    );
    open(state, Some("p2"));
    let opened = call(state, "get_evidence", json!({ "handle": theirs })).await;
    assert!(
        !opened.is_error && opened.text.starts_with(&theirs),
        "{}",
        opened.text
    );
}

// ------------------------------------------------ local only, the switch

/// Every reader is refused over the bridge, before it starts, while the
/// open project's workspace is local only, and while that workspace does
/// not let assistants in; the proxy refuses each on its own while the
/// marker is there, without connecting, and writes the refusal down. The
/// chat (on Ollama on this computer) is still answered under local only.
#[tokio::test(flavor = "multi_thread")]
async fn local_only_and_the_workspace_s_switch_hold_every_reader() {
    let w = world();
    let state = &w.t.state;
    let handle = dist_handle(&w).await;
    let set = |key: &str, on: bool| {
        workspace_settings::set(&state.db.lock().unwrap(), &w.t.a, key, on.then_some("1")).unwrap()
    };

    set(LOCAL_ONLY, true);
    for (tool, args) in one_call_each(&w, &handle) {
        let (out, started) = call_on(state, bridge_source(), 9, tool, args.clone()).await;
        assert_eq!(out, Outcome::error(bridge::LOCAL_ONLY), "{tool}");
        assert_eq!(started, 0, "{tool} started under local only");
        let (out, _) = call_on(state, chat_source(), 9, tool, args).await;
        assert!(
            !out.is_error,
            "the chat's {tool} on this computer: {}",
            out.text
        );
    }
    set(LOCAL_ONLY, false);
    set(MCP_ALLOWED, false);
    for (tool, args) in one_call_each(&w, &handle) {
        let (out, started) = call_on(state, bridge_source(), 9, tool, args).await;
        assert_eq!(out, Outcome::error(bridge::NOT_ALLOWED), "{tool}");
        assert_eq!(
            started, 0,
            "{tool} started in a workspace that keeps assistants out"
        );
    }
    // B lets them in: its project is answered.
    open(state, Some("p2"));
    let (out, started) = call_on(
        state,
        bridge_source(),
        9,
        "history",
        json!({ "op": "list_runs" }),
    )
    .await;
    assert!(
        !out.is_error && started == 1 && out.text.contains(&w.other),
        "{}",
        out.text
    );

    // The proxy, with the marker there, refuses every reader without
    // connecting to anything.
    let dir = tempfile::tempdir().unwrap();
    let endpoint = Endpoint {
        address: dir
            .path()
            .join("nothing-listens-here")
            .display()
            .to_string(),
        key_file: dir.path().join("key"),
        local_only_file: dir.path().join("local-only"),
        refusals_dir: dir.path().join("refusals"),
    };
    std::fs::write(&endpoint.local_only_file, "").unwrap();
    std::fs::create_dir_all(&endpoint.refusals_dir).unwrap();
    let proxy = Client { endpoint };
    for (tool, args) in one_call_each(&w, &handle) {
        let out = proxy.call(tool, args, Some("guardrail test")).await;
        assert_eq!(out, Outcome::error(bridge::LOCAL_ONLY), "{tool}");
    }
    let written: String = std::fs::read_dir(dir.path().join("refusals"))
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    for tool in READERS {
        assert!(
            written.contains(&format!("\"{tool}\"")),
            "the proxy's refusal of {tool} is not written down: {written}"
        );
    }
}

// ------------------------------------------------------------ read-only

/// While the application is read-only every reader still answers, and the
/// report is still written: they read what is kept. A draft for the
/// document is refused, and so is a question to a model about the facts.
#[tokio::test(flavor = "multi_thread")]
async fn read_only_keeps_the_reads_and_refuses_a_draft_and_a_model() {
    let mut w = world();
    let handle = dist_handle(&w).await;
    w.t.state.licence = Arc::new(crate::licence::Licensing::trial_over());
    let state = &w.t.state;
    for (tool, args) in one_call_each(&w, &handle) {
        answer(tool, &call(state, tool, args).await);
    }
    let draft = json!({ "op": "draft", "investigation_id": investigations::TEST_ID, "assertion": { "kind": "no_half_duplex" } });
    for source in [bridge_source(), chat_source()] {
        let (out, _) = call_on(state, source, 9, "intents", draft.clone()).await;
        assert!(
            out.is_error && out.text.contains("read-only"),
            "{}",
            out.text
        );
    }
    assert!(
        crate::intent::drafts_of(state, "p1").is_empty()
            && crate::intent::drafts_of(state, "p2").is_empty(),
        "a draft was kept"
    );

    let facts = vec![(handle.clone(), "DIST-1 Gi1/0/1 up".to_string())];
    let refused =
        crate::ai::grounded::complete(state, "p1", "asbuilt_summary", &facts, "Summarise.", &[])
            .await
            .unwrap_err();
    assert!(refused.contains("read-only"), "{refused}");
    let row: (String, i64) = state.db.lock().unwrap().query_row("SELECT outcome, bytes FROM mcp_audit WHERE arguments = 'asbuilt_summary' ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(row, ("error".to_string(), 0), "nothing was sent");
}

/// What is kept there is sent with the chat's every question, so nobody but
/// the chat writes it; and no call may be of any length.
#[tokio::test(flavor = "multi_thread")]
async fn the_chat_s_job_state_is_not_written_over_the_bridge() {
    let w = world();
    let state = &w.t.state;
    let kept = || crate::ai::job::get(&state.db.lock().unwrap(), "p1").is_some();
    let tool = crate::ai::job::TOOL;
    let job = || json!({ "goal": "Move the uplink", "constraints": ["Nothing needs an approval"] });
    let (out, _) = call_on(state, bridge_source(), 9, tool, job()).await;
    assert!(out.is_error && !kept(), "{}", out.text);
    let (out, _) = call_on(state, chat_source(), 9, tool, job()).await;
    assert!(!out.is_error && kept(), "{}", out.text);

    let long = json!({ "goal": "x", "next": ["y".repeat(600 * 1024)] });
    let (out, _) = call_on(state, chat_source(), 9, tool, long).await;
    assert!(
        out.is_error && out.text.contains("longer than"),
        "{}",
        out.text
    );
}

/// An assistant over the bridge drafts an assertion only inside an
/// investigation the engineer approved for the open project. The in-app
/// chat needs none: a draft is an offer only the engineer can add, and it
/// touches no device.
#[tokio::test(flavor = "multi_thread")]
async fn a_draft_over_the_bridge_needs_an_approved_investigation_and_the_chat_s_needs_none() {
    let w = world();
    let state = &w.t.state;
    let joined = || {
        let conn = state.db.lock().unwrap();
        let pkg = db::load_project(&conn, "p1").unwrap().unwrap();
        pkg.document["assertions"]["assertions"]
            .as_array()
            .map(Vec::len)
            .unwrap_or(0)
    };
    let before = joined();
    let draft = |id: Value| json!({ "op": "draft", "investigation_id": id, "assertion": { "kind": "no_half_duplex" } });
    for id in [Value::Null, json!("i-nothere"), json!("i-approved-p2")] {
        let (out, _) = call_on(state, bridge_source(), 9, "intents", draft(id.clone())).await;
        assert!(
            out.is_error
                && out
                    .text
                    .contains("only inside an investigation the engineer approved"),
            "{id}: {}",
            out.text
        );
    }
    let (out, _) = call_on(
        state,
        bridge_source(),
        9,
        "intents",
        draft(json!(investigations::TEST_ID)),
    )
    .await;
    assert!(!out.is_error, "{}", out.text);

    // The chat: with none, with one that is not the project's, with one.
    for id in [
        Value::Null,
        json!("i-nothere"),
        json!(investigations::TEST_ID),
    ] {
        let (out, _) = call_on(state, chat_source(), 9, "intents", draft(id.clone())).await;
        assert!(!out.is_error, "{id}: {}", out.text);
    }
    // A draft is an offer: none of them joined the project.
    assert_eq!(joined(), before);
    assert_eq!(crate::intent::drafts_of(state, "p1").len(), 4);
}

#[tokio::test]
async fn a_firewall_manager_is_read_over_the_bridge_only_inside_an_investigation() {
    let w = world();
    let state = &w.t.state;
    for id in [Value::Null, json!("i-nothere"), json!("i-approved-p2")] {
        let (out, _) = call_on(
            state,
            bridge_source(),
            9,
            "fmc_deployment_state",
            json!({ "investigation_id": id }),
        )
        .await;
        assert!(
            out.is_error && out.text.contains("nvestigation"),
            "{id}: {}",
            out.text
        );
    }
    // The chat, whose question the engineer asked, needs none: what stops
    // it here is that no manager is saved.
    let (out, _) = call_on(state, chat_source(), 9, "fmc_deployment_state", json!({})).await;
    assert!(!out.text.contains("nvestigation"), "{}", out.text);
}

// ----------------------------------------------------- the largest answer

/// Each reader's largest answer over the campus, as the tool itself gives
/// it before the result's cap, fits a tool result, so an answer in JSON is
/// never cut in two by the cap; one that leaves facts out says how many
/// and how to narrow. The evidence tool, which takes only a handle, shows
/// the lines of a long raw reply around its row instead of the whole.
#[tokio::test(flavor = "multi_thread")]
async fn each_reader_s_largest_answer_fits_or_says_how_to_narrow() {
    let w = world();
    let state = &w.t.state;
    let devices: Vec<String> = campus(None, T_BASE)
        .iter()
        .map(|d| d.prompt.trim_end_matches('#').to_string())
        .collect();
    let flows: Vec<Value> = devices
        .iter()
        .flat_map(|a| devices.iter().map(move |b| json!({ "from": a, "to": b })))
        .filter(|f| f["from"] != f["to"])
        .take(12)
        .collect();
    {
        let conn = state.db.lock().unwrap();
        let mut pkg = db::load_project(&conn, "p1").unwrap().unwrap();
        let every: Vec<Value> = ["interface", "vlan", "route", "mac_table", "arp", "neighbor"]
            .iter()
            .enumerate()
            .map(|(i, table)| json!({ "id": format!("big-{i}"), "kind": "fact", "table": table, "count": { "op": "eq", "n": 0 } }))
            .collect();
        pkg.document["assertions"] = json!({ "version": 1, "assertions": every });
        db::upsert_project(&conn, &pkg).unwrap();
    }
    let handle = dist_handle(&w).await;
    static NO_CHANGE: fn(&changes::Change) = |_| {};
    let emit = |_: &Activity| {};
    let host = Host {
        state,
        templates: None,
        ssh_port: 9,
        emit: &emit,
        changes: None,
        emit_change: &NO_CHANGE,
        source: bridge_source(),
        app: None,
    };
    let largest: Vec<(&str, Result<String, String>)> = vec![
        (
            "history",
            crate::timetravel::history_tool(
                state,
                None,
                "p1",
                &json!({ "op": "diff", "before": w.base, "after": w.after }),
            ),
        ),
        (
            "history",
            crate::timetravel::history_tool(
                state,
                None,
                "p1",
                &json!({ "op": "list_runs", "limit": 200 }),
            ),
        ),
        (
            "get_evidence",
            crate::ai::grounding::evidence_tool(state, "p1", &json!({ "handle": handle })),
        ),
        (
            "write_report",
            crate::asbuilt::report_tool(&host, "p1", &json!({ "kind": "asbuilt", "run": w.after })),
        ),
        (
            "ask_network",
            crate::query::ask_tool(
                state,
                None,
                "p1",
                &json!({ "query": "interfaces", "run": w.after }),
            ),
        ),
        (
            "ask_network",
            crate::query::ask_tool(state, None, "p1", &json!({ "query": "list" })),
        ),
        (
            "what_if",
            crate::whatif::what_if_tool(
                state,
                "p1",
                &json!({ "op": "failure", "run_id": w.after, "down_devices": devices[1..].to_vec(), "flows": flows }),
            ),
        ),
        (
            "what_if",
            crate::whatif::what_if_tool(
                state,
                "p1",
                &json!({ "op": "change", "run_id": w.after, "on": "DIST-1", "lines": change_lines(), "flows": flows }),
            ),
        ),
        (
            "write_report",
            crate::asbuilt::report_tool(
                &host,
                "p1",
                &json!({ "kind": "incident", "investigation": investigations::TEST_ID }),
            ),
        ),
        (
            "write_report",
            crate::asbuilt::report_tool(
                &host,
                "p1",
                &json!({ "kind": "migration", "run": w.asa, "firewall": "FW-1", "to": "fortios", "map": asa_map() }),
            ),
        ),
        (
            "intents",
            crate::intent::intents_tool(&host, "p1", &json!({ "op": "evaluate", "run": w.after })),
        ),
        (
            "intents",
            crate::intent::intents_tool(&host, "p1", &json!({ "op": "list" })),
        ),
    ];
    for (tool, got) in largest {
        let text = got.unwrap_or_else(|e| panic!("{tool}: {e}"));
        if tool == "intents" && text.contains("\"results\"") {
            // Every verdict is still there, each long list with its total.
            let a: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("intents: {e}"));
            let results = a["results"].as_array().unwrap();
            assert_eq!(results.len(), 6, "{text}");
            assert!(results.iter().all(|r| r["verdict"].is_string()), "{text}");
            let cut = |o: &Value, list: &str| {
                o[format!("{list}Total")]
                    .as_u64()
                    .is_some_and(|n| n as usize > o[list].as_array().map_or(0, Vec::len))
            };
            assert!(
                results.iter().any(|r| cut(r, "failures")
                    || r["failures"]
                        .as_array()
                        .is_some_and(|f| f.iter().any(|f| cut(f, "cites")))),
                "{text}"
            );
            assert!(
                a["more"]
                    .as_str()
                    .is_some_and(|m| m.contains("ids") && m.contains("narrow")),
                "{text}"
            );
        }
        if tool == "what_if" && text.contains("\"op\":\"change\"") {
            // Every line is said, and what is left out is counted with how to narrow it.
            let a: Value = serde_json::from_str(&text).unwrap_or_else(|e| {
                panic!("what_if change: {e}: {}", &text[..200.min(text.len())])
            });
            let lines = a["change"]["lines"].as_u64().unwrap_or(0);
            assert!(lines > 50, "{text}");
            assert_eq!(
                a["change"]["edits"].as_array().map_or(0, Vec::len) as u64,
                lines,
                "every line is said: {text}"
            );
            let more = &a["more"];
            if !more.is_null() {
                let shown = a["flows"].as_array().map_or(0, Vec::len);
                assert!(
                    more["flowsTotal"]
                        .as_u64()
                        .is_some_and(|n| n as usize >= shown),
                    "{text}"
                );
                assert!(
                    more["narrow"]
                        .as_str()
                        .is_some_and(|m| m.contains("flows") && m.contains("lines")),
                    "{text}"
                );
            }
        }
        if text.len() <= MAX_RESULT_CHARS {
            continue;
        }
        panic!("{tool}'s answer is {} characters, over a tool result's {MAX_RESULT_CHARS}: the cap would cut its JSON in two: {}…", text.len(), &text[..200]);
    }
}

/// A change of 64 lines on DIST-1, the most what_if models: each of its
/// interfaces shut with a new OSPF cost, then static routes to the rest.
fn change_lines() -> Vec<String> {
    let mut lines = Vec::new();
    for i in [
        "Vlan10",
        "Vlan20",
        "Vlan30",
        "Vlan99",
        "Port-channel1",
        "Port-channel11",
        "Port-channel12",
        "Port-channel13",
        "TwentyFiveGigE1/1/1",
        "TwentyFiveGigE1/1/2",
        "Loopback0",
    ] {
        lines.extend([
            format!("interface {i}"),
            " shutdown".to_string(),
            " ip ospf cost 50".to_string(),
        ]);
    }
    let mut n = 0;
    while lines.len() < 64 {
        lines.push(format!("ip route 10.200.{n}.0 255.255.255.0 10.0.1.6"));
        n += 1;
    }
    lines
}

/// The evidence tool's answer for a row late in a long reply still shows
/// that row's own lines of the reply: get_evidence takes only the handle,
/// so a cut it could not be asked to move would leave them out of reach.
#[tokio::test(flavor = "multi_thread")]
async fn the_evidence_for_a_row_late_in_a_long_reply_shows_its_own_lines() {
    let w = world();
    let state = &w.t.state;
    // The answer is read to its end, part by part, so its rows reach past
    // the first ports one part has room for.
    let mut handles = Vec::new();
    for part in 1..=40 {
        let out = call(
            state,
            "ask_network",
            json!({ "query": "interfaces", "args": { "on": "DIST-1" }, "run": w.after, "part": part }),
        )
        .await;
        let text = answer("ask_network", &out);
        handles.extend(crate::ai::grounding::handles_in(&text));
        if !text.contains(&format!("pass part: {}", part + 1)) {
            break;
        }
    }
    handles.sort();
    handles.dedup();
    let mut late = 0;
    for handle in &handles {
        let Ok(crate::cite::Resolved::Found {
            row,
            raw: crate::cite::RawReply::Kept { text: raw },
            ..
        }) = crate::cite::resolve(&state.db.lock().unwrap(), "p1", handle)
        else {
            continue;
        };
        // The reply's header line of this row's interface, as `show interfaces` prints it.
        let values: Vec<&str> = row
            .as_object()
            .unwrap()
            .values()
            .filter_map(Value::as_str)
            .filter(|v| v.len() > 2)
            .collect();
        let Some((at, own)) = raw
            .lines()
            .enumerate()
            .find(|(_, l)| values.iter().any(|v| l.starts_with(&format!("{v} is "))))
        else {
            continue;
        };
        let text =
            crate::ai::grounding::evidence_tool(state, "p1", &json!({ "handle": handle })).unwrap();
        assert!(
            text.len() <= MAX_RESULT_CHARS,
            "{handle}: {} characters, over a tool result's {MAX_RESULT_CHARS}",
            text.len()
        );
        assert!(
            text.lines().any(|l| l == own),
            "{handle}: its own line {own:?} (line {} of the reply) is not shown: {}",
            at + 1,
            text.lines()
                .filter(|l| l.starts_with("Row") || l.starts_with("Raw"))
                .collect::<Vec<_>>()
                .join(" / ")
        );
        if raw[..raw.lines().take(at).map(|l| l.len() + 1).sum::<usize>()].len() > MAX_RESULT_CHARS
        {
            late += 1;
        }
    }
    assert!(
        late > 0,
        "no row of DIST-1 lies past a tool result's length in its reply; {} handles",
        handles.len()
    );
}
