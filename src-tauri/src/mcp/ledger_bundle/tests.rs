use serde_json::{json, Value};

use super::*;
use crate::mcp::ledger_file::{run_cli, verify_text, ExportProblem};
use crate::mcp::redact::Secrets;

/// Two workspaces: A with two projects, B with one. Each project's chain
/// holds device output; one of A's projects came from B and its chain
/// still names B; the application's chain names A, B, and A beside B's
/// project. Invented names only.
struct Rig {
    state: AppState,
    a: String,
    b: String,
    fp: String,
}

fn project(conn: &Connection, id: &str, name: &str, workspace: &str) {
    let package: crate::db::ProjectPackage = serde_json::from_value(json!({
        "meta": { "id": id, "name": name, "customer": "", "site": "", "created_at": 1, "updated_at": 1 },
        "document_version": 1,
        "document": { "nodes": [], "edges": [] }
    }))
    .unwrap();
    crate::db::upsert_project(conn, &package).unwrap();
    crate::workspaces::move_project(conn, id, workspace).unwrap();
}

fn note(state: &AppState, project: Option<&str>, kind: &str, body: Value) {
    ledger::note(state, &Secrets::default(), project, kind, "test", body).unwrap();
}

fn rig() -> Rig {
    let state = crate::mcp::roundtrip::app_state();
    let (a, b) = {
        let conn = state.db.lock().unwrap();
        let a = crate::workspaces::create(&conn, "Example Corp A")
            .unwrap()
            .id;
        let b = crate::workspaces::create(&conn, "Example Corp B")
            .unwrap()
            .id;
        // The rig's own project, "Example project", joins A.
        crate::workspaces::move_project(&conn, "p1", &a).unwrap();
        project(&conn, "p2", "Branch refresh", &a);
        project(&conn, "p3", "Wireless survey", &b);
        (a, b)
    };
    for n in 1..=3 {
        note(
            &state,
            Some("p1"),
            "tool.call",
            json!({ "device": format!("SW-EXAMPLE-{n}"), "command": "show version", "reply": format!("Example output {n}") }),
        );
    }
    // Written while the project was still in B.
    note(
        &state,
        Some("p1"),
        "local_only",
        json!({ "workspace": b, "cause": "moved", "note": "moved from Example Corp B" }),
    );
    note(
        &state,
        Some("p2"),
        "tool.call",
        json!({ "device": "SW-EXAMPLE-9", "command": "show clock" }),
    );
    note(
        &state,
        Some("p2"),
        "refused",
        json!({ "tool": "run_show_command", "why": "local only is on" }),
    );
    note(
        &state,
        Some("p3"),
        "tool.call",
        json!({ "device": "SW-OTHER-CUSTOMER", "command": "show version", "reply": "Other customer's output" }),
    );
    note(
        &state,
        Some("p3"),
        "tool.call",
        json!({ "device": "SW-OTHER-CUSTOMER-2" }),
    );
    note(
        &state,
        None,
        "local_only",
        json!({ "workspace": a, "on": true }),
    );
    note(
        &state,
        None,
        "local_only",
        json!({ "workspace": b, "on": true, "note": "Wireless survey opened" }),
    );
    note(
        &state,
        None,
        "refused",
        json!({ "tool": "list_devices", "workspace": a, "projects": ["p1", "p3"] }),
    );
    note(
        &state,
        None,
        "refused",
        json!({ "tool": "list_devices", "workspace": null }),
    );
    ledger_sign::checkpoint_all(&state, "test");
    // The key was made by that first checkpoint, onto the application's
    // chain, which is signed again with it.
    ledger_sign::checkpoint(&state, APP_CHAIN, "test").unwrap();
    let fp = ledger_sign::current_fingerprint(&state.db.lock().unwrap())
        .unwrap()
        .expect("a key was made");
    Rig { state, a, b, fp }
}

fn run_with(text: &str, extra: &[&str]) -> (i32, String) {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("ledger.jsonl");
    std::fs::write(&file, text).unwrap();
    let mut args = vec![
        "corelens-desktop-ai".to_string(),
        "--verify-audit".to_string(),
        file.display().to_string(),
    ];
    args.extend(extra.iter().map(|s| s.to_string()));
    run_cli(&args)
}

fn lines_of(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn text_of(lines: &[Value]) -> String {
    lines
        .iter()
        .map(|l| format!("{}\n", ledger::canonical(l)))
        .collect()
}

fn record<'a>(lines: &'a mut [Value], chain: &str, seq: i64) -> &'a mut Value {
    lines
        .iter_mut()
        .find(|v| v["type"] == "record" && v["chain"] == chain && v["seq"] == seq)
        .expect("the record is in the file")
}

#[test]
fn a_two_project_workspace_export_verifies_offline_with_its_key() {
    let r = rig();
    let text = export_signed(&r.state, &r.a, 9_000).unwrap();
    let header = &lines_of(&text)[0];
    assert_eq!(
        header["chains"],
        json!(["project:p2", "project:p1", "app"]),
        "its projects by name, then the application's chain"
    );
    assert_eq!(header["workspace"]["name"], "Example Corp A");
    assert_eq!(
        header["containsDeviceOutput"], true,
        "labelled as holding device output"
    );
    assert!(header["signature"].is_string());
    let check = verify_text(&text, std::slice::from_ref(&r.fp)).unwrap();
    assert!(check.ok(), "{check:?}");
    assert_eq!(
        check.chains.iter().map(|c| c.records).collect::<Vec<_>>()[..2],
        [2, 4]
    );
    let w = check.workspace.clone().expect("a workspace's export");
    assert_eq!(
        (w.name.as_str(), w.projects.len(), w.contains_device_output),
        ("Example Corp A", 2, true)
    );
    let (code, words) = run_with(&text, &["--key", &r.fp]);
    assert_eq!(code, 0, "{words}");
    for said in [
        "Workspace Example Corp A: the ledger of its 2 projects (Branch refresh, Example project)",
        "This file holds output read from devices",
        "project:p2: Intact: 2 records",
        "project:p1: Intact: 4 records",
        "app: Intact: ",
        "of other workspaces are in this file without their content, their hashes kept",
        "the name of another workspace or of its project is replaced",
    ] {
        assert!(words.contains(said), "{said:?} in {words}");
    }
    // The device output of A's projects is in it.
    assert!(
        text.contains("SW-EXAMPLE-2")
            && text.contains("Example output 3")
            && text.contains("SW-EXAMPLE-9")
    );
    // Without a key it is never intact.
    let (code, words) = run_with(&text, &[]);
    assert_eq!(code, 1);
    assert!(
        words.contains("Key not pinned") && !words.contains("Intact"),
        "{words}"
    );
}

#[test]
fn no_other_workspaces_project_or_name_appears() {
    let r = rig();
    let text = export_signed(&r.state, &r.a, 9_000).unwrap();
    for absent in [
        "Example Corp B",
        r.b.as_str(),
        "Wireless survey",
        "project:p3",
        "\"p3\"",
        "SW-OTHER-CUSTOMER",
        "Other customer",
    ] {
        assert!(!text.contains(absent), "{absent:?} is in the export");
    }
    let lines = lines_of(&text);
    // The project's record from when it was in B: kept, B's id and name replaced.
    let moved = lines
        .iter()
        .find(|v| v["chain"] == "project:p1" && v["seq"] == 4)
        .unwrap();
    assert_eq!(moved["redacted"], true);
    assert_eq!(moved["redactedBody"]["workspace"], ANOTHER_WORKSPACE);
    assert_eq!(
        moved["redactedBody"]["note"],
        "moved from [another workspace]"
    );
    assert!(moved.get("body").is_none());
    // The application's records: A's switch shown, B's left out with its
    // hash, the refusal naming A beside B's project shown with that project
    // replaced, one naming nothing left out, the key's record shown.
    let app: Vec<&Value> = lines
        .iter()
        .filter(|v| v["type"] == "record" && v["chain"] == "app")
        .collect();
    let shown_a = app
        .iter()
        .find(|v| v["body"]["workspace"] == json!(r.a) && v["kind"] == "local_only")
        .expect("A's switch is shown");
    assert_eq!(shown_a["body"]["on"], true);
    let both = app
        .iter()
        .find(|v| v["redactedBody"]["workspace"] == json!(r.a))
        .expect("the record naming A and B's project");
    assert_eq!(
        both["redactedBody"]["projects"],
        json!(["p1", ANOTHER_PROJECT])
    );
    assert_eq!(
        app.iter().filter(|v| v["withheld"] == true).count(),
        2,
        "B's switch and the refusal naming no workspace"
    );
    assert!(app
        .iter()
        .filter(|v| v["withheld"] == true)
        .all(|v| v.get("body").is_none() && v["bodyHash"].is_string()));
    assert!(
        app.iter()
            .any(|v| v["kind"] == ledger_sign::KEY_KIND && v["body"]["fingerprint"] == json!(r.fp)),
        "the key's record is shown"
    );
    // The verifier lists what was replaced.
    let check = verify_text(&text, std::slice::from_ref(&r.fp)).unwrap();
    let p1 = check
        .chains
        .iter()
        .find(|c| c.name == "project:p1")
        .unwrap();
    assert_eq!(p1.redacted, [4]);
    let app = check.chains.iter().find(|c| c.name == "app").unwrap();
    assert_eq!(app.withheld, 2);
    // And B's own export holds nothing of A.
    let other = export_signed(&r.state, &r.b, 9_000).unwrap();
    for absent in [
        "Example Corp A",
        r.a.as_str(),
        "Branch refresh",
        "Example project",
        "project:p1",
        "SW-EXAMPLE",
    ] {
        assert!(!other.contains(absent), "{absent:?} is in B's export");
    }
    assert!(
        other.contains("SW-OTHER-CUSTOMER")
            && verify_text(&other, std::slice::from_ref(&r.fp))
                .unwrap()
                .ok()
    );
}

#[test]
fn a_tampered_record_is_named() {
    let r = rig();
    let text = export_signed(&r.state, &r.a, 9_000).unwrap();
    // A project's record changed.
    let mut lines = lines_of(&text);
    record(&mut lines, "project:p1", 2)["body"]["reply"] = json!("Something else");
    let (code, words) = run_with(&text_of(&lines), &["--key", &r.fp]);
    assert_eq!(code, 1, "{words}");
    assert!(
        words.contains(
            "project:p1: BROKEN at record 2: the body is not the one the chain holds the hash of"
        ),
        "{words}"
    );
    assert!(words.contains("project:p2: Intact"), "{words}");
    // A redacted body changed.
    let mut lines = lines_of(&text);
    record(&mut lines, "project:p1", 4)["redactedBody"]["note"] = json!("moved from nowhere");
    let check = verify_text(&text_of(&lines), std::slice::from_ref(&r.fp)).unwrap();
    let p1 = check
        .chains
        .iter()
        .find(|c| c.name == "project:p1")
        .unwrap();
    assert_eq!(p1.export, Some(ExportProblem::Redaction { seq: 4 }));
    let (code, words) = run_with(&text_of(&lines), &["--key", &r.fp]);
    assert_eq!(code, 1);
    assert!(
        words.contains(
            "project:p1: NOT INTACT: record 4's redacted content is not what the export signed"
        ),
        "{words}"
    );
    // A body the export kept, left out as if it were another workspace's.
    let mut lines = lines_of(&text);
    let line = record(&mut lines, "project:p2", 1);
    line.as_object_mut().unwrap().remove("body");
    line["withheld"] = json!(true);
    let (code, words) = run_with(&text_of(&lines), &["--key", &r.fp]);
    assert_eq!(code, 1);
    assert!(words.contains("project:p2: NOT INTACT: record 1 is in the file without its content, which the export did not leave out"), "{words}");
    // A record left out has its fields still chained: a changed kind is named.
    let mut lines = lines_of(&text);
    let seq = lines
        .iter()
        .find(|v| v["chain"] == "app" && v["withheld"] == true)
        .unwrap()["seq"]
        .as_i64()
        .unwrap();
    record(&mut lines, "app", seq)["kind"] = json!("note");
    let (code, words) = run_with(&text_of(&lines), &["--key", &r.fp]);
    assert_eq!(code, 1);
    assert!(
        words.contains(&format!(
            "app: BROKEN at record {seq}: the record is not the one its hash was made from"
        )),
        "{words}"
    );
    // The header's list of what was left out, moved: its signature fails.
    let mut lines = lines_of(&text);
    lines[0]["heads"][2]["withheld"] = json!([]);
    let (code, words) = run_with(&text_of(&lines), &["--key", &r.fp]);
    assert_eq!(code, 1);
    assert!(
        words.contains("the signature of the file's first line does not verify"),
        "{words}"
    );
}

#[test]
fn an_unknown_workspace_exports_nothing() {
    let r = rig();
    assert!(export_signed(&r.state, "no-such-workspace", 9_000)
        .unwrap_err()
        .contains("no longer exists"));
}

#[test]
fn names_are_replaced_whole_and_never_inside_this_workspaces_own() {
    let r = rig();
    let conn = r.state.db.lock().unwrap();
    let s = scope(&conn, &r.a).unwrap();
    assert_eq!(
        redact_text("p30 and p3 and xp3 and p3-old", &s).as_deref(),
        Some("p30 and [another project] and xp3 and p3-old")
    );
    assert_eq!(
        redact_text("EXAMPLE CORP B, example corp b.", &s).as_deref(),
        Some("[another workspace], [another workspace].")
    );
    assert_eq!(redact_text("nothing of another here", &s), None);
    drop(conn);
    // Another workspace named inside this one's own name is left there.
    let conn = r.state.db.lock().unwrap();
    crate::workspaces::rename(&conn, &r.b, "Corp").unwrap();
    let s = scope(&conn, &r.a).unwrap();
    assert_eq!(
        redact_text("Example Corp A, and Corp alone", &s).as_deref(),
        Some("Example Corp A, and [another workspace] alone")
    );
}

/// Another customer's name as the first part of a host's name, and round
/// one of this workspace's own, is replaced as well.
#[test]
fn another_workspaces_name_inside_a_longer_one_is_replaced() {
    let r = rig();
    let conn = r.state.db.lock().unwrap();
    crate::workspaces::rename(&conn, &r.a, "Core").unwrap();
    crate::workspaces::rename(&conn, &r.b, "Core Bank").unwrap();
    let s = scope(&conn, &r.a).unwrap();
    assert_eq!(
        redact_text("Core, CORE BANK-FW1 and Core Bank", &s).as_deref(),
        Some("Core, [another workspace]-FW1 and [another workspace]")
    );
}

/// A project's own export is handed over as a workspace's is: what the
/// application's chain holds of another customer stays out of it.
#[test]
fn a_projects_export_withholds_what_the_application_recorded_of_others() {
    let r = rig();
    let text = export_project_signed(&r.state, "p1", 9_000).unwrap();
    let lines = lines_of(&text);
    assert_eq!(lines[0]["chains"], json!(["project:p1", "app"]));
    assert!(!text.contains("Wireless survey opened"), "{text}");
    assert!(!text.contains(&r.b), "{text}");
    assert!(lines
        .iter()
        .any(|l| l["chain"] == "app" && l["withheld"] == true));
    // Its own are whole, and the file still verifies.
    assert!(lines
        .iter()
        .any(|l| l["chain"] == "project:p1" && l.get("body").is_some()));
    let (code, said) = run_with(&text, &["--key", &r.fp]);
    assert_eq!(code, 0, "{said}");
    assert!(export_project_signed(&r.state, "gone", 9_000).is_err());
}
