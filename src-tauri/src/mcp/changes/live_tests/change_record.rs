//! The change record a change board accepts: made from the ledger, with
//! every field, secrets out, its hash in the chain, and no say in what is
//! approved.

use super::*;
use crate::mcp::fake_device::{COMMUNITY, PASSWORD};
use crate::mcp::ledger as chain;

fn exported(lab: &Lab, id: &str, format: record::Format) -> Vec<u8> {
    record::export(&lab.state, "p1", id, format).unwrap()
}

fn as_json(lab: &Lab, id: &str) -> Value {
    serde_json::from_slice(&exported(lab, id, record::Format::Json)).unwrap()
}

fn edit(ticket: &str, class: &str, window: &str, confirmed: bool) -> record::Edit {
    record::Edit {
        ticket: ticket.into(),
        change_type: class.into(),
        window: window.into(),
        confirmed,
        approver: String::new(),
    }
}

/// Proposes, and approves what is shown with the ticket, class and window
/// the engineer sets.
async fn proposed_with(lab: &Lab, mut args: Value, given: Option<record::Edit>) -> Change {
    args["verify_commands"] = args
        .get("verify_commands")
        .cloned()
        .unwrap_or(json!(["show interfaces status"]));
    let (_, id) = lab
        .when_shown(lab.call("propose_config_change", args), |c| {
            let (approve, typed) = all(&c);
            decide_with_request(
                &lab.state,
                &lab.hub,
                &c.id,
                approve,
                &typed,
                None,
                given,
                Default::default(),
            )
            .unwrap();
            c.id
        })
        .await;
    store::get(&lab.state.db.lock().unwrap(), &id)
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_through_a_regression_and_an_approved_rollback_exports_with_every_field() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    args["ticket"] = json!("CHG-1001");
    args["change_type"] = json!("normal");
    args["window"] = json!("2026-12-05 22:00-23:00 UTC");
    let c = proposed_with(
        &lab,
        args,
        Some(edit(
            "CHG-1002",
            "normal",
            "2026-12-05 22:00-23:00 UTC",
            false,
        )),
    )
    .await;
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

    let r = as_json(&lab, &c.id);
    assert_eq!(r["request"]["ticket"], "CHG-1002");
    assert_eq!(r["request"]["by"], "engineer");
    assert_eq!(
        r["request"]["asGivenByProposer"]["ticket"], "CHG-1001",
        "what the proposer gave stays in the record"
    );
    assert_eq!(r["request"]["asGivenByProposer"]["by"], "proposer");
    assert_eq!(r["requester"]["proposer"], "test-client 1 (MCP)");
    assert_eq!(r["approver"]["decidedBy"], "operator");
    assert_eq!(r["approver"]["osAccount"], chain::os_account());
    let d = &r["devices"][0];
    assert_eq!(d["device"], "SW1");
    assert!(d["commands"].to_string().contains("description LAB-PORT"));
    assert!(
        d["predictedDiff"]
            .as_str()
            .is_some_and(|s| s.contains("LAB-PORT")),
        "{d}"
    );
    assert!(
        d["actualDiff"]
            .as_str()
            .is_some_and(|s| s.contains("LAB-PORT")),
        "{d}"
    );
    assert_eq!(d["configBeforeSha256"].as_str().map(str::len), Some(64));
    assert!(!d["timer"].is_null() || !d["rollbackPlan"].is_null());
    assert!(
        !r["exchanges"].as_array().unwrap().is_empty(),
        "every command and reply, with times"
    );
    assert!(r["exchanges"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["atMs"].as_i64().unwrap_or(0) > 0 && e["clock"] == "computed"));
    assert!(
        !r["baseline"].as_array().unwrap().is_empty()
            && !r["checks"].as_array().unwrap().is_empty()
    );
    assert!(!r["confirm"].as_array().unwrap().is_empty());
    let rolled = &r["rollbacksAndKeeps"][0];
    assert_eq!(rolled["change"], back.id.as_str());
    assert_eq!(rolled["kind"], "rollback");
    assert!(rolled["mechanism"].is_string(), "{rolled}");
    assert!(!rolled["exchanges"].as_array().unwrap().is_empty());
    assert_eq!(rolled["decision"]["decidedBy"], "operator");
    assert!(
        rolled["outcome"].is_object(),
        "the rollback's outcome is in the record"
    );
    assert_eq!(r["ledger"]["intact"], true);
    assert!(r["ledger"]["headHash"].is_string());

    // The PDF is a PDF, and the two exports are each in the chain with the
    // hash of their exact bytes.
    let pdf = exported(&lab, &c.id, record::Format::Pdf);
    assert!(pdf.starts_with(b"%PDF"));
    let json_bytes = exported(&lab, &c.id, record::Format::Json);
    let recs = chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap();
    let kept: Vec<&Value> = recs
        .iter()
        .filter(|(_, k, _, _)| k == "change.record_exported")
        .map(|(_, _, _, b)| b)
        .collect();
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert!(kept
        .iter()
        .any(|b| b["format"] == "pdf" && b["sha256"] == chain::sha256_hex(&pdf).as_str()));
    assert!(kept
        .iter()
        .any(|b| b["format"] == "json" && b["length"] == json_bytes.len()));
    assert!(
        chain::verify(&lab.state.db.lock().unwrap(), &chain::project_chain("p1"))
            .unwrap()
            .ok()
    );
    // The markdown the PDF is laid out from names the key fingerprint line.
    assert!(record::markdown(&r).contains("Signing key fingerprint"));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_export_holds_a_secret_or_an_unkeyed_hash_of_the_configuration_with_one() {
    let lab = lab().await;
    let raw = lab.running_text();
    assert!(
        raw.contains(PASSWORD) || raw.contains(COMMUNITY),
        "the fake's configuration holds fixture secrets"
    );
    let c = proposed_with(&lab, description_on_spare(), None).await;
    let json_bytes = exported(&lab, &c.id, record::Format::Json);
    let text = String::from_utf8(json_bytes.clone()).unwrap();
    assert!(
        !text.contains(PASSWORD) && !text.contains(COMMUNITY),
        "{text}"
    );
    let kept = record::local_fingerprint(&lab.state.db.lock().unwrap(), &c.id, 0)
        .expect("the keyed fingerprint is kept on this computer");
    assert_eq!(kept.len(), 64);
    assert!(
        !text.contains(&kept),
        "the keyed fingerprint is never exported"
    );
    assert!(
        !text.contains(&chain::sha256_hex(raw.as_bytes())),
        "no unkeyed hash of the configuration as the device holds it"
    );
    let md = record::markdown(&serde_json::from_slice(&json_bytes).unwrap());
    assert!(!md.contains(PASSWORD) && !md.contains(COMMUNITY) && !md.contains(&kept));
    // The record's own fingerprint is of the redacted snapshot.
    let before = &serde_json::from_str::<Value>(&text).unwrap()["devices"][0]["configBeforeSha256"];
    assert_eq!(
        before.as_str(),
        Some(chain::sha256_hex(c.targets[0].snapshot.as_bytes()).as_str())
    );
}

// Without a policy the record's approval holds exactly the fields it held
// before second approvers existed; with one, the name typed is there.
#[tokio::test(flavor = "multi_thread")]
async fn the_second_approver_is_in_the_record_only_when_one_was_named() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    let r = as_json(&lab, &c.id);
    let fields: Vec<&str> = r["approver"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        fields,
        [
            "approvedSeqs",
            "atMs",
            "clock",
            "decidedBy",
            "deniedSeqs",
            "nameTypedFor",
            "note",
            "osAccount",
            "seq"
        ],
        "{r}"
    );

    crate::policy::hold_for_test(json!({ "requireApprover": true }));
    let mut named = edit("", "", "", false);
    named.approver = "Bob Example".into();
    let c = proposed_with(&lab, description_on_spare(), Some(named)).await;
    let r = as_json(&lab, &c.id);
    assert_eq!(r["approver"]["secondApprover"], "Bob Example", "{r}");
    assert!(record::markdown(&r).contains("- Second approver: Bob Example\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposers_ticket_is_shown_as_the_proposers_until_the_engineer_confirms_it() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["ticket"] = json!("CHG-7");
    args["change_type"] = json!("standard");
    let c = proposed_with(&lab, args.clone(), None).await;
    assert_eq!(
        (c.request.by.as_str(), c.request.ticket.as_str()),
        ("proposer", "CHG-7")
    );
    let r = as_json(&lab, &c.id);
    assert_eq!(r["request"]["by"], "proposer");
    let confirmed = proposed_with(&lab, args, Some(edit("CHG-7", "standard", "", true))).await;
    assert_eq!(confirmed.request.by, "engineer", "ticked as right");
    assert_eq!(as_json(&lab, &confirmed.id)["request"]["by"], "engineer");
}

#[tokio::test(flavor = "multi_thread")]
async fn neither_emergency_nor_standard_skips_the_typed_name() {
    for class in ["emergency", "standard", "normal"] {
        let lab = lab().await;
        let args = json!({ "target": "SW1", "commands": [typed_route()], "reason": "test", "verify_commands": [], "change_type": class, "ticket": "CHG-9", "window": "now" });
        let (_, id) = lab
            .when_shown(lab.call("propose_config_change", args), |c| {
                assert_eq!(c.targets[0].assessment.class, risk::Class::High);
                // Setting the request, and ticking it right, still needs the name.
                let refused = decide_with_request(
                    &lab.state,
                    &lab.hub,
                    &c.id,
                    vec![0],
                    &[],
                    None,
                    Some(edit("CHG-9", class, "now", true)),
                    Default::default(),
                )
                .unwrap_err();
                assert!(refused.contains("type its name"), "{class}: {refused}");
                let wrong = decide_with_request(
                    &lab.state,
                    &lab.hub,
                    &c.id,
                    vec![0],
                    &["x".into()],
                    None,
                    Some(edit("CHG-9", class, "now", true)),
                    Default::default(),
                );
                assert!(wrong.is_err(), "{class}");
                assert!(lab.hub.is_waiting(&c.id));
                decide_with_request(
                    &lab.state,
                    &lab.hub,
                    &c.id,
                    vec![0],
                    &["SW1".into()],
                    None,
                    Some(edit("CHG-9", class, "now", true)),
                    Default::default(),
                )
                .unwrap();
                c.id
            })
            .await;
        let r = as_json(&lab, &id);
        assert_eq!(r["request"]["changeType"], class);
        assert_eq!(r["approver"]["nameTypedFor"][0], "SW1");
    }
}

fn typed_route() -> &'static str {
    "ip route 198.51.100.0 255.255.255.0 192.0.2.1"
}

#[tokio::test(flavor = "multi_thread")]
async fn a_class_that_is_not_one_is_refused_and_a_bad_edit_decides_nothing() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["change_type"] = json!("urgent");
    let out = lab.call("propose_config_change", args).await;
    assert!(
        out.text.contains("standard, normal or emergency"),
        "{}",
        out.text
    );
    let (_, id) = lab
        .when_shown(
            lab.call("propose_config_change", description_on_spare()),
            |c| {
                let bad = decide_with_request(
                    &lab.state,
                    &lab.hub,
                    &c.id,
                    vec![0],
                    &[],
                    None,
                    Some(edit("", "urgent", "", false)),
                    Default::default(),
                );
                assert!(bad.is_err() && lab.hub.is_waiting(&c.id));
                decide_as_operator(&lab.state, &lab.hub, &c.id, Vec::new(), &[], None).unwrap();
                c.id
            },
        )
        .await;
    assert_eq!(
        store::get(&lab.state.db.lock().unwrap(), &id)
            .unwrap()
            .unwrap()
            .status,
        ChangeStatus::Denied
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_that_disagrees_with_the_ledger_is_not_exported() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    assert!(record::export(&lab.state, "p1", &c.id, record::Format::Json).is_ok());
    let mut changed = c.clone();
    changed.reason = "something else".into();
    store::put(&lab.state.db.lock().unwrap(), &changed).unwrap();
    let before = chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1"))
        .unwrap()
        .len();
    let e = record::export(&lab.state, "p1", &c.id, record::Format::Json).unwrap_err();
    assert!(e.contains("disagree") && e.contains("why"), "{e}");
    let mut moved = c.clone();
    moved.targets[0].commands.push(" shutdown".into());
    store::put(&lab.state.db.lock().unwrap(), &moved).unwrap();
    assert!(
        record::export(&lab.state, "p1", &c.id, record::Format::Json)
            .unwrap_err()
            .contains("which lines")
    );
    let after = chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap();
    assert_eq!(
        after.len(),
        before,
        "a refused export adds nothing to the chain"
    );
    assert!(
        after
            .iter()
            .any(|(_, k, _, _)| k == "change.record_exported"),
        "the first export is in the chain"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chain_that_does_not_verify_exports_nothing() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    {
        let conn = lab.state.db.lock().unwrap();
        conn.execute_batch("DROP TRIGGER ledger_body_erased_under_permit; DROP TRIGGER ledger_body_delete_with_record;").unwrap();
        conn.execute(
            "UPDATE ledger_body SET body = '{\"change\":\"x\"}' WHERE chain = ?1 AND seq = 2",
            [chain::project_chain("p1")],
        )
        .unwrap();
    }
    let e = record::export(&lab.state, "p1", &c.id, record::Format::Json).unwrap_err();
    assert!(e.contains("does not verify"), "{e}");
}

// The checkpoints taken out leave a chain that agrees with itself. No
// record is made from it, and the export does not sign it in passing.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_whose_checkpoints_were_taken_out_exports_nothing_and_is_not_signed() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    crate::mcp::ledger_sign::checkpoint_all(&lab.state, "test");
    assert!(record::export(&lab.state, "p1", &c.id, record::Format::Json).is_ok());
    lab.state
        .db
        .lock()
        .unwrap()
        .execute_batch("DROP TRIGGER ledger_checkpoint_no_delete; DELETE FROM ledger_checkpoint WHERE chain = 'project:p1';")
        .unwrap();
    let why = record::export(&lab.state, "p1", &c.id, record::Format::Json).unwrap_err();
    assert!(why.contains("missing"), "{why}");
    assert!(why.contains("nothing is signed"), "{why}");
    let left: i64 = lab
        .state
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM ledger_checkpoint WHERE chain = 'project:p1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

// Someone holding the database drops the append-only triggers, changes the
// decision's OS account, and makes every hash after it again: the chain
// agrees with itself, and only the checkpoint signed before says it was
// rewritten. No record is made from it, and the export signs nothing of
// the rewritten head with this computer's key first.
#[tokio::test(flavor = "multi_thread")]
async fn a_rewritten_chain_its_signed_checkpoint_disowns_exports_nothing_and_is_not_signed() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    assert!(record::export(&lab.state, "p1", &c.id, record::Format::Json).is_ok());
    let name = chain::project_chain("p1");
    let checkpoints = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row(
            "SELECT count(*) FROM ledger_checkpoint WHERE chain = ?1",
            [&name],
            |r| r.get(0),
        )
        .unwrap()
    };
    let signed = checkpoints(&lab.state.db.lock().unwrap());
    assert!(
        signed > 0,
        "the first export signed a checkpoint of the chain"
    );
    {
        let conn = lab.state.db.lock().unwrap();
        conn.execute_batch(
            "DROP TRIGGER ledger_no_update; DROP TRIGGER ledger_body_erased_under_permit;",
        )
        .unwrap();
        let decision: (i64, String) = conn
            .query_row("SELECT l.seq, b.body FROM ledger l JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq WHERE l.chain = ?1 AND l.kind = 'change.decision'", [&name], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        let mut body: Value = serde_json::from_str(&decision.1).unwrap();
        body["osAccount"] = json!("someone-else");
        let forged = chain::canonical(&body);
        conn.execute(
            "UPDATE ledger_body SET body = ?2 WHERE chain = ?1 AND seq = ?3",
            rusqlite::params![name, forged, decision.0],
        )
        .unwrap();
        let all: Vec<(i64, i64, String, Option<String>, String, String)> = {
            let mut q = conn.prepare("SELECT seq, at_ms, kind, project_id, actor, body_hash FROM ledger WHERE chain = ?1 ORDER BY seq").unwrap();
            q.query_map([&name], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
        };
        let mut prev = chain::GENESIS.to_string();
        for (seq, at_ms, kind, project_id, actor, body_hash) in all {
            let body_hash = if seq == decision.0 {
                chain::sha256_hex(forged.as_bytes())
            } else {
                body_hash
            };
            let fields = json!({ "chain": name, "seq": seq, "atMs": at_ms, "kind": kind, "projectId": project_id, "actor": actor, "bodyHash": body_hash, "prevHash": prev });
            let hash = chain::sha256_hex(chain::canonical(&fields).as_bytes());
            conn.execute("UPDATE ledger SET body_hash = ?3, prev_hash = ?4, hash = ?5 WHERE chain = ?1 AND seq = ?2", rusqlite::params![name, seq, body_hash, prev, hash]).unwrap();
            prev = hash;
        }
        assert!(
            chain::verify(&conn, &name).unwrap().ok(),
            "the rewritten chain agrees with itself"
        );
    }
    let records = chain::records(&lab.state.db.lock().unwrap(), &name)
        .unwrap()
        .len();
    let e = record::export(&lab.state, "p1", &c.id, record::Format::Json)
        .expect_err("a rewritten chain is not exported");
    assert!(e.contains("rewritten"), "{e}");
    let conn = lab.state.db.lock().unwrap();
    assert_eq!(
        checkpoints(&conn),
        signed,
        "nothing of the rewritten head was signed"
    );
    assert_eq!(
        chain::records(&conn, &name).unwrap().len(),
        records,
        "a refused export adds nothing to the chain"
    );
}

// A device stopped before anything was pushed to it or read from it has no
// configuration after the change: its record says none rather than giving
// the SHA-256 of an empty text as the hash of a read that never happened.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_never_read_after_the_change_has_no_after_hash() {
    let lab = lab_as(FakeKind::Eos).await;
    lab.dev.eos_session_left_open("maint-fixture");
    let args = json!({ "target": "SW1", "commands": ["snmp-server location fixture-lab"], "reason": "say where it is" });
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::PushFailed,
        "{}",
        c.targets[0].message
    );
    let r = as_json(&lab, &c.id);
    let d = &r["devices"][0];
    assert!(d["configAfterSha256"].is_null(), "{d}");
    assert_ne!(d["configAfterSha256"], chain::sha256_hex(b""), "{d}");
    assert!(
        !record::markdown(&r).contains(&chain::sha256_hex(b"")),
        "the PDF names no hash of an empty read"
    );
}

/// The project's and the application's chains exported as Export ledger
/// saves them, with the fingerprint of the key that signed them.
fn ledger_export(lab: &Lab) -> (String, String) {
    let text = crate::mcp::ledger_file::export_signed(
        &lab.state,
        &[chain::project_chain("p1"), chain::APP_CHAIN.to_string()],
        9_000,
    )
    .unwrap();
    let fp = crate::mcp::ledger_sign::current_fingerprint(&lab.state.db.lock().unwrap())
        .unwrap()
        .expect("the chains are signed");
    (text, fp)
}

/// Runs `--verify-audit` on `ledger` with `--key` for each of `keys` and a
/// `--change-record` for each file, written beside each other for the run.
fn verify_audit(ledger: &str, keys: &[&str], files: &[(&str, &[u8])]) -> (i32, String) {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let ledger_path = dir.join("ledger.jsonl");
    std::fs::write(&ledger_path, ledger).unwrap();
    let mut args = vec![
        "corelens-desktop-ai".to_string(),
        "--verify-audit".to_string(),
        ledger_path.display().to_string(),
    ];
    for k in keys {
        args.extend(["--key".to_string(), k.to_string()]);
    }
    for (name, bytes) in files {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        args.extend(["--change-record".to_string(), p.display().to_string()]);
    }
    crate::mcp::ledger_file::run_cli(&args)
}

/// The sequence of the export record the ledger keeps for `bytes`.
fn export_seq(lab: &Lab, bytes: &[u8]) -> i64 {
    let sha = chain::sha256_hex(bytes);
    let recs = chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap();
    recs.iter()
        .find(|(_, k, _, b)| k == "change.record_exported" && b["sha256"] == sha.as_str())
        .map(|(s, _, _, _)| *s)
        .expect("the export is recorded")
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_audit_confirms_an_exported_record_and_nothing_else() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    let json_bytes = exported(&lab, &c.id, record::Format::Json);
    let pdf = exported(&lab, &c.id, record::Format::Pdf);
    let (ledger, fp) = ledger_export(&lab);

    let (code, out) = verify_audit(
        &ledger,
        &[&fp],
        &[("record.json", &json_bytes), ("record.pdf", &pdf)],
    );
    assert_eq!(code, 0, "{out}");
    for (name, format, bytes) in [
        ("record.json", "json", &json_bytes),
        ("record.pdf", "pdf", &pdf),
    ] {
        let seq = export_seq(&lab, bytes);
        let line = out
            .lines()
            .find(|l| l.contains(name))
            .unwrap_or_else(|| panic!("{out}"));
        assert!(
            line.contains(&format!(
                "matches the export of change {} as {format}, record {seq} of project:p1 at ",
                c.id
            )),
            "{line}"
        );
        assert!(line.contains(&chain::sha256_hex(bytes)), "{line}");
    }

    // One byte changed: the file is not the one exported.
    let mut changed = json_bytes.clone();
    let mid = changed.len() / 2;
    changed[mid] ^= 0x01;
    let (code, out) = verify_audit(&ledger, &[&fp], &[("changed.json", &changed)]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("changed.json: NOT CONFIRMED: matches no change-record export"),
        "{out}"
    );
    assert!(!out.contains("matches the export of change"), "{out}");

    // A record of the same change made here but never exported.
    let never = {
        let conn = lab.state.db.lock().unwrap();
        serde_json::to_vec_pretty(
            &record::build(
                &conn,
                "p1",
                &c.id,
                &crate::mcp::redact::Secrets::default(),
                1,
            )
            .unwrap(),
        )
        .unwrap()
    };
    assert_ne!(never, json_bytes);
    let (code, out) = verify_audit(&ledger, &[&fp], &[("never.json", &never)]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("never.json: NOT CONFIRMED: matches no change-record export"),
        "{out}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_audit_refuses_a_match_in_a_chain_that_does_not_verify() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    let genuine = exported(&lab, &c.id, record::Format::Json);
    let (ledger, fp) = ledger_export(&lab);

    // Without a pinned key no chain holds, so nothing is confirmed.
    let (code, out) = verify_audit(&ledger, &[], &[("record.json", &genuine)]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("record.json: NOT CONFIRMED: its hash is the one record")
            && out.contains("that chain does not verify"),
        "{out}"
    );

    // The export's record rewritten to vouch for another file: that file
    // matches it, and the chain, broken, refuses it.
    let forged = b"{\"change\":\"forged\"}".to_vec();
    let sha = chain::sha256_hex(&genuine);
    let mut rewritten = 0;
    let tampered: String = ledger
        .lines()
        .map(|l| {
            let mut v: Value = serde_json::from_str(l).unwrap();
            if v["kind"] == "change.record_exported" && v["body"]["sha256"] == sha.as_str() {
                v["body"]["sha256"] = json!(chain::sha256_hex(&forged));
                v["body"]["length"] = json!(forged.len());
                rewritten += 1;
            }
            format!("{v}\n")
        })
        .collect();
    assert_eq!(rewritten, 1);
    let (code, out) = verify_audit(
        &tampered,
        &[&fp],
        &[("forged.json", &forged), ("record.json", &genuine)],
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("project:p1: BROKEN at record"), "{out}");
    assert!(
        out.contains("forged.json: NOT CONFIRMED: its hash is the one record")
            && out.contains("that chain does not verify"),
        "{out}"
    );
    assert!(
        out.contains("record.json: NOT CONFIRMED: matches no change-record export"),
        "{out}"
    );
    assert!(!out.contains("matches the export of change"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_audit_refuses_an_export_record_added_before_the_chains_start() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    let genuine = exported(&lab, &c.id, record::Format::Json);
    let (ledger, fp) = ledger_export(&lab);

    // A line numbered 0, which no chain holds, vouching for another file.
    let forged = b"{\"change\":\"forged\"}".to_vec();
    let line = json!({
        "type": "record", "chain": chain::project_chain("p1"), "seq": 0, "atMs": 0, "kind": "change.record_exported",
        "projectId": "p1", "actor": "app", "bodyHash": "00", "prevHash": "00", "hash": "00",
        "body": { "change": "c-forged", "format": "pdf", "sha256": chain::sha256_hex(&forged), "length": forged.len() },
    });
    let mut lines: Vec<String> = ledger.lines().map(str::to_string).collect();
    lines.insert(1, line.to_string());
    let tampered: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let (code, out) = verify_audit(
        &tampered,
        &[&fp],
        &[("forged.pdf", &forged), ("record.json", &genuine)],
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("project:p1: BROKEN at record 0"), "{out}");
    assert!(out.contains("forged.pdf: NOT CONFIRMED"), "{out}");
    assert!(!out.contains("matches the export of change"), "{out}");
}
