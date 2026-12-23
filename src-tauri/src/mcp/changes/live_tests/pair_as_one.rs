//! A project drawn while both switches of a redundant pair were taken for
//! one device: one entry lists both management addresses, and discovery
//! met a switch of its own name at each. A change proposed for the second
//! switch is read, shown, approved, pushed, saved and rolled back on the
//! second switch, and nothing of it is sent to the first.

use super::*;

/// The lab's entry as such a project has it, with a second switch at the
/// entry's other address.
async fn pair(lab: &Lab) -> FakeDevice {
    let second = FakeDevice::start_on(FakeKind::Ios, "127.0.0.2", lab.dev.port).await;
    // Two switches are never the same configuration.
    second.edit_running("snmp-server location second switch of the pair");
    let conn = lab.state.db.lock().unwrap();
    let mut package = db::load_project(&conn, "p1").unwrap().unwrap();
    let data = &mut package.document["pages"][0]["nodes"][0]["data"];
    data["label"] = json!("CORE-A");
    data["hostname"] = json!("CORE-A");
    data["addresses"] = json!([
        { "id": "a1", "label": "mgmt0", "address": "127.0.0.1", "isPrimary": true },
        { "id": "a2", "label": "mgmt0", "address": "127.0.0.2", "isPrimary": false }
    ]);
    db::upsert_project(&conn, &package).unwrap();
    conn.execute_batch(
        "INSERT INTO collection_runs (id, project_id, seed, started_ms, status) VALUES ('col-pair', 'p1', '127.0.0.1', 1, 'complete');
         INSERT INTO collection_devices (run_id, device_id, host, prompt, collected_at) VALUES ('col-pair', 'd1', '127.0.0.1', 'CORE-A#', 1), ('col-pair', 'd2', '127.0.0.2', 'CORE-B#', 1);",
    )
    .unwrap();
    second
}

fn label_on(target: &str) -> Value {
    json!({ "target": target, "commands": ["interface Gi1/0/24", " description LAB-PORT"], "reason": "label the spare port", "verify_commands": ["show interfaces status"] })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_for_the_second_switch_of_a_pair_drawn_as_one_is_made_on_that_switch() {
    let lab = lab().await;
    let second = pair(&lab).await;
    let first_before = lab.dev.running();
    let (outcome, c) = lab.propose_and(label_on("CORE-B"), all).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    let t = &c.targets[0];
    // The approval names the switch the session goes to, at its address.
    assert_eq!(
        (t.device.as_str(), t.address.as_str()),
        ("CORE-B", "127.0.0.2")
    );
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert!(
        second.running().join("\n").contains("description LAB-PORT"),
        "the second switch holds the change"
    );
    assert_eq!(lab.dev.running(), first_before, "the first is as it was");
    assert!(
        lab.dev.asked().is_empty(),
        "nothing was sent to the first switch: {:?}",
        lab.dev.asked()
    );
    // Saved on the switch it was made on.
    let startup = lab.dev.startup();
    let (saved, id) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "CORE-B", "reason": "keep the label" }),
            ),
            |c| {
                assert_eq!(
                    (c.targets[0].device.as_str(), c.targets[0].address.as_str()),
                    ("CORE-B", "127.0.0.2")
                );
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap();
                c.id
            },
        )
        .await;
    let s = &lab.stored(&id).targets[0];
    assert_eq!(
        s.status,
        TargetStatus::Saved,
        "{}: {}",
        s.message,
        saved.text
    );
    assert!(second.startup().join("\n").contains("description LAB-PORT"));
    assert_eq!(lab.dev.startup(), startup);
    // And rolled back there.
    let rolled = lab.rollback(&c.id, 0).await;
    assert_eq!(
        rolled.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        rolled.targets[0].message
    );
    assert!(!second.running().join("\n").contains("description LAB-PORT"));
    assert!(
        lab.dev.asked().is_empty(),
        "nothing was sent to the first switch: {:?}",
        lab.dev.asked()
    );
    // The ledger names the second switch throughout.
    let conn = lab.state.db.lock().unwrap();
    let records =
        crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1")).unwrap();
    let pushed = records
        .iter()
        .find(|r| r.1 == "change.push_started")
        .expect("the push is recorded");
    assert_eq!(pushed.3["device"], "CORE-B");
    assert_eq!(pushed.3["address"], "127.0.0.2");
}

// The first switch of the pair is still the entry's own, by its name and
// by its address.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_for_the_first_switch_of_the_pair_is_made_on_the_first() {
    let lab = lab().await;
    let second = pair(&lab).await;
    let (outcome, c) = lab.propose_and(label_on("CORE-A"), all).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    let t = &c.targets[0];
    assert_eq!(
        (t.device.as_str(), t.address.as_str()),
        ("CORE-A", "127.0.0.1")
    );
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert!(lab.running_text().contains("description LAB-PORT"));
    assert!(second.asked().is_empty(), "{:?}", second.asked());
}
