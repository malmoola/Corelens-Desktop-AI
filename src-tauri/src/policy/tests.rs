//! An administrator's policy: read from layers given here, never from
//! this computer's registry or files, and held on the test's own thread.

use std::collections::BTreeMap;

use serde_json::json;

use super::sources::{file_layer, from_json, from_plist, MAC_DOMAIN, REGISTRY_PATH};
use super::*;
use crate::licence::Action;

/// Layers as a test names them.
struct Given(Vec<Layer>);

impl Source for Given {
    fn layers(&self) -> Vec<Layer> {
        self.0.clone()
    }
}

fn layer(origin: &str, json: serde_json::Value) -> Layer {
    Layer {
        origin: origin.into(),
        values: Ok(Some(from_json(&json.to_string()).unwrap())),
    }
}

const MACHINE: &str = "/etc/corelens-desktop-ai/policy.json";
const USER: &str = "/home/someone/.config/corelens-desktop-ai/policy.json";

/// The policy a machine layer alone sets, held for this thread.
fn with(json: serde_json::Value) -> Arc<Policy> {
    load_from(&Given(vec![layer(MACHINE, json)]))
}

fn none() -> Arc<Policy> {
    load_from(&Given(Vec::new()))
}

fn state() -> crate::commands::AppState {
    crate::mcp::roundtrip::app_state_as("SW1", true)
}

// ------------------------------------------------------------ reading

#[test]
fn nothing_set_is_nothing_managed() {
    let p = none();
    assert!(!p.managed());
    assert_eq!(*p, Policy::default());
    let p = load_from(&Given(vec![Layer {
        origin: MACHINE.into(),
        values: Ok(None),
    }]));
    assert!(!p.managed() && p.problems.is_empty());
    assert_eq!(p.looked, vec![MACHINE.to_string()]);
}

#[test]
fn every_key_is_read_and_its_origin_kept() {
    let p = with(json!({
        "aiMode": "local-only",
        "aiProviders": ["ollama", "local"],
        "updateCheck": "off",
        "telnet": "off",
        "changes": "off",
        "requireApprover": true,
        "auditSyslog": "tcp://syslog.example.test:6514",
        "sharedProjects": "off",
        "mcpBridge": "off",
    }));
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert_eq!(p.ai_mode, Some(AiMode::LocalOnly));
    assert_eq!(p.ai_providers, Some(vec!["ollama".into(), "local".into()]));
    assert!(p.update_check_off && p.telnet_off && p.changes_off);
    assert!(p.require_approver && p.shared_projects_off && p.mcp_bridge_off);
    assert_eq!(
        p.audit_syslog,
        Some(Syslog {
            host: "syslog.example.test".into(),
            port: 6514,
            transport: "tcp".into()
        })
    );
    assert_eq!(p.entries.len(), KEYS.len());
    assert!(p.entries.iter().all(|e| e.origin == MACHINE));
    let syslog = p.entries.iter().find(|e| e.key == "auditSyslog").unwrap();
    assert_eq!(syslog.value, "tcp://syslog.example.test:6514");
}

#[test]
fn registry_style_values_are_read_as_words_and_numbers() {
    // REG_DWORD 0 is off; REG_SZ carries words and a comma list.
    let mut values = BTreeMap::new();
    values.insert("telnet".to_string(), Raw::Int(0));
    values.insert("updateCheck".to_string(), Raw::Str("Off".into()));
    values.insert("requireApprover".to_string(), Raw::Int(1));
    values.insert(
        "aiProviders".to_string(),
        Raw::Str("anthropic, ollama".into()),
    );
    values.insert("mcpBridge".to_string(), Raw::Int(1));
    let p = load_from(&Given(vec![Layer {
        origin: format!(r"HKLM\{REGISTRY_PATH}"),
        values: Ok(Some(values)),
    }]));
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert!(p.telnet_off && p.update_check_off && p.require_approver);
    assert!(!p.mcp_bridge_off, "1 leaves the bridge to the person");
    assert_eq!(
        p.ai_providers,
        Some(vec!["anthropic".into(), "ollama".into()])
    );
    assert!(p.entries[0]
        .origin
        .starts_with(r"HKLM\SOFTWARE\Policies\Ritaj\Corelens Desktop AI"));
}

#[test]
fn a_managed_preferences_plist_is_read_whether_xml_or_binary() {
    let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>aiMode</key><string>off</string>
  <key>aiProviders</key><array><string>local</string></array>
  <key>requireApprover</key><true/>
  <key>telnet</key><integer>0</integer>
</dict></plist>"#;
    let read = from_plist(xml).unwrap();
    assert_eq!(read["aiMode"], Raw::Str("off".into()));
    assert_eq!(read["aiProviders"], Raw::List(vec!["local".into()]));
    assert_eq!(read["requireApprover"], Raw::Bool(true));
    assert_eq!(read["telnet"], Raw::Int(0));

    let value = plist::Value::from_reader(std::io::Cursor::new(&xml[..])).unwrap();
    let mut binary = Vec::new();
    value.to_writer_binary(&mut binary).unwrap();
    assert!(binary.starts_with(b"bplist"));
    assert_eq!(from_plist(&binary).unwrap(), read);

    assert!(from_plist(b"not a plist").is_err());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{MAC_DOMAIN}.plist"));
    std::fs::write(&path, &binary).unwrap();
    let p = load_from(&Given(vec![file_layer(&path, from_plist)]));
    assert!(p.ai_off() && p.telnet_off && p.require_approver);
}

#[test]
fn a_file_that_is_absent_is_nothing_and_one_unreadable_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let json = |b: &[u8]| from_json(&String::from_utf8_lossy(b));
    let absent = file_layer(&dir.path().join("policy.json"), json);
    assert_eq!(absent.values, Ok(None));

    let path = dir.path().join("broken.json");
    std::fs::write(&path, "{ aiMode: off").unwrap();
    let p = load_from(&Given(vec![file_layer(&path, json)]));
    assert!(p.ai_off(), "AI is off when the file cannot be read");
    assert!(p.changes_off, "and so are changes");
    assert!(
        p.problems[0].contains("could not be read")
            && p.problems[0].contains("AI and changes are off"),
        "{:?}",
        p.problems
    );
    assert!(permit(Action::AiChat).is_err() && permit(Action::Change).is_err());

    let p = load_from(&Given(vec![file_layer(
        &{
            let q = dir.path().join("array.json");
            std::fs::write(&q, "[1, 2]").unwrap();
            q
        },
        json,
    )]));
    assert!(p.ai_off() && p.changes_off);
}

#[test]
fn each_malformed_key_is_taken_at_its_strictest_and_says_so() {
    let p = with(json!({
        "aiMode": "sometimes",
        "aiProviders": ["anthropic", "someone-else"],
        "updateCheck": "weekly",
        "telnet": 7,
        "changes": "maybe",
        "requireApprover": "perhaps",
        "auditSyslog": "syslog.example.test",
        "sharedProjects": ["off"],
        "mcpBridge": null,
    }));
    assert!(p.ai_off());
    assert_eq!(p.ai_providers, Some(Vec::new()));
    assert!(p.update_check_off && p.telnet_off && p.changes_off);
    assert!(p.require_approver && p.shared_projects_off && p.mcp_bridge_off);
    assert_eq!(p.audit_syslog, None);
    assert_eq!(p.problems.len(), KEYS.len(), "{:?}", p.problems);
    assert!(p
        .problems
        .iter()
        .any(|m| m.contains("auditSyslog") && m.contains("changes are off")));
    assert!(p.problems.iter().all(|m| m.starts_with(MACHINE)));
}

#[test]
fn an_unknown_key_is_ignored_and_reported() {
    let p = with(json!({ "aiModes": "off" }));
    assert!(!p.managed());
    assert!(p.problems[0].contains("aiModes") && p.problems[0].contains("ignored"));
}

#[test]
fn a_user_layer_cannot_loosen_the_machine() {
    let p = load_from(&Given(vec![
        layer(
            MACHINE,
            json!({ "aiMode": "local-only", "aiProviders": ["ollama"], "telnet": "off", "changes": "off", "requireApprover": true, "auditSyslog": "udp://192.0.2.10:514" }),
        ),
        layer(
            USER,
            json!({ "aiMode": "allowed", "aiProviders": ["ollama", "openai"], "telnet": "on", "changes": "on", "requireApprover": false, "auditSyslog": "udp://198.51.100.7:514" }),
        ),
    ]));
    assert_eq!(p.ai_mode, Some(AiMode::LocalOnly));
    assert_eq!(p.ai_providers, Some(vec!["ollama".into()]));
    assert!(p.telnet_off && p.changes_off && p.require_approver);
    assert_eq!(p.audit_syslog.as_ref().unwrap().host, "192.0.2.10");
}

#[test]
fn a_user_layer_may_tighten_the_machine() {
    let p = load_from(&Given(vec![
        layer(
            MACHINE,
            json!({ "aiMode": "allowed", "aiProviders": ["ollama", "openai"] }),
        ),
        layer(
            USER,
            json!({ "aiMode": "off", "aiProviders": ["openai"], "updateCheck": "off" }),
        ),
    ]));
    assert!(p.ai_off());
    assert_eq!(p.ai_providers, Some(vec!["openai".into()]));
    assert!(p.update_check_off);
    let mode = p.entries.iter().find(|e| e.key == "aiMode").unwrap();
    assert_eq!(mode.origin, format!("{MACHINE} and {USER}"));
    let update = p.entries.iter().find(|e| e.key == "updateCheck").unwrap();
    assert_eq!(update.origin, USER);
}

// ------------------------------------------------------------ the gates

#[test]
fn ai_mode_off_refuses_every_ai_door_and_nothing_else() {
    let state = state();
    none();
    for a in [
        Action::AiChat,
        Action::AiTool,
        Action::Investigation,
        Action::LiveSession,
    ] {
        assert!(crate::licence::permit(&state, a).is_ok());
    }
    with(json!({ "aiMode": "off" }));
    for a in [
        Action::AiChat,
        Action::AiTool,
        Action::Investigation,
        Action::LiveSession,
    ] {
        let why = crate::licence::permit(&state, a).unwrap_err();
        assert!(
            why.contains("AI is turned off") && why.contains(MACHINE),
            "{why}"
        );
    }
    assert!(crate::licence::permit(&state, Action::Crawl).is_ok());
    assert!(crate::licence::permit(&state, Action::Change).is_ok());
}

#[test]
fn ai_mode_off_refuses_a_question_the_person_agreed_to() {
    let kept: std::collections::HashMap<String, String> =
        [("aiChatEnabled".to_string(), "1".to_string())].into();
    let mut s = crate::ai::settings_from(&kept, Default::default());
    s.agreed = true;
    none();
    assert!(crate::ai::may_send(&s).is_ok());
    with(json!({ "aiMode": "off" }));
    assert!(crate::ai::may_send(&s)
        .unwrap_err()
        .contains("AI is turned off"));
}

#[test]
fn ai_mode_local_only_holds_local_only_on_and_refuses_a_cloud_provider() {
    let state = state();
    none();
    {
        let conn = state.db.lock().unwrap();
        assert!(!crate::ai::local_only_in(&conn, None).on());
    }
    assert!(permit_provider("anthropic").is_ok());
    with(json!({ "aiMode": "local-only" }));
    {
        let conn = state.db.lock().unwrap();
        assert!(
            crate::ai::local_only_in(&conn, None).app,
            "local only is on, whatever the switch says"
        );
    }
    assert!(permit_provider("anthropic")
        .unwrap_err()
        .contains("only a model on this computer"));
    assert!(permit_provider("ollama").is_ok() && permit_provider("local").is_ok());
    // The switch cannot be turned off while managed; on stays allowed.
    let why = crate::ai::set_setting(&state, "aiLocalOnly".into(), None).unwrap_err();
    assert!(why.contains("local only stays on"), "{why}");
    assert!(crate::ai::set_setting(&state, "aiLocalOnly".into(), Some("1".into())).is_ok());
}

#[test]
fn ai_providers_limits_which_provider_a_question_goes_to() {
    let kept: std::collections::HashMap<String, String> = [
        ("aiChatEnabled".to_string(), "1".to_string()),
        ("aiProvider".to_string(), "openai".to_string()),
    ]
    .into();
    let mut s = crate::ai::settings_from(&kept, Default::default());
    s.agreed = true;
    none();
    assert!(crate::ai::may_send(&s).is_ok());
    with(json!({ "aiProviders": ["anthropic"] }));
    assert!(crate::ai::may_send(&s)
        .unwrap_err()
        .contains("OpenAI is not an allowed AI provider"));
    s.provider = "anthropic".into();
    assert!(crate::ai::may_send(&s).is_ok());
}

#[test]
fn the_ai_setters_refuse_what_the_policy_holds() {
    let state = state();
    none();
    assert!(crate::ai::set_setting(&state, "aiChatEnabled".into(), Some("1".into())).is_ok());
    assert!(crate::ai::set_setting(&state, "aiProvider".into(), Some("openai".into())).is_ok());
    with(json!({ "aiMode": "off" }));
    let why = crate::ai::set_setting(&state, "aiChatEnabled".into(), Some("1".into())).unwrap_err();
    assert!(why.contains("Managed") || why.contains("policy"), "{why}");
    // Turning it off is always taken.
    assert!(crate::ai::set_setting(&state, "aiChatEnabled".into(), None).is_ok());
    with(json!({ "aiProviders": ["anthropic"] }));
    assert!(crate::ai::set_setting(&state, "aiProvider".into(), Some("openai".into())).is_err());
    assert!(crate::ai::set_setting(&state, "aiProvider".into(), Some("anthropic".into())).is_ok());
}

#[test]
fn update_check_off_refuses_the_check_and_its_setting() {
    none();
    assert!(permit_update_check().is_ok());
    assert!(permit_setting("updateCheckOnStart", Some("1")).is_ok());
    with(json!({ "updateCheck": "off" }));
    assert!(permit_update_check().unwrap_err().contains("updates"));
    assert!(permit_setting("updateCheckOnStart", Some("1")).is_err());
    assert!(permit_setting("updateCheckOnStart", None).is_ok());
}

/// The same switch forbids going back to the version before: it asks the
/// same address and fetches an installer as an update does.
#[test]
fn update_check_off_refuses_going_back_too() {
    none();
    assert!(permit_going_back().is_ok());
    with(json!({ "updateCheck": "off" }));
    let why = permit_going_back().unwrap_err();
    assert!(
        why.starts_with("Going back to the previous version is turned off on this computer"),
        "{why}"
    );
    assert!(why.contains("updateCheck"), "names the key: {why}");
    none();
    assert!(permit_going_back().is_ok());
}

#[test]
fn telnet_off_refuses_a_session_and_a_crawl_over_it() {
    none();
    assert!(permit_telnet().is_ok());
    assert!(permit_transport(Some("telnet")).is_ok());
    with(json!({ "telnet": "off" }));
    assert!(permit_telnet()
        .unwrap_err()
        .contains("Telnet is turned off"));
    for word in ["telnet", "sshThenTelnet"] {
        assert!(permit_transport(Some(word)).is_err(), "{word}");
        assert!(
            permit_setting("scanTransport", Some(word)).is_err(),
            "{word}"
        );
    }
    assert!(permit_transport(Some("ssh")).is_ok() && permit_transport(None).is_ok());
}

#[test]
fn changes_off_refuses_proposing_and_applying() {
    let state = state();
    none();
    assert!(crate::licence::permit(&state, Action::Proposal).is_ok());
    assert!(crate::licence::permit(&state, Action::Change).is_ok());
    assert!(permit_changes().is_ok());
    with(json!({ "changes": "off" }));
    for a in [Action::Proposal, Action::Change] {
        let why = crate::licence::permit(&state, a).unwrap_err();
        assert!(
            why.contains("Changes to devices and controllers are turned off"),
            "{why}"
        );
    }
    assert!(permit_changes().is_err());
    assert!(permit_setting("aiMayChange.anthropic", Some("1")).is_err());
    assert!(crate::licence::permit(&state, Action::AiChat).is_ok());
}

#[test]
fn require_approver_needs_a_second_persons_name() {
    none();
    assert_eq!(second_approver("c-1", None, "alice").unwrap(), None);
    assert_eq!(take_approver("c-1"), None);
    with(json!({ "requireApprover": true }));
    assert!(second_approver("c-1", None, "alice")
        .unwrap_err()
        .contains("second person"));
    assert!(second_approver("c-1", Some("  "), "alice").is_err());
    assert!(second_approver("c-1", Some("Alice"), "alice")
        .unwrap_err()
        .contains("someone other"));
    assert!(second_approver("c-1", Some("EXAMPLE\\alice"), "alice").is_err());
    assert!(second_approver("c-1", Some("alice@example.test"), "EXAMPLE\\alice").is_err());
    assert!(second_approver("c-1", Some("two\nlines"), "alice").is_err());
    assert_eq!(
        second_approver("c-1", Some(" Bob Example "), "alice").unwrap(),
        Some("Bob Example".into())
    );
    assert_eq!(take_approver("c-1"), Some("Bob Example".into()));
    assert_eq!(take_approver("c-1"), None, "taken once");
}

#[test]
fn the_approval_dialogs_request_carries_the_approver() {
    let e: crate::mcp::changes::record::Edit =
        serde_json::from_value(json!({ "ticket": "CHG-1", "approver": "Bob Example" })).unwrap();
    assert_eq!(e.approver, "Bob Example");
    let e: crate::mcp::changes::record::Edit = serde_json::from_value(json!({})).unwrap();
    assert_eq!(e.approver, "");
}

#[test]
fn audit_syslog_forwards_every_projects_ledger_and_its_setting_is_refused() {
    use crate::mcp::forward;
    let state = state();
    none();
    assert_eq!(follow_audit_syslog(&state), 0);
    assert!(forward::set(&state, "p1", false, None, None, None, None).is_ok());

    let server = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    server
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let port = server.local_addr().unwrap().port();
    with(json!({ "auditSyslog": format!("udp://127.0.0.1:{port}") }));
    let why = forward::set(&state, "p1", false, None, None, None, None).unwrap_err();
    assert!(why.contains("auditSyslog"), "{why}");

    assert_eq!(follow_audit_syslog(&state), 1);
    assert_eq!(follow_audit_syslog(&state), 0, "already on to that server");
    let status = {
        let conn = state.db.lock().unwrap();
        forward::status(&conn, "p1").unwrap()
    };
    assert!(status.enabled && status.port == port && status.transport == forward::Transport::Udp);

    crate::mcp::ledger::note(
        &state,
        &crate::mcp::redact::Secrets::default(),
        Some("p1"),
        "note",
        "test",
        json!({ "n": 1 }),
    )
    .unwrap();
    let mut links = forward::Links::default();
    assert_eq!(forward::pump(&state, "p1", &mut links).unwrap(), 2);
    let mut buf = vec![0u8; 65_536];
    let n = server.recv(&mut buf).unwrap();
    let first = String::from_utf8_lossy(&buf[..n]).to_string();
    assert!(
        first.starts_with("<110>1 ") && first.contains("forwarding.on"),
        "{first}"
    );
    let n = server.recv(&mut buf).unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).contains("\"note\""));
}

#[test]
fn audit_syslog_is_not_held_back_by_local_only() {
    let state = state();
    {
        let conn = state.db.lock().unwrap();
        crate::db::set_setting(&conn, "aiLocalOnly", Some("1")).unwrap();
    }
    with(json!({ "auditSyslog": "udp://127.0.0.1:9" }));
    assert_eq!(follow_audit_syslog(&state), 1);
    assert_eq!(crate::mcp::forward::follow_local_only(&state), 0);
}

#[test]
fn shared_projects_off_refuses_keeping_a_project_in_the_folder() {
    let state = state();
    let dir = tempfile::tempdir().unwrap();
    {
        let conn = state.db.lock().unwrap();
        crate::db::set_setting(
            &conn,
            crate::shared::SHARED_ROOT_KEY,
            Some(&dir.path().display().to_string()),
        )
        .unwrap();
    }
    none();
    assert!(permit_setting("sharedProjectsFolder", Some("/srv/projects")).is_ok());
    with(json!({ "sharedProjects": "off" }));
    let why = crate::shared::keep_in(
        &state,
        "p1",
        "{}".into(),
        "",
        crate::shared::Over::default(),
    )
    .unwrap_err();
    assert!(why.contains("shared folder is turned off"), "{why}");
    assert!(permit_setting("sharedProjectsFolder", Some("/srv/projects")).is_err());
    assert!(permit_setting("sharedProjectsFolder", None).is_ok());
}

#[test]
fn mcp_bridge_off_refuses_the_bridge_and_so_does_ai_off() {
    none();
    assert!(permit_bridge().is_ok());
    with(json!({ "mcpBridge": "off" }));
    assert!(permit_bridge().unwrap_err().contains("AI bridge"));
    with(json!({ "aiMode": "off" }));
    assert!(permit_bridge().is_err());
}

// ------------------------------------------------ the gates at their doors

/// The text of `head`'s function in `file`, to its first line that closes
/// at the left margin.
fn body<'a>(file: &'a str, head: &str) -> &'a str {
    let at = file
        .find(head)
        .unwrap_or_else(|| panic!("{head} not found"));
    let rest = &file[at..];
    let end = rest.find("\n}\n").unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn each_door_asks_the_policy_before_it_acts() {
    for (file, text, head, gate, before) in [
        (
            "updater.rs",
            include_str!("../updater.rs"),
            "pub async fn check_for_update(\n    app: AppHandle",
            "crate::policy::permit_update_check()?",
            "updater_builder()",
        ),
        (
            "terminal.rs",
            include_str!("../terminal.rs"),
            "pub async fn telnet_open(",
            "crate::policy::permit_telnet()?",
            "TelnetShell::open(",
        ),
        (
            "discovery.rs",
            include_str!("../discovery.rs"),
            "pub async fn start_crawl(",
            "crate::policy::permit_transport(input.transport.as_deref())?",
            "limiter.allow(",
        ),
        (
            "discovery.rs",
            include_str!("../discovery.rs"),
            "pub async fn start_backup(",
            "crate::policy::permit_transport(input.transport.as_deref())?",
            "limiter.allow(",
        ),
        (
            "live_compare.rs",
            include_str!("../live_compare.rs"),
            "pub(crate) async fn compare_in(",
            "crate::policy::permit_transport(input.transport.as_deref())?",
            "limiter.allow(",
        ),
        (
            "collection.rs",
            include_str!("../collection.rs"),
            "pub async fn start_collection(",
            "crate::policy::permit_transport(input.transport.as_deref())?",
            "limiter.allow(",
        ),
        (
            "mcp/mod.rs",
            include_str!("../mcp/mod.rs"),
            "async fn start(app: &AppHandle)",
            "crate::policy::permit_bridge()?",
            "bridge::listen(",
        ),
        (
            "mcp/mod.rs",
            include_str!("../mcp/mod.rs"),
            "pub async fn mcp_set_enabled(",
            "crate::policy::permit_bridge()?",
            "db::set_setting(",
        ),
        (
            "mcp/changes/propose.rs",
            include_str!("../mcp/changes/propose.rs"),
            "pub(super) async fn propose_inner(",
            "crate::policy::permit_changes()?",
            "tools::args(",
        ),
        (
            "mcp/changes/save.rs",
            include_str!("../mcp/changes/save.rs"),
            "pub(super) async fn propose_save_inner(",
            "crate::policy::permit_changes()?",
            "tools::args(",
        ),
        (
            "mcp/changes/command.rs",
            include_str!("../mcp/changes/command.rs"),
            "pub(super) async fn propose_command_inner(",
            "crate::policy::permit_changes()?",
            "tools::args(",
        ),
        (
            "mcp/changes/mod.rs",
            include_str!("../mcp/changes/mod.rs"),
            "pub(crate) fn decide_with_request(",
            "crate::policy::second_approver(",
            "hub.decide(\n        id,\n        Decision::Approve",
        ),
        (
            "mcp/changes/api/mod.rs",
            include_str!("../mcp/changes/api/mod.rs"),
            "pub fn api_change_decide(",
            "crate::policy::second_approver(",
            "\"api_change_decided\",\n        ledger::ENGINEER,\n        {",
        ),
        (
            "mcp/forward.rs",
            include_str!("../mcp/forward.rs"),
            "pub fn set(",
            "crate::policy::permit_forward_setting()?",
            "turn_on(",
        ),
        (
            "commands.rs",
            include_str!("../commands.rs"),
            "pub fn set_setting(",
            "crate::policy::permit_setting(",
            "db::set_setting(",
        ),
        (
            "ai/mod.rs",
            include_str!("../ai/mod.rs"),
            "pub(crate) fn set_setting(",
            "crate::policy::permit_setting(",
            "let value = match",
        ),
        (
            "ai/mod.rs",
            include_str!("../ai/mod.rs"),
            "pub(crate) fn may_send(",
            "crate::policy::permit_provider(",
            "if !s.chat_enabled",
        ),
        (
            "shared.rs",
            include_str!("../shared.rs"),
            "pub(crate) fn keep_in(",
            "crate::policy::permit_shared()?",
            "write_kept(",
        ),
        (
            "shared.rs",
            include_str!("../shared.rs"),
            "pub(crate) fn link_in(",
            "crate::policy::permit_shared()?",
            "link_folder(",
        ),
        (
            "shared.rs",
            include_str!("../shared.rs"),
            "fn copy_to_adopt(",
            "crate::policy::permit_shared()?",
            "\n    let",
        ),
        (
            "licence/mod.rs",
            include_str!("../licence/mod.rs"),
            "pub fn permit(state: &AppState",
            "crate::policy::permit(action)",
            "}",
        ),
    ] {
        let b = body(text, head);
        let g = b
            .find(gate)
            .unwrap_or_else(|| panic!("{file}: {head} does not ask {gate}"));
        if file == "licence/mod.rs" {
            continue;
        }
        let a = b
            .find(before)
            .unwrap_or_else(|| panic!("{file}: {head}: {before} not found"));
        assert!(g < a, "{file}: {head} asks the policy only after {before}");
    }
    // The decision record names the second approver.
    assert!(include_str!("../mcp/changes/mod.rs").contains("body[\"secondApprover\"]"));
    // (What the change record shows of it is held by
    // change_record::the_second_approver_is_in_the_record_only_when_one_was_named.)
    assert!(
        include_str!("../mcp/changes/record.rs").contains("with_second_approver(&mut a, &d.body)")
    );
    // The forwarding worker applies the policy's server on every pass, runs
    // its passes from the worker's loop, keeps looking while a policy sets a
    // server (for projects made later), and is woken when the policy is
    // read again.
    let forward = include_str!("../mcp/forward.rs");
    let pass = body(forward, "fn pass(state: &AppState");
    assert!(pass.contains("crate::policy::follow_audit_syslog(state)"));
    assert!(pass.contains("crate::policy::audit_destination().is_some()"));
    assert!(body(forward, "fn run(state: &AppState, w: &Worker)")
        .contains("pass(state, &mut links, &mut retry)"));
    assert!(body(forward, "pub fn start(app: AppHandle)")
        .contains("run(&app.state::<AppState>(), &WORKER)"));
    assert!(body(include_str!("mod.rs"), "fn install(p: Policy)")
        .contains("crate::mcp::forward::switched()"));
}

// ------------------------------------------------ found by the safety review

#[test]
fn shared_projects_off_stops_a_project_linked_before_it_reading_or_locking_the_folder() {
    use crate::shared;
    let state = state();
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("Kept");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(
        kept.join(shared::PROJECT_FILE),
        r#"{"meta":{"id":"p1","name":"Kept","updatedAt":1}}"#,
    )
    .unwrap();
    {
        let conn = state.db.lock().unwrap();
        crate::db::set_project_setting(
            &conn,
            "p1",
            shared::PROJECT_FOLDER_KEY,
            Some(&kept.display().to_string()),
        )
        .unwrap();
    }
    none();
    assert!(shared::read_kept_in(&state, "p1").is_ok());
    assert!(shared::kept_status_in(&state, "p1").unwrap().is_some());
    assert!(shared::keep_lock_in(&state, "p1").unwrap().is_some());
    shared::release_lock(&kept, &shared::Identity::here()).unwrap();
    assert!(!kept.join(shared::LOCK_FILE).exists());

    with(json!({ "sharedProjects": "off" }));
    let why = shared::read_kept_in(&state, "p1").unwrap_err();
    assert!(why.contains("not kept in a shared folder"), "{why}");
    assert!(shared::kept_status_in(&state, "p1").unwrap().is_none());
    assert!(shared::keep_lock_in(&state, "p1").unwrap().is_none());
    assert!(
        !kept.join(shared::LOCK_FILE).exists(),
        "no lock is written in the folder"
    );
}

/// The account a decision is recorded under, as a child process of this
/// test prints it with the environment's names forged.
#[test]
fn the_account_is_the_systems_and_not_the_environments() {
    const CHILD: &str = "CORELENS_POLICY_ACCOUNT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        println!("ACCOUNT={}", crate::mcp::ledger::os_account());
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "policy::tests::the_account_is_the_systems_and_not_the_environments",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .env("USER", "forged-account")
        .env("USERNAME", "forged-account")
        .env("LOGNAME", "forged-account")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let account = text
        .lines()
        .find_map(|l| l.split_once("ACCOUNT=").map(|(_, a)| a.trim()))
        .unwrap_or_else(|| panic!("the child printed no account: {text}"))
        .to_string();
    assert_ne!(account, "forged-account");
    #[cfg(unix)]
    {
        let id = std::process::Command::new("id")
            .arg("-un")
            .output()
            .unwrap();
        assert_eq!(account, String::from_utf8_lossy(&id.stdout).trim());
    }
}

#[test]
fn the_per_account_profile_on_macos_is_found_by_the_systems_account() {
    let mac = body(
        include_str!("sources.rs"),
        "#[cfg(target_os = \"macos\")]\nfn system_layers()",
    );
    assert!(
        !mac.contains("env::var"),
        "the account's folder is not named by the environment: {mac}"
    );
    assert!(mac.contains("crate::mcp::ledger::account_name()"), "{mac}");
}

#[test]
fn ai_providers_with_no_cloud_provider_refuse_the_bridge() {
    for listed in [json!(["ollama", "local"]), json!(["ollama"]), json!([])] {
        with(json!({ "aiProviders": listed }));
        let why = permit_bridge().unwrap_err();
        assert!(
            why.contains("aiProviders") && why.contains("on this computer"),
            "{why}"
        );
    }
    with(json!({ "aiProviders": ["ollama", "anthropic"] }));
    assert!(permit_bridge().is_ok());
}

#[test]
fn a_layer_that_cannot_be_read_puts_every_switch_at_its_strictest() {
    let p = load_from(&Given(vec![Layer {
        origin: MACHINE.into(),
        values: Err("it is not valid JSON".into()),
    }]));
    assert!(p.ai_off() && p.changes_off);
    assert_eq!(p.ai_providers, Some(Vec::new()));
    assert!(p.telnet_off, "telnet");
    assert!(p.update_check_off, "update check");
    assert!(p.shared_projects_off, "shared projects");
    assert!(p.mcp_bridge_off, "bridge");
    assert!(p.require_approver, "second approver");
    assert!(permit_telnet().is_err() && permit_update_check().is_err());
    assert!(permit_shared().is_err() && permit_bridge().is_err());
    for key in [
        "aiMode",
        "aiProviders",
        "updateCheck",
        "telnet",
        "changes",
        "requireApprover",
        "sharedProjects",
        "mcpBridge",
    ] {
        let e = p.entries.iter().find(|e| e.key == key);
        assert_eq!(e.map(|e| e.origin.as_str()), Some(MACHINE), "{key}");
    }
}

#[test]
fn telnet_off_refuses_every_spelling_a_run_reads_as_telnet() {
    with(json!({ "telnet": "off" }));
    for word in [
        "telnet",
        " telnet",
        "telnet\n",
        "sshThenTelnet",
        " sshThenTelnet ",
        "ssh_then_telnet",
    ] {
        assert_ne!(
            corelens_collect::run::Transport::parse(Some(word)),
            corelens_collect::run::Transport::Ssh,
            "{word:?} is read as telnet"
        );
        assert!(permit_transport(Some(word)).is_err(), "{word:?}");
        assert!(
            permit_setting("scanTransport", Some(word)).is_err(),
            "{word:?}"
        );
    }
    for word in ["ssh", "Telnet", "ssh-then-telnet", ""] {
        assert!(permit_transport(Some(word)).is_ok(), "{word:?} is SSH");
    }
}

#[tokio::test]
async fn listing_models_and_testing_a_connection_ask_the_policy_first() {
    use std::time::Duration;
    let state = state();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let url = format!("http://127.0.0.1:{}", server.local_addr().unwrap().port());
    {
        let conn = state.db.lock().unwrap();
        crate::db::set_setting(&conn, "aiOllamaBaseUrl", Some(&url)).unwrap();
    }
    let soon = Duration::from_secs(10);
    with(json!({ "aiMode": "off" }));
    let why = tokio::time::timeout(soon, crate::ai::models_in(&state, "ollama"))
        .await
        .expect("refused at once")
        .unwrap_err();
    assert!(why.contains("AI is turned off"), "{why}");
    let why = tokio::time::timeout(soon, crate::ai::test_connection_in(&state, "ollama".into()))
        .await
        .expect("refused at once")
        .unwrap_err();
    assert!(why.contains("AI is turned off"), "{why}");
    with(json!({ "aiProviders": ["anthropic"] }));
    let why = tokio::time::timeout(soon, crate::ai::models_in(&state, "ollama"))
        .await
        .expect("refused at once")
        .unwrap_err();
    assert!(why.contains("not an allowed AI provider"), "{why}");
    assert!(
        matches!(server.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "nothing reached the provider"
    );
}

#[test]
fn audit_syslog_forwards_what_a_project_wrote_before_the_policy_was_followed() {
    use crate::mcp::forward;
    let state = state();
    none();
    crate::mcp::ledger::note(
        &state,
        &crate::mcp::redact::Secrets::default(),
        Some("p1"),
        "note",
        "test",
        json!({ "written": "before-forwarding" }),
    )
    .unwrap();
    let server = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    server
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let port = server.local_addr().unwrap().port();
    with(json!({ "auditSyslog": format!("udp://127.0.0.1:{port}") }));
    assert_eq!(follow_audit_syslog(&state), 1);
    let mut links = forward::Links::default();
    let sent = forward::pump(&state, "p1", &mut links).unwrap();
    let mut buf = vec![0u8; 65_536];
    let mut seen = Vec::new();
    for _ in 0..sent {
        let n = server.recv(&mut buf).unwrap();
        seen.push(String::from_utf8_lossy(&buf[..n]).to_string());
    }
    assert!(
        seen.iter().any(|m| m.contains("before-forwarding")),
        "{seen:?}"
    );
}

#[test]
fn a_registry_multi_string_is_a_list_of_providers() {
    let units: Vec<u16> = "anthropic\0ollama\0\0".encode_utf16().collect();
    let list = super::sources::multi_sz(&units);
    assert_eq!(list, ["anthropic", "ollama"]);
    assert!(super::sources::multi_sz(&[0, 0]).is_empty());
    let mut values = BTreeMap::new();
    values.insert("aiProviders".to_string(), Raw::List(list));
    let p = load_from(&Given(vec![Layer {
        origin: format!(r"HKLM\{REGISTRY_PATH}"),
        values: Ok(Some(values)),
    }]));
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert_eq!(
        p.ai_providers,
        Some(vec!["anthropic".into(), "ollama".into()])
    );
}

#[test]
fn the_api_rollback_names_a_second_approver_too() {
    let b = body(
        include_str!("../mcp/changes/api/mod.rs"),
        "pub fn api_change_rollback(",
    );
    let g = b
        .find("crate::policy::second_approver(")
        .expect("the rollback asks for a second approver");
    let noted = b.find("\"api_change_rollback_approved\"").unwrap();
    assert!(g < noted);
    assert!(b[noted..].contains("secondApprover"));
    let rules = include_str!("../../../isolation/rules.js");
    assert!(rules.contains("api_change_rollback: [\"id\", \"typed\", \"approver\"]"));
}
