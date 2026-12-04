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
    record::Edit { ticket: ticket.into(), change_type: class.into(), window: window.into(), confirmed }
}

/// Proposes, and approves what is shown with the ticket, class and window
/// the engineer sets.
async fn proposed_with(lab: &Lab, mut args: Value, given: Option<record::Edit>) -> Change {
    args["verify_commands"] = args.get("verify_commands").cloned().unwrap_or(json!(["show interfaces status"]));
    let (_, id) = lab
        .when_shown(lab.call("propose_config_change", args), |c| {
            let (approve, typed) = all(&c);
            decide_with_request(&lab.state, &lab.hub, &c.id, approve, &typed, None, given).unwrap();
            c.id
        })
        .await;
    store::get(&lab.state.db.lock().unwrap(), &id).unwrap().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_through_a_regression_and_an_approved_rollback_exports_with_every_field() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    args["ticket"] = json!("CHG-1001");
    args["change_type"] = json!("normal");
    args["window"] = json!("2026-12-05 22:00-23:00 UTC");
    let c = proposed_with(&lab, args, Some(edit("CHG-1002", "normal", "2026-12-05 22:00-23:00 UTC", false))).await;
    assert_eq!(c.targets[0].status, TargetStatus::VerifyFailed, "{}", c.targets[0].message);
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(back.targets[0].status, TargetStatus::RolledBack, "{}", back.targets[0].message);

    let r = as_json(&lab, &c.id);
    assert_eq!(r["request"]["ticket"], "CHG-1002");
    assert_eq!(r["request"]["by"], "engineer");
    assert_eq!(r["request"]["asGivenByProposer"]["ticket"], "CHG-1001", "what the proposer gave stays in the record");
    assert_eq!(r["request"]["asGivenByProposer"]["by"], "proposer");
    assert_eq!(r["requester"]["proposer"], "test-client 1 (MCP)");
    assert_eq!(r["approver"]["decidedBy"], "operator");
    assert_eq!(r["approver"]["osAccount"], chain::os_account());
    let d = &r["devices"][0];
    assert_eq!(d["device"], "SW1");
    assert!(d["commands"].to_string().contains("description LAB-PORT"));
    assert!(d["predictedDiff"].as_str().is_some_and(|s| s.contains("LAB-PORT")), "{d}");
    assert!(d["actualDiff"].as_str().is_some_and(|s| s.contains("LAB-PORT")), "{d}");
    assert_eq!(d["configBeforeSha256"].as_str().map(str::len), Some(64));
    assert!(!d["timer"].is_null() || !d["rollbackPlan"].is_null());
    assert!(!r["exchanges"].as_array().unwrap().is_empty(), "every command and reply, with times");
    assert!(r["exchanges"].as_array().unwrap().iter().all(|e| e["atMs"].as_i64().unwrap_or(0) > 0 && e["clock"] == "computed"));
    assert!(!r["baseline"].as_array().unwrap().is_empty() && !r["checks"].as_array().unwrap().is_empty());
    assert!(!r["confirm"].as_array().unwrap().is_empty());
    let rolled = &r["rollbacksAndKeeps"][0];
    assert_eq!(rolled["change"], back.id.as_str());
    assert_eq!(rolled["kind"], "rollback");
    assert!(rolled["mechanism"].is_string(), "{rolled}");
    assert!(!rolled["exchanges"].as_array().unwrap().is_empty());
    assert_eq!(rolled["decision"]["decidedBy"], "operator");
    assert!(rolled["outcome"].is_object(), "the rollback's outcome is in the record");
    assert_eq!(r["ledger"]["intact"], true);
    assert!(r["ledger"]["headHash"].is_string());

    // The PDF is a PDF, and the two exports are each in the chain with the
    // hash of their exact bytes.
    let pdf = exported(&lab, &c.id, record::Format::Pdf);
    assert!(pdf.starts_with(b"%PDF"));
    let json_bytes = exported(&lab, &c.id, record::Format::Json);
    let recs = chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap();
    let kept: Vec<&Value> = recs.iter().filter(|(_, k, _, _)| k == "change.record_exported").map(|(_, _, _, b)| b).collect();
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert!(kept.iter().any(|b| b["format"] == "pdf" && b["sha256"] == chain::sha256_hex(&pdf).as_str()));
    assert!(kept.iter().any(|b| b["format"] == "json" && b["length"] == json_bytes.len()));
    assert!(chain::verify(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap().ok());
    // The markdown the PDF is laid out from names the key fingerprint line.
    assert!(record::markdown(&r).contains("Signing key fingerprint"));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_export_holds_a_secret_or_an_unkeyed_hash_of_the_configuration_with_one() {
    let lab = lab().await;
    let raw = lab.running_text();
    assert!(raw.contains(PASSWORD) || raw.contains(COMMUNITY), "the fake's configuration holds fixture secrets");
    let c = proposed_with(&lab, description_on_spare(), None).await;
    let json_bytes = exported(&lab, &c.id, record::Format::Json);
    let text = String::from_utf8(json_bytes.clone()).unwrap();
    assert!(!text.contains(PASSWORD) && !text.contains(COMMUNITY), "{text}");
    let kept = record::local_fingerprint(&lab.state.db.lock().unwrap(), &c.id, 0).expect("the keyed fingerprint is kept on this computer");
    assert_eq!(kept.len(), 64);
    assert!(!text.contains(&kept), "the keyed fingerprint is never exported");
    assert!(!text.contains(&chain::sha256_hex(raw.as_bytes())), "no unkeyed hash of the configuration as the device holds it");
    let md = record::markdown(&serde_json::from_slice(&json_bytes).unwrap());
    assert!(!md.contains(PASSWORD) && !md.contains(COMMUNITY) && !md.contains(&kept));
    // The record's own fingerprint is of the redacted snapshot.
    let before = &serde_json::from_str::<Value>(&text).unwrap()["devices"][0]["configBeforeSha256"];
    assert_eq!(before.as_str(), Some(chain::sha256_hex(c.targets[0].snapshot.as_bytes()).as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposers_ticket_is_shown_as_the_proposers_until_the_engineer_confirms_it() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["ticket"] = json!("CHG-7");
    args["change_type"] = json!("standard");
    let c = proposed_with(&lab, args.clone(), None).await;
    assert_eq!((c.request.by.as_str(), c.request.ticket.as_str()), ("proposer", "CHG-7"));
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
                let refused = decide_with_request(&lab.state, &lab.hub, &c.id, vec![0], &[], None, Some(edit("CHG-9", class, "now", true))).unwrap_err();
                assert!(refused.contains("type its name"), "{class}: {refused}");
                let wrong = decide_with_request(&lab.state, &lab.hub, &c.id, vec![0], &["x".into()], None, Some(edit("CHG-9", class, "now", true)));
                assert!(wrong.is_err(), "{class}");
                assert!(lab.hub.is_waiting(&c.id));
                decide_with_request(&lab.state, &lab.hub, &c.id, vec![0], &["SW1".into()], None, Some(edit("CHG-9", class, "now", true))).unwrap();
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
    assert!(out.text.contains("standard, normal or emergency"), "{}", out.text);
    let (_, id) = lab
        .when_shown(lab.call("propose_config_change", description_on_spare()), |c| {
            let bad = decide_with_request(&lab.state, &lab.hub, &c.id, vec![0], &[], None, Some(edit("", "urgent", "", false)));
            assert!(bad.is_err() && lab.hub.is_waiting(&c.id));
            decide_as_operator(&lab.state, &lab.hub, &c.id, Vec::new(), &[], None).unwrap();
            c.id
        })
        .await;
    assert_eq!(store::get(&lab.state.db.lock().unwrap(), &id).unwrap().unwrap().status, ChangeStatus::Denied);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_that_disagrees_with_the_ledger_is_not_exported() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    assert!(record::export(&lab.state, "p1", &c.id, record::Format::Json).is_ok());
    let mut changed = c.clone();
    changed.reason = "something else".into();
    store::put(&lab.state.db.lock().unwrap(), &changed).unwrap();
    let before = chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap().len();
    let e = record::export(&lab.state, "p1", &c.id, record::Format::Json).unwrap_err();
    assert!(e.contains("disagree") && e.contains("why"), "{e}");
    let mut moved = c.clone();
    moved.targets[0].commands.push(" shutdown".into());
    store::put(&lab.state.db.lock().unwrap(), &moved).unwrap();
    assert!(record::export(&lab.state, "p1", &c.id, record::Format::Json).unwrap_err().contains("which lines"));
    let after = chain::records(&lab.state.db.lock().unwrap(), &chain::project_chain("p1")).unwrap();
    assert_eq!(after.len(), before, "a refused export adds nothing to the chain");
    assert!(after.iter().any(|(_, k, _, _)| k == "change.record_exported"), "the first export is in the chain");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chain_that_does_not_verify_exports_nothing() {
    let lab = lab().await;
    let c = proposed_with(&lab, description_on_spare(), None).await;
    {
        let conn = lab.state.db.lock().unwrap();
        conn.execute_batch("DROP TRIGGER ledger_body_erased_under_permit; DROP TRIGGER ledger_body_delete_with_record;").unwrap();
        conn.execute("UPDATE ledger_body SET body = '{\"change\":\"x\"}' WHERE chain = ?1 AND seq = 2", [chain::project_chain("p1")]).unwrap();
    }
    let e = record::export(&lab.state, "p1", &c.id, record::Format::Json).unwrap_err();
    assert!(e.contains("does not verify"), "{e}");
}
