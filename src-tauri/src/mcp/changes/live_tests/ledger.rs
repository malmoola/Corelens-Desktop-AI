//! The ledger at the wire: every command a change sends and every decision
//! is a record, and the decision and the push's start are written before
//! anything is written to a device.

use super::*;
use crate::mcp::ledger as chain;

/// Every record of the project's chain: its kind and body, oldest first.
fn records(lab: &Lab) -> Vec<(String, Value)> {
    chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap().into_iter().map(|(_, kind, _, body)| (kind, body)).collect()
}

/// The records of one change, in order.
fn of_change(lab: &Lab, id: &str) -> Vec<(String, Value)> {
    records(lab).into_iter().filter(|(_, b)| b["change"] == id).collect()
}

/// The commands a change's wire recorded in one step, in order.
fn sent(recs: &[(String, Value)], step: &str) -> Vec<Value> {
    recs.iter().filter(|(k, b)| k == wire::SENT && b["step"] == step).map(|(_, b)| b.clone()).collect()
}

/// What the device was asked, without what the login sends on its own.
fn asked_by_wire(lab: &Lab, from: usize) -> Vec<String> {
    lab.dev.asked().into_iter().skip(from).filter(|c| !c.starts_with("terminal ") && !c.starts_with("set cli ")).collect()
}

fn verifies(lab: &Lab) {
    let v = chain::verify(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap();
    assert!(v.ok(), "{v:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_change_writes_every_step_and_every_command_in_order() {
    let lab = lab().await;
    let start = lab.dev.asked().len();
    let (outcome, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(c.targets[0].status, TargetStatus::Verified, "{}", outcome.text);
    let recs = of_change(&lab, &c.id);
    let kinds: Vec<&str> = recs.iter().map(|(k, _)| k.as_str()).collect();
    // The steps, in order, with the wire's records between them.
    let steps: Vec<&str> = kinds.iter().copied().filter(|k| *k != wire::SENT).collect();
    assert_eq!(steps, ["change.proposed", "change.shown", "change.decision", "change.push_started", "change.check", "change.check", "change.confirm", "change.device", "change.finished"], "{kinds:?}");
    let at = |k: &str| kinds.iter().position(|x| *x == k).unwrap();
    let first_sent = kinds.iter().position(|k| *k == wire::SENT).unwrap();
    assert!(at("change.proposed") < first_sent && first_sent < at("change.shown"), "the proposal's reads come between: {kinds:?}");
    let last_sent = kinds.iter().rposition(|k| *k == wire::SENT).unwrap();
    assert!(at("change.push_started") < last_sent && last_sent < at("change.confirm"), "{kinds:?}");
    // Nothing sent between the proposal being shown and the push starting.
    assert!(kinds[at("change.shown")..at("change.push_started")].iter().all(|k| *k != wire::SENT), "{kinds:?}");
    // The decision says who, from which account, and that the name was typed.
    let decision = &recs[at("change.decision")].1;
    assert_eq!((decision["decidedBy"].as_str(), decision["approved"].clone(), decision["typed"].clone()), (Some("operator"), json!([0]), json!([0])), "{decision}");
    assert!(decision["osAccount"].as_str().is_some_and(|a| !a.is_empty()), "{decision}");
    // Every command the device was asked is a record, in the order asked,
    // with its device, address and reply.
    let wire_said: Vec<String> = sent(&recs, "proposal").into_iter().chain(sent(&recs, "push")).map(|b| b["command"].as_str().unwrap().trim().to_string()).collect();
    // The fake keeps each line as its line editor reads it, without the indent.
    assert_eq!(wire_said, asked_by_wire(&lab, start), "every command sent, and only those");
    let pushed = sent(&recs, "push");
    assert!(pushed.iter().any(|b| b["command"] == " description LAB-PORT"), "{pushed:?}");
    assert!(pushed.iter().all(|b| b["device"] == "SW1" && b["address"] == "127.0.0.1" && b["sentMs"].is_i64() && b.get("reply").is_some()), "{pushed:?}");
    // The tool call itself follows, as a hash and a length.
    let call = records(&lab).into_iter().rev().find(|(k, _)| k == "tool.call").unwrap().1;
    assert_eq!(call["tool"], "propose_config_change");
    assert!(call["result"]["sha256"].as_str().is_some_and(|h| h.len() == 64) && call["result"]["length"].as_u64().is_some_and(|n| n > 0), "{call}");
    verifies(&lab);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_and_a_save_are_written_before_they_reach_the_device() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(c.targets[0].status, TargetStatus::VerifyFailed, "{}", c.targets[0].message);
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(back.targets[0].status, TargetStatus::RolledBack, "{}", back.targets[0].message);
    let recs = of_change(&lab, &c.id);
    let kinds: Vec<&str> = recs.iter().map(|(k, _)| k.as_str()).collect();
    let started = kinds.iter().position(|k| *k == "change.rollback_started").expect("the rollback's start is recorded");
    let first = recs.iter().position(|(k, b)| k == wire::SENT && b["step"] == "rollback").expect("what the rollback sent is recorded");
    assert!(started < first, "{kinds:?}");
    assert!(sent(&recs, "rollback").iter().any(|b| b["command"].as_str().is_some_and(|c| c.starts_with("configure replace flash:corelens-")) && b["answers"].as_array().is_some_and(|a| !a.is_empty())), "the answers typed are recorded: {:?}", sent(&recs, "rollback"));
    assert_eq!(recs.last().map(|(k, b)| (k.as_str(), b["status"].clone())), Some(("change.rollback", json!("rolledBack"))));

    let (_, id) = tokio::join!(lab.call("propose_save_config", json!({ "target": "SW1", "reason": "keep it" })), async {
        let c = lab.pending().await;
        decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap();
        c.id
    });
    let recs = of_change(&lab, &id);
    let kinds: Vec<&str> = recs.iter().map(|(k, _)| k.as_str()).filter(|k| *k != wire::SENT).collect();
    assert_eq!(kinds, ["change.proposed", "change.shown", "change.decision", "change.save_started", "change.save", "change.finished"]);
    assert!(sent(&recs, "proposal").iter().any(|b| b["command"] == "show startup-config"), "the save proposal's own read is recorded");
    assert!(sent(&recs, "save").iter().any(|b| b["command"].as_str().is_some_and(|c| c.starts_with("copy running-config startup-config") || c.starts_with("write"))), "{:?}", sent(&recs, "save"));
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
            *mark.lock().unwrap() = lab.dev.asked().len();
            // Login and its reads, the copy, then configuration mode: the
            // device goes on the first configuration line.
            let reads = 5;
            lab.dev.drop_after(lab.counted() + reads);
            all(c)
        })
        .await;
    let recs = of_change(&lab, &c.id);
    let kinds: Vec<&str> = recs.iter().map(|(k, _)| k.as_str()).collect();
    let started = kinds.iter().position(|k| *k == "change.push_started").expect("the push's start is recorded");
    let pushed = sent(&recs, "push");
    assert!(recs.iter().position(|(k, b)| k == wire::SENT && b["step"] == "push").is_some_and(|i| i > started), "{kinds:?}");
    let asked = asked_by_wire(&lab, *mark.lock().unwrap());
    assert!(!asked.is_empty() && asked.iter().any(|a| a.starts_with("copy running-config")), "the push got under way: {asked:?}");
    let recorded: Vec<&str> = pushed.iter().map(|b| b["command"].as_str().unwrap().trim()).collect();
    assert_eq!(recorded[..asked.len()], asked.iter().map(String::as_str).collect::<Vec<_>>()[..], "every command the device was sent is a record, in order");
    assert!(pushed[asked.len() - 1].get("error").is_some(), "the one it dropped on has no reply: {:?}", pushed[asked.len() - 1]);
    assert_ne!(c.targets[0].status, TargetStatus::Verified, "{}", c.targets[0].message);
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
    assert!(lab.dev.asked().len() == *mark.lock().unwrap(), "nothing after the proposal's reads: {:?}", lab.asked_since(*mark.lock().unwrap()));
    assert_eq!(lab.dev.running(), before);
    assert_eq!(c.status, ChangeStatus::Failed);
    assert_eq!(c.targets[0].status, TargetStatus::PushFailed, "{}", c.targets[0].message);
    assert!(c.note.contains("nothing was sent") && c.note.contains("fixture: the ledger refuses"), "{}", c.note);
    assert!(outcome.text.contains("nothing was sent"), "{}", outcome.text);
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
    assert_eq!(lab.dev.asked().len(), *mark.lock().unwrap(), "{:?}", lab.asked_since(*mark.lock().unwrap()));
    assert_eq!(c.targets[0].status, TargetStatus::PushFailed, "{}", c.targets[0].message);
    assert!(c.targets[0].message.contains("fixture: no push"), "{}", c.targets[0].message);
    assert!(of_change(&lab, &c.id).iter().any(|(k, _)| k == "change.decision"));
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
    let args = json!({
        "target": "SW1",
        "commands": [
            "username canary secret 9 $9$fixtureCANARYhash",
            "username canary2 password 0 fixture-canary-password",
            "snmp-server community fixture-canary-community RO",
            "tacacs-server key fixture-canary-tacacs",
            "crypto isakmp key fixture-canary-psk address 192.0.2.99",
            "interface Gi1/0/24",
            format!(" description {pass}"),
            " description sk-ant-fixtureCANARYanthropic01",
            " description sk-proj-fixtureCANARYopenaiKEY0001",
        ],
        "reason": "rotate the lab's secrets",
        "verify_commands": ["show interfaces status"],
    });
    let (_, c) = lab.propose_and(args, all).await;
    assert!(c.targets[0].touches_secret);
    // The lines went to the device as typed.
    let asked = lab.dev.asked().join("\n");
    assert!(asked.contains("fixture-canary-psk") && asked.contains(pass), "{asked}");
    let bodies: Vec<String> = {
        let conn = lab.state.db.lock().unwrap();
        let mut q = conn.prepare("SELECT body FROM ledger_body").unwrap();
        let rows = q.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    assert!(bodies.iter().any(|b| b.contains("show interfaces status")), "the reply was recorded");
    let secrets = crate::mcp::vault_secrets(&lab.state);
    let changes: Vec<Change> = store::list(&lab.state.db.lock().unwrap(), Some("p1"), 100).unwrap().into_iter().map(|c| for_export(c, &secrets)).collect();
    let exports = [export_md("lab", &changes), export_csv(&changes), serde_json::to_string(&lab.stored(&c.id)).unwrap()];
    for canary in CANARIES {
        for b in &bodies {
            assert!(!b.contains(canary), "{canary} reached a ledger body: {b}");
        }
        for e in &exports {
            assert!(!e.contains(canary), "{canary} reached an export or the record: {e}");
        }
    }
    verifies(&lab);
}
