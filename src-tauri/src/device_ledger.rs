//! Device actions that are not an assistant's, written to the ledger.
//!
//! A crawl, a collection, a configuration backup, a capture compared with
//! its device, a live path check and
//! the questions put to one device (a ping, a traceroute, its identity, its
//! neighbours, a login test, a gateway's ARP table) each get a record in
//! the chain of the project they run in before the first device is
//! contacted; a run gets another when it ends. A record that cannot be
//! written stops the action before anything is dialled. Each backup over
//! SNMP is recorded per device, before the device is told to send its
//! configuration ([`snmp_write`]).
//!
//! Every record names the project's workspace and the system account of
//! the person at this computer. A body holds what was asked and how it
//! went: the targets, the login's label, counts and a status. It never
//! holds a secret (every body passes the ledger's gate with every login the
//! vault holds and any typed for the action) and never what a device
//! answered.
//!
//! Each use of a saved login is a record of its own ([`credential_used`]),
//! per use, beside the hourly roll-up the vault's screen shows. A periodic
//! monitoring check, which may run every second, is recorded once per
//! roll-up instead.
//!
//! Interactive terminal sessions are not recorded here: a session belongs
//! to its window and is never written down. Only a saved login's use to
//! open one is, as the credential use log has always noted it.

use serde_json::{json, Value};

use crate::commands::AppState;
use crate::mcp::{ledger, redact};

pub const CRAWL_STARTED: &str = "crawl.started";
pub const CRAWL_ENDED: &str = "crawl.ended";
pub const COLLECTION_STARTED: &str = "collection.started";
pub const COLLECTION_ENDED: &str = "collection.ended";
pub const BACKUP_STARTED: &str = "backup.started";
pub const BACKUP_ENDED: &str = "backup.ended";
pub const SNMP_BACKUP_WRITE: &str = "snmp_backup.write";
/// One capture compared with what its device answers now: asked, ended,
/// and the answer kept as a capture when it was.
pub const CAPTURE_COMPARE_STARTED: &str = "capture_compare.started";
pub const CAPTURE_COMPARE_ENDED: &str = "capture_compare.ended";
pub const CAPTURE_COMPARE_KEPT: &str = "capture_compare.kept";
pub const LIVE_CHECK_STARTED: &str = "live_check.started";
pub const LIVE_CHECK_ENDED: &str = "live_check.ended";
pub const DEVICE_ACTION: &str = "device.action";
pub const CREDENTIAL_USED: &str = "credential.used";

/// The longest a list of targets typed by hand is kept in a record; the
/// rest is counted.
const TARGET_TEXT_MAX: usize = 4_000;

/// The login an action uses, as a record names it: a saved login by its id
/// and label, or one typed for this action alone, which has no label and
/// is never named.
pub fn login(state: &AppState, project: Option<&str>, credential_id: Option<&str>) -> Value {
    match credential_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => {
            let label = project
                .and_then(|p| {
                    state
                        .db
                        .lock()
                        .ok()
                        .and_then(|c| crate::db::credential(&c, p, id).ok().flatten())
                })
                .map(|c| c.label)
                .unwrap_or_default();
            json!({ "saved": id, "label": label })
        }
        None => json!({ "typed": true }),
    }
}

/// Targets typed as text, kept up to a length and the rest counted.
pub fn target_text(text: &str) -> Value {
    let text = text.trim();
    if text.len() <= TARGET_TEXT_MAX {
        return json!(text);
    }
    let mut cut = TARGET_TEXT_MAX;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    json!({ "text": &text[..cut], "cutAt": cut, "length": text.len() })
}

/// The workspace a project is in, as the database holds it now.
fn workspace_of(state: &AppState, project: Option<&str>) -> Option<String> {
    let project = project?;
    let conn = state.db.lock().ok()?;
    crate::workspaces::workspace_of(&conn, project)
        .ok()
        .flatten()
}

/// Every secret the vault holds and those typed for this action, for the
/// gate a body passes.
fn secrets(state: &AppState, typed: &[String]) -> redact::Secrets {
    let vault = crate::mcp::vault_secrets(state);
    let mut values: Vec<String> = vault.values().map(str::to_string).collect();
    values.extend(typed.iter().cloned());
    redact::Secrets::new(values)
}

/// `body` with the project's workspace and the person's system account.
fn framed(state: &AppState, project: Option<&str>, mut body: Value) -> Value {
    if let Value::Object(map) = &mut body {
        map.insert("workspace".into(), json!(workspace_of(state, project)));
        map.insert("osAccount".into(), json!(ledger::os_account()));
    }
    body
}

/// The assistant's proposal a run is the run of: who asked, the
/// proposal's id, and whether the run started with nobody asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// Who asked, as a record names them.
    pub actor: String,
    pub proposal: String,
    /// Started with no dialog. Otherwise the engineer approved it.
    pub unasked: bool,
}

/// Who a run's records say acted, with the proposal in the body: the
/// assistant where nobody was asked, the engineer where they approved it
/// or started it themselves.
fn actor_of<'a>(asked: Option<&'a Asked>, body: &mut Value) -> &'a str {
    let Some(a) = asked else {
        return ledger::ENGINEER;
    };
    if let Value::Object(map) = body {
        map.insert("proposal".into(), json!(a.proposal));
        map.insert("unasked".into(), json!(a.unasked));
        if !a.unasked {
            map.insert("askedBy".into(), json!(a.actor));
        }
    }
    if a.unasked {
        &a.actor
    } else {
        ledger::ENGINEER
    }
}

/// Records that an action is about to contact a device, in `project`'s
/// chain (the application's where there is none). An error means nothing
/// was recorded, and the action must not start.
pub fn started(
    state: &AppState,
    project: Option<&str>,
    kind: &str,
    body: Value,
    typed: &[String],
) -> Result<ledger::Appended, String> {
    started_for(state, project, kind, body, typed, None)
}

/// [`started`] for a run that may be the run of an assistant's proposal.
pub fn started_for(
    state: &AppState,
    project: Option<&str>,
    kind: &str,
    body: Value,
    typed: &[String],
    asked: Option<&Asked>,
) -> Result<ledger::Appended, String> {
    let mut body = framed(state, project, body);
    let actor = actor_of(asked, &mut body);
    ledger::note(state, &secrets(state, typed), project, kind, actor, body)
        .map_err(|e| format!("Nothing was started: the audit ledger could not record it ({e})."))
}

/// Records how an action ended. A failure is written to the application's
/// log: the devices have already been contacted.
pub fn ended(state: &AppState, project: Option<&str>, kind: &str, body: Value, typed: &[String]) {
    ended_for(state, project, kind, body, typed, None);
}

/// [`ended`] for a run that may be the run of an assistant's proposal.
pub fn ended_for(
    state: &AppState,
    project: Option<&str>,
    kind: &str,
    body: Value,
    typed: &[String],
    asked: Option<&Asked>,
) {
    let mut body = framed(state, project, body);
    let actor = actor_of(asked, &mut body);
    ledger::note_logged(state, &secrets(state, typed), project, kind, actor, body);
}

/// Records one question put to one device by the person at this computer,
/// before it is put. `purpose` says what it is, as the credential use log
/// says it.
pub fn device_action(
    state: &AppState,
    purpose: &str,
    device: &str,
    credential_id: Option<&str>,
) -> Result<ledger::Appended, String> {
    let project = crate::commands::open_project(state);
    let body = json!({ "purpose": purpose, "device": device.trim(), "login": login(state, project.as_deref(), credential_id) });
    started(state, project.as_deref(), DEVICE_ACTION, body, &[])
}

/// What [`snmp_write`] records about one device's backup over SNMP.
pub struct SnmpWrite<'a> {
    pub project: Option<&'a str>,
    pub credential_id: &'a str,
    pub address: &'a str,
    pub name: &'a str,
    /// Which configuration the device is told to send.
    pub configuration: &'a str,
    /// The server it sends it to, by address.
    pub server: &'a str,
    pub typed: &'a [String],
}

/// Records that a device is about to be told, over SNMP, to send a
/// configuration to the backup server: the one write a backup makes to a
/// device. An error means the device is not told.
pub fn snmp_write(state: &AppState, w: &SnmpWrite<'_>) -> Result<ledger::Appended, String> {
    let body = json!({
        "device": w.name,
        "address": w.address,
        "configuration": w.configuration,
        "server": w.server,
        "login": login(state, w.project, Some(w.credential_id)),
    });
    started(state, w.project, SNMP_BACKUP_WRITE, body, w.typed)
}

/// Records one use of a saved login, in the chain of the project that holds
/// it (or the open one). `rollup` says the record stands for the hourly
/// roll-up it opened rather than for this use alone.
pub fn credential_used(
    state: &AppState,
    project: Option<&str>,
    credential_id: &str,
    label: &str,
    purpose: &str,
    target: &str,
    rollup: bool,
) {
    let mut body = json!({ "credential": credential_id, "label": label, "purpose": purpose, "target": target });
    if rollup {
        body["perHour"] = json!(true);
    }
    let body = framed(state, project, body);
    ledger::note_logged(
        state,
        &secrets(state, &[]),
        project,
        CREDENTIAL_USED,
        ledger::CORELENS,
        body,
    );
}

/// Records one use of a workspace's saved login made where no project of
/// that workspace was open, in the application's chain, naming the
/// workspace whose login it is. Deleting the workspace erases the body
/// ([`ledger::forget_workspace`]).
pub fn workspace_credential_used(
    state: &AppState,
    workspace: &str,
    credential_id: &str,
    label: &str,
    purpose: &str,
    target: &str,
    rollup: bool,
) {
    let mut body = json!({ "credential": credential_id, "label": label, "purpose": purpose, "target": target });
    if rollup {
        body["perHour"] = json!(true);
    }
    let mut body = framed(state, None, body);
    body["workspace"] = json!(workspace);
    ledger::note_logged(
        state,
        &secrets(state, &[]),
        None,
        CREDENTIAL_USED,
        ledger::CORELENS,
        body,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::ledger::{project_chain, records, verify};

    /// A typed login's password, a saved one's escalate secret and a
    /// community: none may appear in any record.
    const TYPED: &str = "not-a-real-typed-password";

    fn chain(state: &AppState, project: &str) -> Vec<(i64, String, String, Value)> {
        records(&state.db.lock().unwrap(), &project_chain(project)).unwrap()
    }

    fn all_text(state: &AppState) -> String {
        let conn = state.db.lock().unwrap();
        let mut q = conn.prepare("SELECT body FROM ledger_body").unwrap();
        let rows: Vec<String> = q
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.join("\n")
    }

    #[test]
    fn a_started_record_names_the_workspace_the_login_and_no_secret() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let body = json!({ "run": "crawl-1", "targets": target_text(&format!("192.0.2.1 {TYPED}")), "login": login(&state, Some("p1"), Some("cred-1")) });
        started(
            &state,
            Some("p1"),
            CRAWL_STARTED,
            body,
            &[TYPED.to_string()],
        )
        .unwrap();
        let rows = chain(&state, "p1");
        let (_, kind, actor, body) = rows.last().unwrap();
        assert_eq!(kind, CRAWL_STARTED);
        assert_eq!(actor, ledger::ENGINEER);
        assert_eq!(body["workspace"], json!(crate::workspaces::UNASSIGNED));
        assert_eq!(
            body["login"],
            json!({ "saved": "cred-1", "label": "reader" })
        );
        assert!(body["osAccount"].as_str().is_some_and(|a| !a.is_empty()));
        let text = all_text(&state);
        assert!(!text.contains(TYPED), "a typed secret was kept: {text}");
        assert!(
            !text.contains(crate::mcp::fake_device::PASSWORD),
            "a saved secret was kept: {text}"
        );
        assert!(verify(&state.db.lock().unwrap(), &project_chain("p1"))
            .unwrap()
            .broken
            .is_none());
    }

    // A run that started from an assistant's proposal with nobody asked is
    // the assistant's in its records; one the engineer approved is theirs
    // and says who asked. Either way the records name the proposal.
    #[test]
    fn a_run_from_an_assistants_proposal_says_who_asked_and_whether_anyone_was() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let chat = "Corelens chat (ollama, m)";
        let asked = |unasked| Asked {
            actor: chat.into(),
            proposal: "disc-1".into(),
            unasked,
        };
        started_for(
            &state,
            Some("p1"),
            COLLECTION_STARTED,
            json!({ "run": "col-1" }),
            &[],
            Some(&asked(true)),
        )
        .unwrap();
        ended_for(
            &state,
            Some("p1"),
            COLLECTION_ENDED,
            json!({ "run": "col-1" }),
            &[],
            Some(&asked(true)),
        );
        started_for(
            &state,
            Some("p1"),
            CRAWL_STARTED,
            json!({ "run": "crawl-2" }),
            &[],
            Some(&asked(false)),
        )
        .unwrap();
        let rows = chain(&state, "p1");
        let of = |kind: &str| rows.iter().find(|r| r.1 == kind).unwrap();
        for kind in [COLLECTION_STARTED, COLLECTION_ENDED] {
            let (_, _, actor, body) = of(kind);
            assert_eq!(actor, chat, "{kind}");
            assert_eq!(body["proposal"], "disc-1");
            assert_eq!(body["unasked"], true);
            assert!(body.get("askedBy").is_none());
        }
        let (_, _, actor, body) = of(CRAWL_STARTED);
        assert_eq!(actor, ledger::ENGINEER);
        assert_eq!(body["proposal"], "disc-1");
        assert_eq!(body["unasked"], false);
        assert_eq!(body["askedBy"], chat);
    }

    /// Every secret shape: a saved login's password and escalate secret, an
    /// SNMP community, a typed password and a key the scrubber knows by its
    /// form, each slipped into what a record holds, is gone from every body.
    #[test]
    fn no_secret_reaches_a_body_whatever_carries_it() {
        use crate::mcp::fake_device::{COMMUNITY, ENABLE_SECRET, PASSWORD};
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        {
            let key = state.vault_key.lock().unwrap();
            let key = key.as_ref().unwrap();
            let seal = |s: &str| {
                let sealed = corelens_discover::vault::seal(key, s).unwrap();
                (sealed.nonce, sealed.ciphertext)
            };
            let conn = state.db.lock().unwrap();
            let enable = crate::db::StoredCredential {
                id: "cred-2".into(),
                label: "admin".into(),
                kind: "ssh".into(),
                username: "admin".into(),
                secret: seal("not-a-real-admin-password"),
                extra: Some(seal(ENABLE_SECRET)),
                detail: String::new(),
                workspace_key: None,
            };
            crate::db::save_credential(&conn, "p1", &enable, 1).unwrap();
            let snmp = crate::db::StoredCredential {
                id: "cred-3".into(),
                label: "community".into(),
                kind: "snmp".into(),
                username: String::new(),
                secret: seal(COMMUNITY),
                extra: None,
                detail: String::new(),
                workspace_key: None,
            };
            crate::db::save_credential(&conn, "p1", &snmp, 1).unwrap();
        }
        // What an action given typed logins carries, and what one with
        // saved logins only does: these never see a typed secret.
        let carried = format!("{PASSWORD} {ENABLE_SECRET} {COMMUNITY} not-a-real-admin-password {TYPED} sk-ant-api03-notarealkey0000000000");
        let saved_only = format!("{PASSWORD} {ENABLE_SECRET} {COMMUNITY} not-a-real-admin-password sk-ant-api03-notarealkey0000000000");
        started(
            &state,
            Some("p1"),
            COLLECTION_STARTED,
            json!({ "targets": [carried], "login": login(&state, Some("p1"), Some("cred-2")) }),
            &[TYPED.to_string()],
        )
        .unwrap();
        ended(
            &state,
            Some("p1"),
            COLLECTION_ENDED,
            json!({ "status": carried }),
            &[TYPED.to_string()],
        );
        let carried = saved_only;
        device_action(&state, &carried, &carried, Some("cred-3")).unwrap();
        credential_used(
            &state,
            Some("p1"),
            "cred-2",
            "admin",
            &carried,
            &carried,
            false,
        );
        snmp_write(
            &state,
            &SnmpWrite {
                project: Some("p1"),
                credential_id: "cred-3",
                address: &carried,
                name: &carried,
                configuration: "running-config",
                server: &carried,
                typed: &[],
            },
        )
        .unwrap();
        let text = all_text(&state);
        assert!(text.contains("admin"), "the label is kept: {text}");
        for secret in [
            PASSWORD,
            ENABLE_SECRET,
            COMMUNITY,
            "not-a-real-admin-password",
            TYPED,
            "sk-ant-api03",
        ] {
            assert!(!text.contains(secret), "{secret} is in the ledger: {text}");
        }
    }

    #[test]
    fn a_typed_login_is_never_named() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        assert_eq!(login(&state, Some("p1"), None), json!({ "typed": true }));
        assert_eq!(
            login(&state, Some("p1"), Some("  ")),
            json!({ "typed": true })
        );
    }

    #[test]
    fn long_typed_targets_are_cut_and_counted() {
        let long = "192.0.2.1 ".repeat(1_000);
        let v = target_text(&long);
        assert_eq!(v["length"], json!(long.trim().len()));
        assert!(v["text"].as_str().unwrap().len() <= TARGET_TEXT_MAX);
        assert_eq!(target_text(" 192.0.2.1 "), json!("192.0.2.1"));
    }

    /// With no ledger to write to, nothing starts.
    #[test]
    fn an_action_that_cannot_be_recorded_does_not_start() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TABLE ledger_body")
            .unwrap();
        let e =
            device_action(&state, "Ping from a device", "192.0.2.1", Some("cred-1")).unwrap_err();
        assert!(e.starts_with("Nothing was started"), "{e}");
    }

    #[test]
    fn a_credential_use_is_a_record_of_its_own() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        credential_used(
            &state,
            Some("p1"),
            "cred-1",
            "reader",
            "Crawl",
            "SW1 (192.0.2.1)",
            false,
        );
        credential_used(
            &state,
            Some("p1"),
            "cred-1",
            "reader",
            "Crawl",
            "SW1 (192.0.2.1)",
            false,
        );
        let uses: Vec<Value> = chain(&state, "p1")
            .into_iter()
            .filter(|r| r.1 == CREDENTIAL_USED)
            .map(|r| r.3)
            .collect();
        assert_eq!(uses.len(), 2, "each use, not a roll-up: {uses:?}");
        assert_eq!(uses[0]["purpose"], "Crawl");
        assert_eq!(uses[0]["target"], "SW1 (192.0.2.1)");
        assert_eq!(uses[0]["workspace"], json!(crate::workspaces::UNASSIGNED));
        assert!(uses[0].get("perHour").is_none());
    }
}
