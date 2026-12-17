//! Local only per workspace: on while this computer's switch or the open
//! project's workspace's is, followed by the bridge, its proxy's marker and
//! the audit log as projects are opened, and held by every call from its
//! start to its end.

use std::path::Path;
use std::sync::Arc;

use corelens_mcp::bridge::{self, Client};
use corelens_mcp::{Backend, BoxFuture, Outcome};
use serde_json::{json, Value};

use super::*;
use crate::workspace_settings::{self, LOCAL_ONLY};

/// Two customers' workspaces: A local only, B not, both letting assistants
/// use Corelens over the bridge. The fixture's project `p1` (one switch,
/// its login saved) is in A, and is open; a copy of it, `p2`, is in B.
pub(crate) struct Two {
    pub state: AppState,
    pub a: String,
    pub b: String,
}

pub(crate) fn two_workspaces() -> Two {
    let state = super::roundtrip::app_state_as("SW1", true);
    let (a, b) = {
        let conn = state.db.lock().unwrap();
        let a = crate::workspaces::create(&conn, "Example Corp").unwrap().id;
        let b = crate::workspaces::create(&conn, "Other Org").unwrap().id;
        crate::workspaces::move_project(&conn, "p1", &a).unwrap();
        let mut copy = db::load_project(&conn, "p1").unwrap().unwrap();
        copy.meta.id = "p2".into();
        copy.meta.name = "Another project".into();
        db::save_project_into(&conn, &copy, None, Some(&b)).unwrap();
        workspace_settings::set(&conn, &a, LOCAL_ONLY, Some("1")).unwrap();
        for w in [&a, &b] {
            workspace_settings::set(&conn, w, workspace_settings::MCP_ALLOWED, Some("1")).unwrap();
        }
        (a, b)
    };
    open(&state, Some("p1"));
    Two { state, a, b }
}

/// The window opens a project, or goes back to the start screen.
pub(crate) fn open(state: &AppState, project: Option<&str>) {
    crate::commands::open_in(state, project.map(Into::into), || {}).unwrap();
}

/// An app that answers every call the bridge brings it.
struct Answering;

impl Backend for Answering {
    fn call<'a>(
        &'a self,
        tool: &'a str,
        _arguments: Value,
        _client: Option<&'a str>,
    ) -> BoxFuture<'a, Outcome> {
        Box::pin(async move { Outcome::ok(format!("answered {tool}")) })
    }
}

fn rows(state: &AppState) -> Vec<audit::Entry> {
    let conn = state.db.lock().unwrap();
    let mut stmt = conn.prepare("SELECT project_id, arguments, result FROM mcp_audit WHERE tool = 'local_only' ORDER BY id").unwrap();
    stmt.query_map([], |r| {
        Ok(audit::Entry {
            project_id: r.get(0)?,
            arguments: r.get(1)?,
            result: r.get(2)?,
            ..Default::default()
        })
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn app_settings(state: &AppState) -> std::collections::HashMap<String, String> {
    db::all_settings(&state.db.lock().unwrap()).unwrap()
}

/// What `set_open_project` does around the opening itself, with the
/// marker in `dir` and the listener in `mcp`.
async fn switch(state: &AppState, mcp: &McpState, dir: &Path, to: Option<&str>) {
    let follow = {
        let _switching = local_only_switching();
        let before = Scope::now(state);
        open(state, to);
        let after = Scope::now(state);
        local_only_noted(state, dir, Cause::Opened, &before, &after)
    };
    if follow {
        follow_settings(
            mcp,
            state,
            super::roundtrip::own_endpoint(dir),
            Arc::new(Answering),
        )
        .await;
    }
}

/// With A local only and B not, opening A refuses Anthropic, stops the
/// bridge and writes the proxy's marker; opening B allows Anthropic again,
/// removes the marker and starts the bridge again because its own switch
/// is on. Each opening that turns local only on or off is one row in the
/// audit log, kept with that project; one that changes nothing is none.
/// This computer's settings are never written.
#[tokio::test(flavor = "multi_thread")]
async fn opening_a_local_only_workspace_stops_the_bridge_and_opening_another_starts_it_again() {
    let t = two_workspaces();
    let dir = tempfile::tempdir().unwrap();
    let marker = super::roundtrip::own_endpoint(dir.path()).local_only_file;
    let client = Client {
        endpoint: super::roundtrip::own_endpoint(dir.path()),
    };
    let mcp = McpState::default();
    {
        let conn = t.state.db.lock().unwrap();
        for (k, v) in [
            (SETTING, "1"),
            ("aiChatEnabled", "1"),
            ("aiProvider", "anthropic"),
        ] {
            db::set_setting(&conn, k, Some(v)).unwrap();
        }
    }
    let kept = app_settings(&t.state);
    let anthropic =
        |state: &AppState| crate::ai::not_local(&crate::ai::current(state), "anthropic");
    let listening = |mcp: &McpState| {
        mcp.listening
            .try_lock()
            .map(|l| l.is_some())
            .unwrap_or(false)
    };

    // The window starts on the start screen, where this computer's switch
    // alone counts: off, so the bridge listens.
    open(&t.state, None);
    follow_settings(
        &mcp,
        &t.state,
        super::roundtrip::own_endpoint(dir.path()),
        Arc::new(Answering),
    )
    .await;
    assert!(listening(&mcp) && !marker.exists());
    assert_eq!(
        client.call("get_device", json!({}), None).await,
        Outcome::ok("answered get_device")
    );

    // B: nothing changes, nothing is written.
    switch(&t.state, &mcp, dir.path(), Some("p2")).await;
    assert!(anthropic(&t.state).is_none(), "B is not local only");
    assert!(listening(&mcp) && !marker.exists());
    assert!(rows(&t.state).is_empty());

    // A.
    switch(&t.state, &mcp, dir.path(), Some("p1")).await;
    let why = anthropic(&t.state).expect("A refuses Anthropic");
    assert!(
        why.contains("for the workspace of the project open") && why.contains("Nothing was sent"),
        "{why}"
    );
    assert!(!listening(&mcp), "the bridge is stopped");
    assert!(marker.exists(), "the proxy's marker is written");
    assert_eq!(
        client.call("get_device", json!({}), None).await,
        Outcome::error(bridge::LOCAL_ONLY),
        "the proxy refuses without reaching for the app"
    );
    let r = rows(&t.state);
    assert_eq!(r.len(), 1, "one row for the opening");
    assert_eq!(
        (r[0].project_id.as_deref(), r[0].arguments.as_str()),
        (Some("p1"), "on")
    );
    assert!(
        r[0].result.contains("Example Corp") && !r[0].result.contains("Other Org"),
        "{}",
        r[0].result
    );

    // B again, straight from A.
    switch(&t.state, &mcp, dir.path(), Some("p2")).await;
    assert!(anthropic(&t.state).is_none(), "B allows Anthropic");
    assert!(!marker.exists(), "the marker is gone");
    assert!(
        listening(&mcp),
        "the bridge is back, its own switch being on"
    );
    assert_eq!(
        client.call("get_device", json!({}), None).await,
        Outcome::ok("answered get_device")
    );
    let r = rows(&t.state);
    assert_eq!(r.len(), 2, "one row for the switch");
    assert_eq!(
        (r[1].project_id.as_deref(), r[1].arguments.as_str()),
        (Some("p2"), "off")
    );
    assert!(
        r[1].result.contains("Other Org") && !r[1].result.contains("Example Corp"),
        "{}",
        r[1].result
    );

    // A, then the start screen: on, then off, kept with A's project.
    switch(&t.state, &mcp, dir.path(), Some("p1")).await;
    switch(&t.state, &mcp, dir.path(), None).await;
    let r = rows(&t.state);
    assert_eq!(r.len(), 4);
    assert_eq!(
        (r[3].project_id.as_deref(), r[3].arguments.as_str()),
        (Some("p1"), "off")
    );
    assert!(
        listening(&mcp) && !marker.exists() && anthropic(&t.state).is_none(),
        "the start screen follows this computer's switch"
    );

    // With the bridge's own switch off, leaving A does not start it.
    switch(&t.state, &mcp, dir.path(), Some("p1")).await;
    db::set_setting(&t.state.db.lock().unwrap(), SETTING, None).unwrap();
    switch(&t.state, &mcp, dir.path(), Some("p2")).await;
    assert!(!listening(&mcp) && !marker.exists());

    let mut now = app_settings(&t.state);
    now.remove(SETTING);
    let mut then = kept.clone();
    then.remove(SETTING);
    assert_eq!(now, then, "no opening wrote this computer's settings");
    assert_eq!(
        app_settings(&t.state).get("aiProvider").map(String::as_str),
        Some("anthropic")
    );
    assert!(!app_settings(&t.state).contains_key("aiLocalOnly"));
}

/// This computer's switch holds in every workspace: B is local only while
/// it is on, and the start screen too. A's switch turned off leaves it on
/// while this computer's is.
#[test]
fn either_switch_is_enough() {
    let t = two_workspaces();
    let on = |state: &AppState| Scope::now(state).local_only;
    assert_eq!(
        on(&t.state),
        crate::ai::LocalOnly {
            app: false,
            workspace: true
        }
    );
    open(&t.state, Some("p2"));
    assert!(!on(&t.state).on());
    open(&t.state, None);
    assert!(
        !on(&t.state).on(),
        "the start screen: this computer's switch alone"
    );
    db::set_setting(&t.state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
    for p in [None, Some("p1"), Some("p2")] {
        open(&t.state, p);
        assert!(on(&t.state).on(), "{p:?}");
        assert!(refusal(&t.state, "get_device").is_some(), "{p:?}");
    }
    open(&t.state, Some("p1"));
    workspace_settings::set(&t.state.db.lock().unwrap(), &t.a, LOCAL_ONLY, None).unwrap();
    assert_eq!(
        on(&t.state),
        crate::ai::LocalOnly {
            app: true,
            workspace: false
        }
    );
    db::set_setting(&t.state.db.lock().unwrap(), "aiLocalOnly", None).unwrap();
    assert!(!on(&t.state).on() && refusal(&t.state, "get_device").is_none());
}

/// The rows each kind of change is written as: a switch turned is a row
/// whatever it changes; an opening or a move only where it turns local
/// only on or off. A workspace's switch turned from the start screen
/// changes nothing that holds there, and is no row.
#[test]
fn each_change_is_one_row_or_none() {
    let t = two_workspaces();
    let dir = tempfile::tempdir().unwrap();
    let change = |cause: Cause, f: &dyn Fn()| {
        let before = Scope::now(&t.state);
        f();
        let after = Scope::now(&t.state);
        local_only_noted(&t.state, dir.path(), cause, &before, &after)
    };
    let set_ws = |ws: &str, v: Option<&str>| {
        workspace_settings::set(&t.state.db.lock().unwrap(), ws, LOCAL_ONLY, v).unwrap()
    };
    let set_app =
        |v: Option<&str>| db::set_setting(&t.state.db.lock().unwrap(), "aiLocalOnly", v).unwrap();

    // A open. This computer's switch on: a row, though nothing changes.
    assert!(!change(Cause::App, &|| set_app(Some("1"))));
    assert_eq!(rows(&t.state).len(), 1);
    assert_eq!(
        rows(&t.state)[0].project_id,
        None,
        "this computer's switch is every workspace's"
    );
    // A's own switch off: a row, kept with A's project; still on.
    assert!(!change(Cause::Workspace, &|| set_ws(&t.a, None)));
    let r = rows(&t.state);
    assert_eq!(r.len(), 2);
    assert_eq!(
        (r[1].project_id.as_deref(), r[1].arguments.as_str()),
        (Some("p1"), "off")
    );
    assert!(
        r[1].result.contains("stays on for every workspace"),
        "{}",
        r[1].result
    );
    // This computer's off: now off, a row.
    assert!(change(Cause::App, &|| set_app(None)));
    assert_eq!(rows(&t.state).len(), 3);
    assert!(rows(&t.state)[2]
        .result
        .starts_with("Local only turned off for every workspace:"));
    // A's on again: on, a row.
    assert!(change(Cause::Workspace, &|| set_ws(&t.a, Some("1"))));
    assert_eq!(rows(&t.state).len(), 4);
    // The open project moved to B: off, a row naming B.
    assert!(change(Cause::Moved, &|| crate::commands::move_in(
        &t.state,
        "p1",
        t.b.clone()
    )
    .unwrap()));
    let r = rows(&t.state);
    assert_eq!(r.len(), 5);
    assert!(
        r[4].result.contains("moved to workspace Other Org") && r[4].arguments == "off",
        "{}",
        r[4].result
    );
    // The start screen: A's switch turned changes nothing here.
    open(&t.state, None);
    assert!(!change(Cause::Workspace, &|| set_ws(&t.a, None)));
    assert_eq!(rows(&t.state).len(), 5);
    // Opening with nothing changed: no row.
    assert!(!change(Cause::Opened, &|| open(&t.state, Some("p2"))));
    assert_eq!(rows(&t.state).len(), 5);
}

/// The host a test's calls go through, with what the window is told as
/// each call starts.
fn host<'a>(
    state: &'a AppState,
    source: Source,
    emit: &'a (dyn Fn(&Activity) + Send + Sync),
) -> Host<'a> {
    static NO_CHANGE: fn(&changes::Change) = |_| {};
    Host {
        state,
        templates: None,
        ssh_port: 9,
        emit,
        changes: None,
        emit_change: &NO_CHANGE,
        source,
        app: None,
    }
}

fn bridge_source() -> Source {
    Source::Mcp {
        client: Some("test".into()),
    }
}

/// The last call written down for `tool`.
fn last_call(state: &AppState, tool: &str) -> audit::Entry {
    let conn = state.db.lock().unwrap();
    audit::list(&conn, None, 500)
        .unwrap()
        .into_iter()
        .find(|e| e.tool == tool)
        .unwrap()
}

/// A bridge call while the open project's workspace is local only is
/// refused at once, before the tool, and written down with that project;
/// the same call in B is answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_bridge_call_in_a_local_only_workspace_is_refused_before_the_tool() {
    let t = two_workspaces();
    let started = std::sync::atomic::AtomicUsize::new(0);
    let emit = |a: &Activity| {
        if a.running {
            started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    };
    let out = execute(
        &host(&t.state, bridge_source(), &emit),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(
        out.is_error && out.text == bridge::LOCAL_ONLY,
        "{}",
        out.text
    );
    assert_eq!(
        started.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the tool never started"
    );
    assert_eq!(
        last_call(&t.state, "get_device").project_id.as_deref(),
        Some("p1")
    );
    open(&t.state, Some("p2"));
    let out = execute(
        &host(&t.state, bridge_source(), &emit),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(!out.is_error && out.text.contains("SW1"), "{}", out.text);
}

/// A switch in the middle of a call drops what the call found: another
/// project opened, local only turned on, or turned off. What the client is
/// handed says it was refused, and the audit log records it so, under the
/// project the call began in. A call nothing happens to is answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_switch_in_the_middle_of_a_call_drops_its_result() {
    let t = two_workspaces();
    let ws_switch = |ws: &str, on: bool| {
        workspace_settings::set(
            &t.state.db.lock().unwrap(),
            ws,
            LOCAL_ONLY,
            on.then_some("1"),
        )
        .unwrap()
    };

    // In B, nothing happens: answered.
    open(&t.state, Some("p2"));
    let quiet = |_: &Activity| {};
    let out = execute(
        &host(&t.state, bridge_source(), &quiet),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(!out.is_error && out.text.contains("SW1"), "{}", out.text);

    // In B, A opened while the call runs.
    let to_a = |a: &Activity| {
        if a.running {
            open(&t.state, Some("p1"));
        }
    };
    let out = execute(
        &host(&t.state, bridge_source(), &to_a),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert_eq!(
        out,
        Outcome::error(bridge::OPEN_CHANGED),
        "over the bridge, what is open changed"
    );
    let row = last_call(&t.state, "get_device");
    assert_eq!(
        (row.project_id.as_deref(), row.outcome.as_str()),
        (Some("p2"), "refused")
    );
    assert!(
        row.result == bridge::OPEN_CHANGED && !row.result.contains("SW1"),
        "{}",
        row.result
    );

    // In B, B's local only turned on while the call runs.
    open(&t.state, Some("p2"));
    let b_on = |a: &Activity| {
        if a.running {
            ws_switch(&t.b, true);
        }
    };
    let out = execute(
        &host(&t.state, bridge_source(), &b_on),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(
        out.is_error && out.text == bridge::LOCAL_ONLY,
        "{}",
        out.text
    );

    // The chat's call in A (it runs on Ollama on this computer there), with
    // A's local only turned off while it runs.
    ws_switch(&t.b, false);
    open(&t.state, Some("p1"));
    let a_off = |a: &Activity| {
        if a.running {
            ws_switch(&t.a, false);
        }
    };
    let chat = Source::Chat {
        provider: "ollama".into(),
        model: "qwen3".into(),
    };
    let out = execute(
        &host(&t.state, chat.clone(), &a_off),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(
        out.is_error && out.text.starts_with("Refused: local only was turned off"),
        "{}",
        out.text
    );

    // The chat's call in A with local only turned on while it runs: the
    // chat is told in its own words, not the bridge's.
    ws_switch(&t.a, false);
    let a_on = |a: &Activity| {
        if a.running {
            ws_switch(&t.a, true);
        }
    };
    let out = execute(
        &host(&t.state, chat.clone(), &a_on),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(
        out.is_error && out.text.starts_with("Refused: local only was turned on"),
        "{}",
        out.text
    );
    assert!(
        !out.text.contains("bridge") && !out.text.contains("Corelens Desktop AI"),
        "{}",
        out.text
    );

    // A different project's data is never in what a dropped call hands back.
    ws_switch(&t.a, true);
    let to_b = |a: &Activity| {
        if a.running {
            open(&t.state, Some("p2"));
        }
    };
    let out = execute(
        &host(&t.state, chat, &to_b),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(
        out.is_error
            && out
                .text
                .starts_with("Refused: the project open in Corelens changed"),
        "{}",
        out.text
    );
}

/// Over the bridge, local only is asked first and the workspace's own
/// switch after it: a workspace that is local only and keeps assistants
/// out refuses as local only, the status included, since nothing reaches
/// an outside assistant then. With local only off, the workspace that
/// keeps assistants out refuses every call but `corelens_status`, which
/// says why. Neither holds the in-app chat on a model on this computer.
#[tokio::test(flavor = "multi_thread")]
async fn over_the_bridge_local_only_is_asked_before_the_workspace_s_switch() {
    let t = two_workspaces();
    workspace_settings::set(
        &t.state.db.lock().unwrap(),
        &t.a,
        workspace_settings::MCP_ALLOWED,
        None,
    )
    .unwrap();
    let quiet = |_: &Activity| {};
    for tool in ["get_device", "corelens_status"] {
        let out = execute(
            &host(&t.state, bridge_source(), &quiet),
            tool,
            json!({ "target": "SW1" }),
        )
        .await;
        assert_eq!(
            out,
            Outcome::error(bridge::LOCAL_ONLY),
            "{tool}: local only first"
        );
    }
    workspace_settings::set(&t.state.db.lock().unwrap(), &t.a, LOCAL_ONLY, None).unwrap();
    let out = execute(
        &host(&t.state, bridge_source(), &quiet),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert_eq!(
        out,
        Outcome::error(bridge::NOT_ALLOWED),
        "then the workspace's switch"
    );
    let status = execute(
        &host(&t.state, bridge_source(), &quiet),
        "corelens_status",
        json!({}),
    )
    .await;
    assert_eq!(
        status,
        Outcome::ok(bridge::STATUS_NOT_ALLOWED),
        "the status still answers, naming nothing of the project"
    );
    let chat = Source::Chat {
        provider: "ollama".into(),
        model: "qwen3".into(),
    };
    let out = execute(
        &host(&t.state, chat, &quiet),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(
        !out.is_error && out.text.contains("SW1"),
        "the chat is not held by the bridge's switch: {}",
        out.text
    );
}

/// One snapshot covers all four: a bridge call whose workspace stops
/// letting assistants in while it runs is dropped as one whose project
/// changed is, while a chat call over the same switch is answered.
#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_switch_turned_during_a_call_drops_only_a_bridge_call() {
    let t = two_workspaces();
    open(&t.state, Some("p2"));
    let b_out = |a: &Activity| {
        if a.running {
            workspace_settings::set(
                &t.state.db.lock().unwrap(),
                &t.b,
                workspace_settings::MCP_ALLOWED,
                None,
            )
            .unwrap();
        }
    };
    let out = execute(
        &host(&t.state, bridge_source(), &b_out),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert_eq!(out, Outcome::error(bridge::OPEN_CHANGED));
    let why = ledger::records(&t.state.db.lock().unwrap(), &ledger::project_chain("p2"))
        .unwrap()
        .into_iter()
        .rev()
        .find(|r| r.1 == "refused")
        .map(|r| r.3["why"].clone());
    assert_eq!(why, Some(json!("what is open changed during the call")));
    let b_in = |a: &Activity| {
        if a.running {
            workspace_settings::set(
                &t.state.db.lock().unwrap(),
                &t.b,
                workspace_settings::MCP_ALLOWED,
                Some("1"),
            )
            .unwrap();
        }
    };
    let chat = Source::Chat {
        provider: "ollama".into(),
        model: "qwen3".into(),
    };
    let out = execute(
        &host(&t.state, chat, &b_in),
        "get_device",
        json!({ "target": "SW1" }),
    )
    .await;
    assert!(!out.is_error && out.text.contains("SW1"), "{}", out.text);
}

/// A change is read only from the project it belongs to: its id, kept by
/// an assistant from a workspace it was let into before, does not reach
/// that change from another project, where the change's workspace may now
/// keep assistants out or be local only.
#[tokio::test(flavor = "multi_thread")]
async fn get_change_status_answers_only_about_a_change_of_the_open_project() {
    let t = two_workspaces();
    {
        let conn = t.state.db.lock().unwrap();
        workspace_settings::set(&conn, &t.a, LOCAL_ONLY, None).unwrap();
        workspace_settings::set(&conn, &t.b, LOCAL_ONLY, Some("1")).unwrap();
        workspace_settings::set(&conn, &t.b, workspace_settings::MCP_ALLOWED, None).unwrap();
        // Made now, so that no clearing of old records takes it away.
        let at = now_ms();
        let of_b: changes::Change = serde_json::from_value(json!({
            "id": "chg-of-b", "projectId": "p2", "kind": "change", "source": "mcp", "proposer": "test", "reason": "reason-of-the-other-project",
            "createdMs": at, "deadlineMs": at + 1, "status": "done", "decidedMs": at + 1, "decidedBy": "operator", "note": "note-of-the-other-project", "targets": []
        }))
        .unwrap();
        changes::store::put(&conn, &of_b).unwrap();
    }
    open(&t.state, Some("p1"));
    let quiet = |_: &Activity| {};
    let out = execute(
        &host(&t.state, bridge_source(), &quiet),
        "get_change_status",
        json!({ "change_id": "chg-of-b" }),
    )
    .await;
    assert!(out.is_error, "{}", out.text);
    assert!(
        !out.text.contains("note-of-the-other-project")
            && !out.text.contains("reason-of-the-other-project"),
        "{}",
        out.text
    );
    open(&t.state, Some("p2"));
    workspace_settings::set(&t.state.db.lock().unwrap(), &t.b, LOCAL_ONLY, None).unwrap();
    let chat = Source::Chat {
        provider: "ollama".into(),
        model: "qwen3".into(),
    };
    let out = execute(
        &host(&t.state, chat, &quiet),
        "get_change_status",
        json!({ "change_id": "chg-of-b" }),
    )
    .await;
    assert!(
        !out.is_error && out.text.contains("note-of-the-other-project"),
        "in its own project it is answered: {}",
        out.text
    );
}

/// A refusal the proxy gives while the window is closed is in the
/// application's chain after the next start: the tool, the client and the
/// time the proxy gave it, and nothing of what was asked. A file cut off
/// where its proxy stopped is taken all the same, the line it could not
/// read counted, and every file is taken once.
#[tokio::test(flavor = "multi_thread")]
async fn refusals_the_proxy_gave_while_the_window_was_closed_are_recorded_at_the_next_start() {
    let state = super::roundtrip::app_state_as("SW1", true);
    let dir = tempfile::tempdir().unwrap();
    let endpoint = super::roundtrip::own_endpoint(dir.path());
    std::fs::write(&endpoint.local_only_file, b"local only\n").unwrap();
    let client = Client {
        endpoint: endpoint.clone(),
    };
    let out = client
        .call(
            "get_device",
            json!({ "target": "SECRET-HOST-1" }),
            Some("an assistant"),
        )
        .await;
    assert_eq!(out, Outcome::error(bridge::LOCAL_ONLY));
    // Another proxy, stopped in the middle of a line.
    let line = json!({ "atMs": 5, "tool": "list_devices", "client": null, "why": corelens_mcp::refusals::LOCAL_ONLY }).to_string();
    std::fs::write(
        endpoint.refusals_dir.join("1-1.jsonl"),
        format!("{line}\n{{\"atMs\": 6, \"tool\": \"get_dev"),
    )
    .unwrap();

    assert_eq!(
        take_proxy_refusals(&state, dir.path()),
        2,
        "both files taken"
    );
    let records = ledger::records(&state.db.lock().unwrap(), ledger::APP_CHAIN).unwrap();
    let refused: Vec<&Value> = records
        .iter()
        .filter(|r| r.1 == "refused")
        .map(|r| &r.3)
        .collect();
    let mut tools: Vec<&str> = refused.iter().filter_map(|r| r["tool"].as_str()).collect();
    tools.sort();
    assert_eq!(tools, ["get_device", "list_devices"]);
    let asked = refused.iter().find(|r| r["tool"] == "get_device").unwrap();
    assert_eq!(
        (
            asked["why"].as_str(),
            asked["client"].as_str(),
            asked["by"].as_str()
        ),
        (
            Some(corelens_mcp::refusals::LOCAL_ONLY),
            Some("an assistant"),
            Some("the --mcp proxy")
        )
    );
    assert!(asked["refusedAtMs"].as_u64().is_some_and(|t| t > 0));
    let unread: Vec<&Value> = records
        .iter()
        .filter(|r| r.1 == "refused.unread")
        .map(|r| &r.3)
        .collect();
    assert_eq!(unread.len(), 1);
    assert_eq!(
        (
            unread[0]["file"].as_str(),
            unread[0]["unreadLines"].as_u64()
        ),
        (Some("1-1.jsonl"), Some(1))
    );
    let text = records
        .iter()
        .map(|r| r.3.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!text.contains("SECRET-HOST-1"), "{text}");
    assert!(ledger::verify(&state.db.lock().unwrap(), ledger::APP_CHAIN)
        .unwrap()
        .broken
        .is_none());

    assert_eq!(
        take_proxy_refusals(&state, dir.path()),
        0,
        "nothing is taken twice"
    );
    assert_eq!(
        std::fs::read_dir(&endpoint.refusals_dir).unwrap().count(),
        0,
        "every file is gone"
    );
}

/// Agreeing to the chat inside a workspace that is local only is agreeing to
/// Ollama on this computer there; it never replaces what was agreed for the
/// provider chosen for the rest of the application.
#[test]
fn agreeing_in_a_local_only_workspace_keeps_the_application_s_agreement() {
    let t = two_workspaces();
    {
        let conn = t.state.db.lock().unwrap();
        for (k, v) in [
            ("aiChatEnabled", "1"),
            ("aiProvider", "anthropic"),
            ("aiChatAgreed", "anthropic"),
        ] {
            db::set_setting(&conn, k, Some(v)).unwrap();
        }
    }
    // In A (local only) the chat is on Ollama, which has not been agreed to.
    let there = crate::ai::current(&t.state);
    assert!(
        there.local_only && there.provider == "ollama" && !there.agreed,
        "{there:?}"
    );
    let named = crate::ai::agreement(&there);
    let after = crate::ai::set_setting(&t.state, "aiChatAgreed".into(), Some(named)).unwrap();
    assert!(after.agreed, "agreed in the workspace");
    assert_eq!(
        app_settings(&t.state)
            .get("aiChatAgreed")
            .map(String::as_str),
        Some("anthropic"),
        "the application's agreement is not overwritten"
    );

    // In B the provider chosen for the application is still agreed to.
    open(&t.state, Some("p2"));
    let here = crate::ai::current(&t.state);
    assert!(
        !here.local_only && here.provider == "anthropic" && here.agreed,
        "{here:?}"
    );

    // Back in A the agreement to Ollama there still holds, and turning the
    // chat off asks again in both.
    open(&t.state, Some("p1"));
    assert!(crate::ai::current(&t.state).agreed);
    crate::ai::set_setting(&t.state, "aiChatEnabled".into(), None).unwrap();
    crate::ai::set_setting(&t.state, "aiChatEnabled".into(), Some("1".into())).unwrap();
    assert!(
        !crate::ai::current(&t.state).agreed,
        "asked again in the workspace"
    );
    open(&t.state, Some("p2"));
    assert!(
        !crate::ai::current(&t.state).agreed,
        "asked again in the rest of the application"
    );
}

/// A policy read again (as Settings does each time it opens) that now
/// turns the bridge off stops a bridge already listening.
#[tokio::test(flavor = "multi_thread")]
async fn a_policy_read_again_that_turns_the_bridge_off_stops_it() {
    use crate::policy::{Layer, Raw, Source};
    struct BridgeOff;
    impl Source for BridgeOff {
        fn layers(&self) -> Vec<Layer> {
            let mut values = std::collections::BTreeMap::new();
            values.insert("mcpBridge".to_string(), Raw::Str("off".into()));
            vec![Layer {
                origin: "/etc/corelens-desktop-ai/policy.json".into(),
                values: Ok(Some(values)),
            }]
        }
    }
    let state = super::roundtrip::app_state_as("SW1", true);
    {
        let conn = state.db.lock().unwrap();
        db::set_setting(&conn, SETTING, Some("1")).unwrap();
    }
    open(&state, None);
    let dir = tempfile::tempdir().unwrap();
    let mcp = McpState::default();
    crate::policy::hold_for_test(json!({}));
    follow_settings(
        &mcp,
        &state,
        super::roundtrip::own_endpoint(dir.path()),
        Arc::new(Answering),
    )
    .await;
    assert!(mcp.listening.lock().await.is_some(), "listening");
    let p = crate::policy::reread(
        &BridgeOff,
        &mcp,
        &state,
        super::roundtrip::own_endpoint(dir.path()),
        Arc::new(Answering),
    )
    .await;
    assert!(p.mcp_bridge_off);
    assert!(mcp.listening.lock().await.is_none(), "stopped");
}
