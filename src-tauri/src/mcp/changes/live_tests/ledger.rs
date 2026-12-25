//! The ledger at the wire: every command a change sends and every decision
//! is a record, and the decision and the push's start are written before
//! anything is written to a device.

use super::*;
use crate::mcp::ledger as chain;

/// Every record of the project's chain: its kind and body, oldest first.
pub(super) fn records(lab: &Lab) -> Vec<(String, Value)> {
    chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1"))
        .unwrap()
        .into_iter()
        .map(|(_, kind, _, body)| (kind, body))
        .collect()
}

/// The records of one change, in order.
fn of_change(lab: &Lab, id: &str) -> Vec<(String, Value)> {
    records(lab)
        .into_iter()
        .filter(|(_, b)| b["change"] == id)
        .collect()
}

/// The commands a change's wire recorded in one step, in order.
fn sent(recs: &[(String, Value)], step: &str) -> Vec<Value> {
    recs.iter()
        .filter(|(k, b)| k == wire::SENT && b["step"] == step)
        .map(|(_, b)| b.clone())
        .collect()
}

/// Everything the device was asked from `from` on (an index into
/// [`FakeDevice::asked_all`]), what the login sends on its own included.
fn asked_by_wire(lab: &Lab, from: usize) -> Vec<String> {
    lab.dev.asked_all().into_iter().skip(from).collect()
}

fn verifies(lab: &Lab) {
    let v = chain::verify(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap();
    assert!(v.ok(), "{v:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_change_writes_every_step_and_every_command_in_order() {
    let lab = lab().await;
    let start = lab.dev.asked_all().len();
    let (outcome, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        outcome.text
    );
    let recs = of_change(&lab, &c.id);
    let kinds: Vec<&str> = recs.iter().map(|(k, _)| k.as_str()).collect();
    // The steps, in order, with the wire's records between them.
    let steps: Vec<&str> = kinds.iter().copied().filter(|k| *k != wire::SENT).collect();
    // Each planned check is read before the push and again after it; the
    // check that every line took effect comes first after it, and the
    // verdict before the confirm.
    let planned = c.targets[0].check_plan.as_ref().unwrap().steps.len();
    let mut order = vec![
        "change.proposed",
        "change.shown",
        "change.decision",
        "change.push_started",
    ];
    order.extend(std::iter::repeat_n("change.baseline", planned));
    order.extend(std::iter::repeat_n("change.check", planned + 1));
    order.extend([
        "change.compared",
        "change.confirm",
        "change.device",
        "change.finished",
    ]);
    assert_eq!(steps, order, "{kinds:?}");
    let at = |k: &str| kinds.iter().position(|x| *x == k).unwrap();
    let first_sent = kinds.iter().position(|k| *k == wire::SENT).unwrap();
    assert!(
        at("change.proposed") < first_sent && first_sent < at("change.shown"),
        "the proposal's reads come between: {kinds:?}"
    );
    let last_sent = kinds.iter().rposition(|k| *k == wire::SENT).unwrap();
    assert!(
        at("change.push_started") < last_sent && last_sent < at("change.confirm"),
        "{kinds:?}"
    );
    // Nothing sent between the proposal being shown and the push starting.
    assert!(
        kinds[at("change.shown")..at("change.push_started")]
            .iter()
            .all(|k| *k != wire::SENT),
        "{kinds:?}"
    );
    // The decision says who, from which account, and that the name was typed.
    let decision = &recs[at("change.decision")].1;
    assert_eq!(
        (
            decision["decidedBy"].as_str(),
            decision["approved"].clone(),
            decision["typed"].clone()
        ),
        (Some("operator"), json!([0]), json!([0])),
        "{decision}"
    );
    assert!(
        decision["osAccount"]
            .as_str()
            .is_some_and(|a| !a.is_empty()),
        "{decision}"
    );
    // Every command the device was asked is a record, in the order asked,
    // with its device, address and reply.
    let wire_said: Vec<String> = sent(&recs, "proposal")
        .into_iter()
        .chain(sent(&recs, "push"))
        .map(|b| b["command"].as_str().unwrap().trim().to_string())
        .collect();
    // The fake keeps each line as its line editor reads it, without the indent.
    assert_eq!(
        wire_said,
        asked_by_wire(&lab, start),
        "every command sent, and only those"
    );
    let pushed = sent(&recs, "push");
    assert!(
        pushed
            .iter()
            .any(|b| b["command"] == " description LAB-PORT"),
        "{pushed:?}"
    );
    assert!(
        pushed.iter().all(|b| b["device"] == "SW1"
            && b["address"] == "127.0.0.1"
            && b["sentMs"].is_i64()
            && b["clock"] == "computed"
            && b.get("reply").is_some()),
        "{pushed:?}"
    );
    // What the login sends on its own is a record of the session too.
    assert!(
        sent(&recs, "push")
            .first()
            .is_some_and(|b| b["command"] == "terminal length 0" && b["atLogin"] == true),
        "{pushed:?}"
    );
    // Each check names its device, its address and when it ran, by
    // Corelens's own clock.
    for (k, b) in recs.iter().filter(|(k, _)| k == "change.check") {
        assert!(
            b["device"] == "SW1"
                && b["address"] == "127.0.0.1"
                && b["ranMs"].is_i64()
                && b["clock"] == "computed"
                && b["command"].is_string(),
            "{k}: {b}"
        );
    }
    // The tool call itself follows, as a hash and a length.
    let call = records(&lab)
        .into_iter()
        .rev()
        .find(|(k, _)| k == "tool.call")
        .unwrap()
        .1;
    assert_eq!(call["tool"], "propose_config_change");
    assert!(
        call["result"]["sha256"]
            .as_str()
            .is_some_and(|h| h.len() == 64)
            && call["result"]["length"].as_u64().is_some_and(|n| n > 0),
        "{call}"
    );
    verifies(&lab);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_and_a_save_are_written_before_they_reach_the_device() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        c.targets[0].message
    );
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    // The rollback is a proposal of its own, recorded under its own id
    // and naming the change it puts back.
    assert_eq!(
        back.parent.as_ref().map(|p| p.id.as_str()),
        Some(c.id.as_str())
    );
    let recs = of_change(&lab, &back.id);
    let kinds: Vec<&str> = recs.iter().map(|(k, _)| k.as_str()).collect();
    let decided = kinds
        .iter()
        .position(|k| *k == "change.decision")
        .expect("the rollback's decision is recorded");
    let started = kinds
        .iter()
        .position(|k| *k == "change.rollback_started")
        .expect("the rollback's start is recorded");
    assert!(decided < started, "{kinds:?}");
    let first = recs
        .iter()
        .position(|(k, b)| k == wire::SENT && b["step"] == "rollback")
        .expect("what the rollback sent is recorded");
    assert!(started < first, "{kinds:?}");
    assert!(
        sent(&recs, "rollback").iter().any(|b| b["command"]
            .as_str()
            .is_some_and(|c| c.starts_with("configure replace flash:corelens-"))
            && b["answers"].as_array().is_some_and(|a| !a.is_empty())),
        "the answers typed are recorded: {:?}",
        sent(&recs, "rollback")
    );
    let ended: Vec<(&str, Value)> = recs
        .iter()
        .rev()
        .take(2)
        .map(|(k, b)| (k.as_str(), b["status"].clone()))
        .collect();
    assert_eq!(
        ended,
        [
            ("change.finished", json!("done")),
            ("change.rollback", json!("rolledBack"))
        ],
        "{kinds:?}"
    );

    let (_, id) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "SW1", "reason": "keep it" }),
            ),
            |c| {
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap();
                c.id
            },
        )
        .await;
    let recs = of_change(&lab, &id);
    let kinds: Vec<&str> = recs
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| *k != wire::SENT)
        .collect();
    assert_eq!(
        kinds,
        [
            "change.proposed",
            "change.shown",
            "change.decision",
            "change.save_started",
            "change.save",
            "change.finished"
        ]
    );
    assert!(
        sent(&recs, "proposal")
            .iter()
            .any(|b| b["command"] == "show startup-config"),
        "the save proposal's own read is recorded"
    );
    assert!(
        sent(&recs, "save")
            .iter()
            .any(|b| b["command"]
                .as_str()
                .is_some_and(|c| c.starts_with("copy running-config startup-config")
                    || c.starts_with("write"))),
        "{:?}",
        sent(&recs, "save")
    );
    verifies(&lab);
}

// The session drops part way through the push: what was sent before it
// went, and the one it went on, are records, after the push's start.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_dropped_mid_push_leaves_its_start_and_every_command_sent() {
    let lab = lab().await;
    let mark = std::sync::Mutex::new(0);
    let (_, c) = lab
        .propose_and(description_on_spare(), |c| {
            *mark.lock().unwrap() = lab.dev.asked_all().len();
            // Login and its reads, the checks read before the push, the
            // copy, then configuration mode: the device goes on the first
            // configuration line.
            let reads = 5 + c.targets[0]
                .check_plan
                .as_ref()
                .map_or(0, |p| p.steps.len());
            lab.dev.drop_after(lab.counted() + reads);
            all(c)
        })
        .await;
    let recs = of_change(&lab, &c.id);
    let kinds: Vec<&str> = recs.iter().map(|(k, _)| k.as_str()).collect();
    let started = kinds
        .iter()
        .position(|k| *k == "change.push_started")
        .expect("the push's start is recorded");
    let pushed = sent(&recs, "push");
    assert!(
        recs.iter()
            .position(|(k, b)| k == wire::SENT && b["step"] == "push")
            .is_some_and(|i| i > started),
        "{kinds:?}"
    );
    let asked = asked_by_wire(&lab, *mark.lock().unwrap());
    assert!(
        !asked.is_empty() && asked.iter().any(|a| a.starts_with("copy running-config")),
        "the push got under way: {asked:?}"
    );
    let recorded: Vec<&str> = pushed
        .iter()
        .map(|b| b["command"].as_str().unwrap().trim())
        .collect();
    assert_eq!(
        recorded[..asked.len()],
        asked.iter().map(String::as_str).collect::<Vec<_>>()[..],
        "every command the device was sent is a record, in order"
    );
    assert!(
        pushed[asked.len() - 1].get("error").is_some(),
        "the one it dropped on has no reply: {:?}",
        pushed[asked.len() - 1]
    );
    assert_ne!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    verifies(&lab);
}

// With the ledger refusing every record, an approved change stops at its
// decision: nothing beyond the proposal's reads reaches the device.
#[tokio::test(flavor = "multi_thread")]
async fn an_approved_change_whose_decision_cannot_be_recorded_sends_nothing() {
    let lab = lab().await;
    let before = lab.dev.running();
    let mark = std::sync::Mutex::new(0);
    let (outcome, c) = lab
        .propose_and(description_on_spare(), |c| {
            *mark.lock().unwrap() = lab.dev.asked().len();
            lab.state.db.lock().unwrap().execute_batch("CREATE TRIGGER fixture_ledger_refuses BEFORE INSERT ON ledger BEGIN SELECT RAISE(ABORT, 'fixture: the ledger refuses'); END;").unwrap();
            all(c)
        })
        .await;
    assert!(
        lab.dev.asked().len() == *mark.lock().unwrap(),
        "nothing after the proposal's reads: {:?}",
        lab.asked_since(*mark.lock().unwrap())
    );
    assert_eq!(lab.dev.running(), before);
    assert_eq!(c.status, ChangeStatus::Failed);
    assert_eq!(
        c.targets[0].status,
        TargetStatus::PushFailed,
        "{}",
        c.targets[0].message
    );
    assert!(
        c.note.contains("nothing was sent") && c.note.contains("fixture: the ledger refuses"),
        "{}",
        c.note
    );
    assert!(
        outcome.text.contains("nothing was sent"),
        "{}",
        outcome.text
    );
}

// The push's start cannot be recorded: the decision is, and nothing is
// sent, not even the login.
#[tokio::test(flavor = "multi_thread")]
async fn an_approved_change_whose_push_cannot_be_recorded_sends_nothing() {
    let lab = lab().await;
    let mark = std::sync::Mutex::new(0);
    let (_, c) = lab
        .propose_and(description_on_spare(), |c| {
            *mark.lock().unwrap() = lab.dev.asked().len();
            lab.state.db.lock().unwrap().execute_batch("CREATE TRIGGER fixture_ledger_refuses_push BEFORE INSERT ON ledger WHEN NEW.kind = 'change.push_started' BEGIN SELECT RAISE(ABORT, 'fixture: no push'); END;").unwrap();
            all(c)
        })
        .await;
    assert_eq!(
        lab.dev.asked().len(),
        *mark.lock().unwrap(),
        "{:?}",
        lab.asked_since(*mark.lock().unwrap())
    );
    assert_eq!(
        c.targets[0].status,
        TargetStatus::PushFailed,
        "{}",
        c.targets[0].message
    );
    assert!(
        c.targets[0].message.contains("fixture: no push"),
        "{}",
        c.targets[0].message
    );
    assert!(of_change(&lab, &c.id)
        .iter()
        .any(|(k, _)| k == "change.decision"));
}

/// A secret of every shape the gate knows, and the vault's own, as the
/// text a canary is found by.
const CANARIES: [&str; 9] = [
    crate::mcp::fake_device::PASSWORD,
    "fixtureCANARYhash",
    "sk-ant-fixtureCANARYanthropic01",
    "sk-proj-fixtureCANARYopenaiKEY0001",
    "fixture-canary-community",
    "fixture-canary-password",
    "fixture-canary-tacacs",
    "fixtureCANARYkeyblock",
    "fixture-canary-psk",
];

#[tokio::test(flavor = "multi_thread")]
async fn no_secret_in_a_command_or_a_reply_reaches_a_ledger_body_or_an_export() {
    let lab = lab().await;
    let pass = crate::mcp::fake_device::PASSWORD;
    let reply = format!(
        "Port      Name   Status\nGi1/0/24  {pass}  connected\n snmp-server community fixture-canary-community RO\n-----BEGIN RSA PRIVATE KEY-----\nMIIEfixtureCANARYkeyblockAAAAAAAAAAAAAAAAAA\nAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n-----END RSA PRIVATE KEY-----\nsk-ant-fixtureCANARYanthropic01\n"
    );
    lab.dev.answer("show interfaces status", &reply);
    // A secret of a line is typed by the engineer in the dialog; the
    // proposal names only where it goes.
    let slot = secret_lines::SLOT;
    let args = json!({
        "target": "SW1",
        "commands": [
            format!("username canary secret 9 {slot}"),
            format!("username canary2 password 0 {slot}"),
            format!("snmp-server community {slot} RO"),
            format!("tacacs-server key {slot}"),
            format!("crypto isakmp key {slot} address 192.0.2.99"),
            "interface Gi1/0/24",
            " description LAB-PORT",
        ],
        "reason": "rotate the lab's secrets",
        "verify_commands": ["show interfaces status"],
    });
    let typed_in_dialog = [
        (0, 0, "$9$fixtureCANARYhash"),
        (0, 1, "fixture-canary-password"),
        (0, 2, "fixture-canary-community"),
        (0, 3, "fixture-canary-tacacs"),
        (0, 4, "fixture-canary-psk"),
    ];
    let (outcome, c) = lab.propose_typing(args, &typed_in_dialog).await;
    assert_eq!(c.targets[0].secret_slots, [0, 1, 2, 3, 4]);
    // The lines went to the device with the values typed.
    let asked = lab.dev.asked().join("\n");
    assert!(
        asked.contains("crypto isakmp key fixture-canary-psk address 192.0.2.99")
            && asked.contains("snmp-server community fixture-canary-community RO"),
        "{asked}"
    );
    // What goes back to the assistant holds none of them, nor does the
    // application's log.
    let log = crate::applog::recent_lines().join("\n");
    for (_, _, value) in typed_in_dialog {
        let value = value.trim_start_matches("$9$");
        assert!(
            !outcome.text.contains(value),
            "{value} went to the assistant: {}",
            outcome.text
        );
        assert!(!log.contains(value), "{value} reached the log");
        for k in kept(&lab, &c.id) {
            assert!(!k.contains(value), "{value} was kept: {k}");
        }
    }
    // A value in a line the proposal gives is refused, the vault's own and
    // a provider's key alike, and the refusal quotes neither.
    for line in [
        format!(" description {pass}"),
        " description sk-ant-fixtureCANARYanthropic01".to_string(),
    ] {
        let out = lab
            .call(
                "propose_config_change",
                json!({ "target": "SW1", "commands": ["interface Gi1/0/24", line], "reason": "label" }),
            )
            .await;
        assert!(out.is_error, "{}", out.text);
        assert!(
            !out.text.contains(pass) && !out.text.contains("fixtureCANARY"),
            "{}",
            out.text
        );
    }
    let bodies: Vec<String> = {
        let conn = lab.state.db.lock().unwrap();
        let mut q = conn.prepare("SELECT body FROM ledger_body").unwrap();
        let rows = q.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    assert!(
        bodies.iter().any(|b| b.contains("show interfaces status")),
        "the reply was recorded"
    );
    let secrets = crate::mcp::vault_secrets(&lab.state);
    let changes: Vec<Change> = store::list(&lab.state.db.lock().unwrap(), Some("p1"), 100)
        .unwrap()
        .into_iter()
        .map(|c| for_export(c, &secrets))
        .collect();
    let exports = [
        export_md("lab", &changes),
        export_csv(&changes),
        serde_json::to_string(&lab.stored(&c.id)).unwrap(),
    ];
    // The tool call's arguments are kept in the activity list and digested
    // in the ledger: both from the arguments with every value through the
    // gate, so the digest is of nothing a secret could be found from.
    let call = records(&lab)
        .into_iter()
        .rev()
        .find(|(k, _)| k == "tool.call")
        .unwrap()
        .1;
    let row = crate::mcp::audit::list(&lab.state.db.lock().unwrap(), Some("p1"), 50)
        .unwrap()
        .into_iter()
        .find(|e| e.tool == "propose_config_change")
        .unwrap();
    for canary in CANARIES {
        assert!(
            !row.arguments.contains(canary),
            "{canary} is in the call's arguments: {}",
            row.arguments
        );
    }
    assert_eq!(
        call["arguments"],
        chain::digest(&row.arguments),
        "the digest is of the arguments as kept"
    );
    for canary in CANARIES {
        for b in &bodies {
            assert!(!b.contains(canary), "{canary} reached a ledger body: {b}");
        }
        for e in &exports {
            assert!(
                !e.contains(canary),
                "{canary} reached an export or the record: {e}"
            );
        }
    }
    verifies(&lab);
}

/// Everything the ledger and the change's exports keep: every body, the
/// stored record, and the Markdown, CSV and JSON exports.
fn kept(lab: &Lab, id: &str) -> Vec<String> {
    let mut out: Vec<String> = {
        let conn = lab.state.db.lock().unwrap();
        let mut q = conn.prepare("SELECT body FROM ledger_body").unwrap();
        let rows = q.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let secrets = crate::mcp::vault_secrets(&lab.state);
    let changes: Vec<Change> = store::list(&lab.state.db.lock().unwrap(), Some("p1"), 100)
        .unwrap()
        .into_iter()
        .map(|c| for_export(c, &secrets))
        .collect();
    out.extend([
        export_md("lab", &changes),
        export_csv(&changes),
        serde_json::to_string(&lab.stored(id)).unwrap(),
    ]);
    out
}

// A private key typed as change lines reaches the gate one line at a time,
// and a line of its body alone looks like nothing the gate knows.
#[tokio::test(flavor = "multi_thread")]
async fn a_private_key_typed_as_change_lines_is_kept_nowhere() {
    let lab = lab().await;
    let args = json!({
        "target": "SW1",
        "commands": [
            "crypto key import rsa LAB-KEY pem terminal",
            "-----BEGIN RSA PRIVATE KEY-----",
            "MIIEfixtureCANARYkeybodyAAAAAAAAAAAAAAAAAAAAAA",
            "AAAAfixtureCANARYkeybodyBBBBBBBBBBBBBBBBBBBBBB",
            "-----END RSA PRIVATE KEY-----",
            "quit",
        ],
        "reason": "load the lab's key",
        "verify_commands": ["show interfaces status"],
    });
    // A key given with a proposal was not read from the device, which
    // never shows one: it is refused, and kept nowhere.
    let out = lab.call("propose_config_change", args).await;
    assert!(
        out.is_error && out.text.contains("may be made up"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("fixtureCANARYkeybody"), "{}", out.text);
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.contains("fixtureCANARYkeybody") || a.starts_with("crypto key")),
        "{:?}",
        lab.dev.asked()
    );
    assert!(
        store::list(&lab.state.db.lock().unwrap(), Some("p1"), 10)
            .unwrap()
            .is_empty(),
        "nothing waits for a decision"
    );
    let bodies: Vec<String> = {
        let conn = lab.state.db.lock().unwrap();
        let mut q = conn.prepare("SELECT body FROM ledger_body").unwrap();
        let rows = q.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    for b in bodies {
        assert!(
            !b.contains("fixtureCANARYkeybody"),
            "a line of the key was kept: {b}"
        );
    }
    verifies(&lab);
}

// A line the gate cannot make safe would be shown to the engineer as the
// mark alone, and approving it would send what nobody saw.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_that_cannot_be_shown_is_refused_at_proposal() {
    let lab = lab().await;
    let args = json!({
        "target": "SW1",
        "commands": ["interface Gi1/0/24", " description LAB-PORT", "ip route 0.0.0.0 0.0.0.0 192.0.2.66 name $1$ab"],
        "reason": "label the spare port",
        "verify_commands": ["show interfaces status"],
    });
    let outcome = tokio::time::timeout(
        Duration::from_secs(60),
        lab.call("propose_config_change", args),
    )
    .await
    .expect("refused, not shown for a decision");
    assert!(
        outcome.is_error && outcome.text.contains("Line 3 of the change for SW1"),
        "{}",
        outcome.text
    );
    assert!(!outcome.text.contains("$1$ab"), "{}", outcome.text);
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("ip route") || a == "configure terminal"),
        "{:?}",
        lab.dev.asked()
    );
    assert!(
        store::list(&lab.state.db.lock().unwrap(), Some("p1"), 10)
            .unwrap()
            .is_empty(),
        "nothing waits for a decision"
    );
}

// A rollback is a device write: a record of it the ledger could not keep
// is said on the change, not only in the log.
#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_whose_lines_could_not_be_recorded_says_so() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        c.targets[0].message
    );
    lab.state.db.lock().unwrap().execute_batch("CREATE TRIGGER fixture_ledger_refuses_sent BEFORE INSERT ON ledger WHEN NEW.kind = 'change.sent' BEGIN SELECT RAISE(ABORT, 'fixture: not sent'); END;").unwrap();
    let back = lab.rollback(&c.id, 0).await;
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RolledBack, "{}", t.message);
    assert!(
        t.message.contains("The ledger could not record")
            && t.message.contains("fixture: not sent"),
        "{}",
        t.message
    );
}
