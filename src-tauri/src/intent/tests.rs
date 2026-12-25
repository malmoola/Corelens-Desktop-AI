use super::*;
use corelens_collect::run::{DeviceRun, RunOptions};
use rusqlite::params;
use std::path::PathBuf;
use std::sync::Arc;

const T_BASE: u64 = 1_767_225_600_000;
const T_AFTER: u64 = 1_767_312_000_000;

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

/// The window's state with the campus as built and, a day later, with
/// VLAN 30 gone from one end of DIST-1's Po13.
fn with_runs() -> (AppState, String, String) {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let (base, after) = {
        let conn = state.db.lock().unwrap();
        let base =
            crate::collection::write_offline_run(&conn, "p1", &campus(None, T_BASE)).unwrap();
        let after = crate::collection::write_offline_run(
            &conn,
            "p1",
            &campus(Some("vlan-missing-on-trunk"), T_AFTER),
        )
        .unwrap();
        conn.execute(
            "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
            params![base, T_BASE as i64],
        )
        .unwrap();
        conn.execute(
            "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
            params![after, T_AFTER as i64],
        )
        .unwrap();
        (base, after)
    };
    (state, base, after)
}

fn assertions(v: Value) -> Vec<Assertion> {
    corelens_intent::Document::from_value(&json!({ "version": 1, "assertions": v }))
        .unwrap()
        .assertions
}

/// Saves `v` as the project's assertions, as the page would.
fn save_assertions(state: &AppState, v: Value) {
    let conn = state.db.lock().unwrap();
    let mut pkg = crate::db::load_project(&conn, "p1").unwrap().unwrap();
    pkg.document["assertions"] = json!({ "version": 1, "assertions": v });
    pkg.meta.updated_at = 1_767_400_000_000;
    crate::db::upsert_project(&conn, &pkg).unwrap();
}

fn stored_document(state: &AppState) -> String {
    let conn = state.db.lock().unwrap();
    conn.query_row("SELECT document FROM projects WHERE id = 'p1'", [], |r| {
        r.get(0)
    })
    .unwrap()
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
    tauri::async_runtime::block_on(crate::mcp::execute(&host, "intents", args))
}

fn mcp() -> crate::mcp::Source {
    crate::mcp::Source::Mcp { client: None }
}

fn chat() -> crate::mcp::Source {
    crate::mcp::Source::Chat {
        provider: "ollama".into(),
        model: "m".into(),
    }
}

fn answer(out: &corelens_mcp::Outcome) -> Value {
    assert!(!out.is_error, "{}", out.text);
    serde_json::from_str(&out.text).unwrap_or_else(|e| panic!("{e}: {}", out.text))
}

/// The as-built run against the run with VLAN 30 missing: the trunk check
/// went from pass to fail, and the failure cites DIST-1's rows by handle.
#[test]
fn base_to_scenario_gives_a_transition() {
    let (state, base, after) = with_runs();
    let checks = assertions(
        json!([{ "id": "trunks", "kind": "trunk_ends_agree" }, { "id": "defined", "kind": "vlan_defined_where_carried" }]),
    );
    let judged = judge(&state, None, "p1", &after, &checks, Some(&base)).unwrap();
    assert_eq!(judged.against.as_deref(), Some(base.as_str()));
    assert_eq!(
        judged.transitions,
        vec![Transition {
            id: "trunks".into(),
            from: "pass".into(),
            to: "fail".into()
        }],
        "only the trunk check changed"
    );
    let trunks = &judged.results[0];
    assert_eq!(trunks["verdict"], "fail", "{trunks}");
    let failure = &trunks["failures"][0];
    assert_eq!(failure["device"], "DIST-1");
    assert!(
        failure["says"].as_str().unwrap().contains("VLAN 30"),
        "{failure}"
    );
    let cites = failure["cites"].as_array().unwrap();
    assert!(
        cites
            .iter()
            .all(|c| c["command"].is_string() && c["at"].is_i64() && c["atKind"] == "import"),
        "{cites:?}"
    );
    // Each cite's handle opens to the row it names.
    let handles: Vec<&str> = cites.iter().filter_map(|c| c["handle"].as_str()).collect();
    assert!(!handles.is_empty(), "{cites:?}");
    let conn = state.db.lock().unwrap();
    for h in handles {
        assert!(
            matches!(
                crate::cite::resolve(&conn, "p1", h).unwrap(),
                crate::cite::Resolved::Found { .. }
            ),
            "{h}"
        );
    }
    assert_eq!(
        judged.results[1]["verdict"], "pass",
        "VLAN 30 is still defined on DIST-1"
    );
    // The runs here were read from replies on file, so their times are the import's.
    assert_eq!(judged.times, "when the files were imported");
}

/// A table no command of the run filled is unjudged with why, never a pass.
#[test]
fn a_table_the_run_did_not_fill_is_unjudged_with_its_coverage() {
    let (state, _, after) = with_runs();
    let checks = assertions(
        json!([{ "id": "bgp", "kind": "fact", "table": "bgp_neighbor", "devices": ["CORE-1"], "count": { "op": "eq", "n": 0 } }]),
    );
    let judged = judge(&state, None, "p1", &after, &checks, None).unwrap();
    let r = &judged.results[0];
    assert_eq!(r["verdict"], "unjudged", "{r}");
    assert!(
        r["gaps"].as_array().is_some_and(
            |g| !g.is_empty() && g.iter().all(|g| g["coverage"]["state"] != "collected")
        ),
        "{r}"
    );
}

/// A draft naming a core switch the run does not have is refused, with
/// the run's real cores first among the names it could mean, and nothing
/// is kept.
#[test]
fn a_draft_naming_core_9_is_refused_with_the_real_cores() {
    let (state, ..) = with_runs();
    let before = drafts_of(&state, "p1").len();
    let out = call(
        &state,
        mcp(),
        json!({ "op": "draft", "investigation_id": crate::mcp::investigations::TEST_ID, "assertion": { "kind": "no_half_duplex", "devices": ["CORE-9"] } }),
    );
    assert!(out.is_error, "{}", out.text);
    assert!(out.text.contains("no device called CORE-9"), "{}", out.text);
    let could = out.text.split("could mean: ").nth(1).unwrap();
    assert!(could.starts_with("CORE-1, CORE-2"), "{}", out.text);
    let path = call(
        &state,
        mcp(),
        json!({ "op": "draft", "investigation_id": crate::mcp::investigations::TEST_ID, "assertion": { "kind": "only_through", "from": { "vlan": 30 }, "to": { "address": "10.100.0.20" }, "via": { "device": "CORE-9" } } }),
    );
    assert!(
        path.is_error && path.text.contains("CORE-9") && path.text.contains("CORE-1"),
        "{}",
        path.text
    );
    assert_eq!(drafts_of(&state, "p1").len(), before);
}

/// A draft is judged once, kept to be shown, and the project's document
/// is not touched: byte for byte the same as before.
#[test]
fn the_document_is_byte_identical_after_a_draft() {
    let (state, ..) = with_runs();
    save_assertions(&state, json!([{ "id": "a1", "kind": "no_half_duplex" }]));
    let before = stored_document(&state);
    for source in [mcp(), chat()] {
        let a = answer(&call(
            &state,
            source,
            json!({ "op": "draft", "investigation_id": crate::mcp::investigations::TEST_ID, "assertion": { "kind": "trunk_ends_agree", "devices": ["dist-1"], "name": "Trunks agree on DIST-1" } }),
        ));
        let id = a["draft"].as_str().unwrap().to_string();
        assert_eq!(a["result"]["verdict"], "fail", "{a}");
        assert_eq!(a["assertion"]["kind"], "trunk_ends_agree");
        let kept = drafts_of(&state, "p1")
            .into_iter()
            .find(|d| d.id == id)
            .expect("kept to be shown");
        assert_eq!(kept.assertion, a["assertion"]);
        assert_eq!(kept.evaluated["verdict"], "fail");
    }
    assert_eq!(
        stored_document(&state),
        before,
        "a draft wrote to the document"
    );
    let conn = state.db.lock().unwrap();
    assert_eq!(
        crate::db::load_project(&conn, "p1")
            .unwrap()
            .unwrap()
            .document["assertions"]["assertions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// Drafts are the window's: a draft offered in one window's state is not
/// shown in another's, even for a project of the same id.
#[test]
fn drafts_belong_to_the_window_that_was_offered_them() {
    let (state, ..) = with_runs();
    let (other, ..) = with_runs();
    let a = answer(&call(
        &state,
        mcp(),
        json!({ "op": "draft", "investigation_id": crate::mcp::investigations::TEST_ID, "assertion": { "kind": "no_half_duplex" } }),
    ));
    let id = a["draft"].as_str().unwrap();
    assert!(
        drafts_of(&state, "p1").iter().any(|d| d.id == id),
        "kept in the window it was offered in"
    );
    assert!(
        drafts_of(&other, "p1").is_empty(),
        "another window was shown a draft it was never offered"
    );
}

/// Without an approved investigation an assistant over the bridge drafts
/// nothing. The in-app chat needs none: its draft is offered all the
/// same, for the engineer to add or discard.
#[test]
fn a_draft_over_the_bridge_needs_an_approved_investigation() {
    let (state, ..) = with_runs();
    let before = drafts_of(&state, "p1").len();
    for args in [
        json!({ "op": "draft", "assertion": { "kind": "no_half_duplex" } }),
        json!({ "op": "draft", "investigation_id": "i-nothere", "assertion": { "kind": "no_half_duplex" } }),
    ] {
        let out = call(&state, mcp(), args.clone());
        assert!(
            out.is_error
                && out
                    .text
                    .contains("only inside an investigation the engineer approved"),
            "{}",
            out.text
        );
    }
    let unknown = call(
        &state,
        mcp(),
        json!({ "op": "draft", "investigation_id": crate::mcp::investigations::TEST_ID, "assertion": { "kind": "every_port_is_green" } }),
    );
    assert!(
        unknown.is_error && unknown.text.contains("trunk_ends_agree"),
        "{}",
        unknown.text
    );
    assert_eq!(drafts_of(&state, "p1").len(), before);
    // The chat's draft is offered, with no investigation and with one
    // that is not the project's.
    for args in [
        json!({ "op": "draft", "assertion": { "kind": "no_half_duplex" } }),
        json!({ "op": "draft", "investigation_id": "i-nothere", "assertion": { "kind": "no_half_duplex" } }),
    ] {
        let a = answer(&call(&state, chat(), args));
        assert!(a["draft"].as_str().is_some_and(|d| !d.is_empty()), "{a}");
    }
    assert_eq!(drafts_of(&state, "p1").len(), before + 2);
}

/// list and evaluate read the project as last saved, say when, and say
/// the window may hold more.
#[test]
fn list_and_evaluate_read_the_project_as_last_saved() {
    let (state, base, after) = with_runs();
    save_assertions(
        &state,
        json!([{ "id": "a1", "kind": "trunk_ends_agree" }, { "id": "a2", "kind": "no_half_duplex" }]),
    );
    let listed = answer(&call(&state, mcp(), json!({ "op": "list" })));
    assert_eq!(listed["savedAt"], 1_767_400_000_000_i64);
    assert!(
        listed["saved"].as_str().unwrap().ends_with("UTC")
            && listed["note"].as_str().unwrap().contains("not saved yet"),
        "{listed}"
    );
    assert_eq!(listed["assertions"].as_array().unwrap().len(), 2);

    let now = answer(&call(&state, mcp(), json!({ "op": "evaluate" })));
    assert_eq!(
        now["run"],
        after.as_str(),
        "the newest run when none is named"
    );
    assert_eq!(now["results"][0]["verdict"], "fail");
    let then = answer(&call(
        &state,
        mcp(),
        json!({ "op": "evaluate", "run": base, "ids": ["a1"] }),
    ));
    assert_eq!(then["results"].as_array().unwrap().len(), 1);
    assert_eq!(then["results"][0]["verdict"], "pass");
    let bad = call(&state, mcp(), json!({ "op": "evaluate", "ids": ["a9"] }));
    assert!(bad.is_error && bad.text.contains("a1, a2"), "{}", bad.text);
}

/// The chat is offered the same tool, reaches no device, and an engineer
/// with AI off can still judge a run: evaluation uses no model.
#[test]
fn evaluation_works_with_ai_off_and_asks_no_device() {
    let t = corelens_mcp::tools::find("intents").unwrap();
    assert!(!t.open_world && !t.changes && !t.records && !t.long_running);
    assert!(!crate::licence::DEVICE_TOOLS.contains(&"intents"));
    let chat_tools: Vec<String> = crate::ai::chat::tool_defs()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(chat_tools.iter().any(|t| t == "intents"));

    let (state, base, after) = with_runs();
    {
        let conn = state.db.lock().unwrap();
        crate::db::set_setting(&conn, "aiLocalOnly", Some("1")).unwrap();
    }
    let checks = assertions(json!([{ "id": "trunks", "kind": "trunk_ends_agree" }]));
    let judged = judge(&state, None, "p1", &after, &checks, Some(&base)).unwrap();
    assert_eq!(judged.results[0]["verdict"], "fail");
    assert_eq!(judged.transitions.len(), 1);

    let source =
        std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/intent.rs"))
            .unwrap();
    let body = &source[..source.find("#[cfg(test)]").unwrap()];
    for never in [
        "run_show",
        "Instruction",
        "ssh_send",
        "ssh::",
        "terminal::",
        "diagnose::tool",
        "changes::",
        "propose",
        "reqwest",
        "ai::",
        "save_project",
        "upsert_project",
        "UPDATE projects",
    ] {
        assert!(!body.contains(never), "intent.rs names {never}");
    }
}

/// A vault secret and a keyword secret planted in what the run collected
/// are gone from what the tool returns; the verdicts are still there.
#[test]
fn a_planted_secret_is_removed() {
    let (state, _, after) = with_runs();
    {
        let conn = state.db.lock().unwrap();
        conn.execute(
            "UPDATE d_interface SET descr = ?2 WHERE run_id = ?1 AND device_id = (SELECT device_id FROM collection_devices WHERE run_id = ?1 AND prompt = 'DIST-1#')",
            params![after, format!("snmp-server community fixture-kw-0001 RO {}", crate::mcp::fake_device::PASSWORD)],
        )
        .unwrap();
    }
    save_assertions(
        &state,
        json!([{ "id": "a1", "kind": "trunk_ends_agree" }, { "id": "d", "kind": "fact", "table": "interface", "devices": ["DIST-1"], "where": [{ "column": "descr", "op": "contains", "value": "uplink" }], "count": { "op": "eq", "n": 0 } }]),
    );
    let out = call(&state, mcp(), json!({ "op": "evaluate" }));
    for gone in ["fixture-kw-0001", crate::mcp::fake_device::PASSWORD] {
        assert!(!out.text.contains(gone), "{gone} survived: {}", out.text);
    }
    let a = answer(&out);
    assert_eq!(a["results"].as_array().unwrap().len(), 2);
}

/// Only a finished run that collected something asks the page to judge
/// it, against the newest such run before it.
#[test]
fn a_finished_run_is_judged_against_the_run_before() {
    let (state, base, after) = with_runs();
    let conn = state.db.lock().unwrap();
    let runs = cdb::list_runs(&conn, "p1").unwrap();
    assert_eq!(previous_of(&runs, &after), Some(Some(base.clone())));
    assert_eq!(
        previous_of(&runs, &base),
        Some(None),
        "the first run has nothing before it"
    );
    conn.execute(
        "UPDATE collection_runs SET status = 'running' WHERE id = ?1",
        params![after],
    )
    .unwrap();
    assert_eq!(
        previous_of(&cdb::list_runs(&conn, "p1").unwrap(), &after),
        None,
        "a run still going is not judged"
    );
    assert_eq!(previous_of(&runs, "col-nothere"), None);
    // A run that was stopped is passed over: what it had not read is no
    // verdict to compare with.
    conn.execute(
        "UPDATE collection_runs SET status = CASE id WHEN ?1 THEN 'finished' ELSE 'cancelled' END",
        params![after],
    )
    .unwrap();
    assert_eq!(
        previous_of(&cdb::list_runs(&conn, "p1").unwrap(), &after),
        Some(None)
    );
}
