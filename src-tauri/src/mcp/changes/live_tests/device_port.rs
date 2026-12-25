//! Two switches behind one address, told apart by the port each is logged
//! in to on (a port forward). A change goes to exactly the switch that was
//! read: the port is fixed with the proposal, shown and recorded, and the
//! push, the checks, the save and the rollback are dialled there; where
//! the project says another port by then, nothing is sent.

use super::*;

/// The lab's switch, `SW1`, on the port sessions dial for a device that
/// keeps none, and `SW2` drawn at the same address with a port of its own.
async fn two_on_one_address(lab: &Lab) -> FakeDevice {
    let second = FakeDevice::start_as(FakeKind::Ios).await;
    second.edit_running("snmp-server location the switch behind the other port");
    draw(lab, |nodes| {
        let mut sw2 = nodes[0].clone();
        sw2["id"] = json!("n-sw2");
        sw2["data"]["label"] = json!("SW2");
        sw2["data"]["hostname"] = json!("SW2");
        sw2["data"]["addresses"] = nodes[0]["data"]["addresses"].clone();
        sw2["data"]["sshPort"] = json!(second.port);
        nodes.push(sw2);
    });
    second
}

/// Edits the first page's devices as the window saves them.
fn draw(lab: &Lab, edit: impl FnOnce(&mut Vec<Value>)) {
    let conn = lab.state.db.lock().unwrap();
    let mut package = db::load_project(&conn, "p1").unwrap().unwrap();
    edit(
        package.document["pages"][0]["nodes"]
            .as_array_mut()
            .unwrap(),
    );
    db::upsert_project(&conn, &package).unwrap();
}

fn set_port(lab: &Lab, label: &str, port: Option<u16>) {
    draw(lab, |nodes| {
        let node = nodes
            .iter_mut()
            .find(|n| n["data"]["label"] == label)
            .unwrap();
        match port {
            Some(p) => node["data"]["sshPort"] = json!(p),
            None => {
                node["data"].as_object_mut().unwrap().remove("sshPort");
            }
        }
    });
}

/// A proposal expected to be refused before anything is shown: one that is
/// shown instead would wait for its decision, and fails the test here.
async fn refused(lab: &Lab, arguments: Value) -> corelens_mcp::Outcome {
    tokio::time::timeout(
        Duration::from_secs(60),
        lab.call("propose_config_change", arguments),
    )
    .await
    .expect("the proposal is refused, not put to the engineer")
}

fn label_on(target: &str) -> Value {
    json!({ "target": target, "commands": ["interface Gi1/0/24", " description LAB-PORT"], "reason": "label the spare port", "verify_commands": ["show interfaces status"] })
}

fn started(lab: &Lab, kind: &str) -> Value {
    let conn = lab.state.db.lock().unwrap();
    let body: String = conn
        .query_row(
            "SELECT b.body FROM ledger l JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq WHERE l.kind = ?1 ORDER BY l.seq DESC LIMIT 1",
            [kind],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&body).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_is_read_pushed_checked_and_rolled_back_on_the_port_it_was_proposed_on() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    let (first_before, second_before) = (lab.dev.running(), second.running());
    let (outcome, c) = lab.propose_and(label_on("SW2"), all).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    let t = &c.targets[0];
    assert_eq!(
        (t.device.as_str(), t.address.as_str(), t.port),
        ("SW2", "127.0.0.1", second.port)
    );
    assert_eq!(t.place(), format!("127.0.0.1:{}", second.port));
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert!(second.running().join("\n").contains("description LAB-PORT"));
    assert_eq!(started(&lab, "change.push_started")["port"], second.port);
    // Its rollback goes to the same port.
    let back = lab.rollback(&c.id, 0).await;
    let b = &back.targets[0];
    assert_eq!((b.status, b.port), (TargetStatus::RolledBack, second.port));
    assert_eq!(second.running(), second_before);
    assert_eq!(
        started(&lab, "change.rollback_started")["port"],
        second.port
    );
    // The other switch at that address was never spoken to.
    assert_eq!(lab.dev.connections(), 0, "{:?}", lab.dev.asked());
    assert_eq!(lab.dev.running(), first_before);
}

/// Two switches that were never named apart, one behind each port: the
/// change is asked for by the entry's id and made on its box alone.
#[tokio::test(flavor = "multi_thread")]
async fn two_switches_of_one_name_on_one_address_are_told_apart_by_the_port() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    draw(&lab, |nodes| {
        for n in nodes.iter_mut() {
            n["data"]["label"] = json!("Switch");
            n["data"]["hostname"] = json!("Switch");
        }
    });
    let (outcome, c) = lab.propose_and(label_on("n-sw2"), all).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    let t = &c.targets[0];
    assert_eq!((t.status, t.port), (TargetStatus::Verified, second.port));
    assert_eq!(lab.dev.connections(), 0);
}

/// The other way round: the switch that keeps no port, with one beside it
/// that keeps the port a run last logged in on.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_to_the_switch_with_no_port_of_its_own_never_reaches_the_one_with_one() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    {
        let conn = lab.state.db.lock().unwrap();
        crate::collection_db::open_run(&conn, "col-2", "p1", "127.0.0.1", false, None, "live")
            .unwrap();
        crate::collection_db::write_device(
            &conn,
            "col-2",
            "d2",
            "127.0.0.1",
            None,
            None,
            &[],
            "",
            "SW2#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        crate::collection_db::set_login_port(&conn, "col-2", "d2", second.port, false).unwrap();
        crate::collection_db::finish_run(&conn, "col-2", "finished").unwrap();
    }
    let (outcome, c) = lab.propose_and(label_on("SW1"), all).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    assert_eq!(c.targets[0].status, TargetStatus::Verified);
    assert_eq!(c.targets[0].port, lab.dev.port);
    assert_eq!(second.connections(), 0, "{:?}", second.asked());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_is_made_on_the_port_it_was_proposed_on() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    second.edit_running("snmp-server contact to be saved");
    let (outcome, id) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "SW2", "reason": "keep it" }),
            ),
            |c| {
                assert_eq!(c.targets[0].port, second.port);
                decide_as_operator(
                    &lab.state,
                    &lab.hub,
                    &c.id,
                    vec![0],
                    &["SW2".to_string()],
                    None,
                )
                .unwrap();
                c.id
            },
        )
        .await;
    assert!(!outcome.is_error, "{}", outcome.text);
    let s = &lab.stored(&id).targets[0];
    assert_eq!(s.status, TargetStatus::Saved, "{}", s.message);
    assert_eq!(second.startup(), second.running());
    assert_eq!(lab.dev.connections(), 0);
}

/// The device's port edited in the project while the proposal waited: the
/// approved change is refused with words, and neither port is dialled.
#[tokio::test(flavor = "multi_thread")]
async fn a_port_changed_between_proposal_and_approval_refuses_the_change() {
    // Taken away, moved to a port nobody answers on, and exchanged with the
    // other switch's.
    for how in ["taken away", "moved", "exchanged"] {
        let lab = lab().await;
        let second = two_on_one_address(&lab).await;
        let before = (lab.dev.running(), second.running());
        let (outcome, c) = lab
            .propose_and(label_on("SW2"), |c| {
                match how {
                    "taken away" => set_port(&lab, "SW2", None),
                    "moved" => set_port(&lab, "SW2", Some(9)),
                    _ => {
                        set_port(&lab, "SW2", Some(lab.dev.port));
                        set_port(&lab, "SW1", Some(second.port));
                    }
                }
                all(c)
            })
            .await;
        let t = &c.targets[0];
        assert_eq!(t.status, TargetStatus::PushFailed, "{how}: {}", t.message);
        assert!(
            t.message
                .starts_with("Nothing was changed: SW2 (127.0.0.1)")
                && t.message.contains("in the project now, not on port")
                && t.message.contains(&second.port.to_string())
                && t.message.contains("Propose it again"),
            "{how}: {}",
            t.message
        );
        assert!(outcome.text.contains("Nothing was changed"), "{how}");
        assert_eq!((lab.dev.running(), second.running()), before, "{how}");
        assert_eq!(lab.dev.connections(), 0, "{how}: the other was not dialled");
        assert_eq!(second.connections(), 1, "{how}: the proposal's read alone");
    }
}

/// And a rollback of a change whose device's port was edited after the push:
/// the box it was made on is not the one the project now points at.
#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_is_not_sent_to_another_port_than_the_change_was() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    let (_, c) = lab.propose_and(label_on("SW2"), all).await;
    assert_eq!(c.targets[0].status, TargetStatus::Verified);
    let changed = second.running();
    let dialled = second.connections();
    set_port(&lab, "SW2", None);
    let back = lab.rollback(&c.id, 0).await;
    let b = &back.targets[0];
    assert_eq!(b.status, TargetStatus::RollbackFailed);
    assert!(
        b.message.starts_with("Nothing was sent:")
            && b.message.contains("in the project now, not on port"),
        "{}",
        b.message
    );
    assert_eq!((second.running(), second.connections()), (changed, dialled));
    assert_eq!(lab.dev.connections(), 0);
}

/// An assistant's read of a device goes to its own port too.
#[tokio::test(flavor = "multi_thread")]
async fn a_show_command_is_run_on_the_devices_own_port() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    let emit = |_: &Activity| {};
    let emit_change = |_: &Change| {};
    let host = Host {
        state: &lab.state,
        templates: Some(ntc()),
        ssh_port: lab.dev.port,
        emit: &emit,
        changes: None,
        emit_change: &emit_change,
        source: Source::Chat {
            provider: "ollama".into(),
            model: "m".into(),
        },
        app: None,
    };
    let out = execute(
        &host,
        "run_show_command",
        json!({ "target": "SW2", "command": "show clock" }),
    )
    .await;
    assert!(!out.is_error, "{}", out.text);
    assert_eq!((second.connections(), lab.dev.connections()), (1, 0));
    execute(
        &host,
        "run_show_command",
        json!({ "target": "SW1", "command": "show clock" }),
    )
    .await;
    assert_eq!((second.connections(), lab.dev.connections()), (1, 1));
    // One key per port was learned for the one address.
    let keys = db::all_host_keys(&lab.state.db.lock().unwrap(), "p1").unwrap();
    let ids: std::collections::BTreeSet<String> = keys.into_iter().map(|(id, _)| id).collect();
    assert_eq!(
        ids,
        [
            format!("127.0.0.1:{}", second.port),
            format!("127.0.0.1:{}", lab.dev.port)
        ]
        .into()
    );
}

/// A key learned on one port is no word for another: the box on `SW2`'s
/// port presenting a key other than the one learned there is refused, even
/// where it is the key learned for the other port.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_learned_on_one_port_is_not_accepted_on_another() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    let (_, c) = lab.propose_and(label_on("SW1"), all).await;
    assert_eq!(c.targets[0].status, TargetStatus::Verified);
    {
        let conn = lab.state.db.lock().unwrap();
        let first = db::all_host_keys(&conn, "p1").unwrap().remove(0).1;
        db::remember_host_key(
            &conn,
            "p1",
            &format!("127.0.0.1:{}", second.port),
            &first,
            1,
        )
        .unwrap();
    }
    let out = refused(&lab, label_on("SW2")).await;
    assert!(
        out.is_error && out.text.contains("SSH host key is not the one remembered"),
        "{}",
        out.text
    );
    assert!(second.asked().is_empty());
}

/// A record from before the port was kept is of a device dialled on 22, and
/// one written now reads back with its port.
#[test]
fn a_record_without_a_port_reads_as_22() {
    let mut t = serde_json::to_value(&rollback::fixture(Kind::Save, "x", "p1").targets[0]).unwrap();
    assert_eq!(t["port"], 22);
    t["port"] = json!(2222);
    let kept: Target = serde_json::from_value(t.clone()).unwrap();
    assert_eq!((kept.port, kept.place().as_str()), (2222, "127.0.0.1:2222"));
    t.as_object_mut().unwrap().remove("port");
    let old: Target = serde_json::from_value(t).unwrap();
    assert_eq!((old.port, old.place().as_str()), (22, "127.0.0.1"));
    // The ledger's word for the same device agrees, port or none, so an
    // earlier change's record is still the one its ledger shows.
    assert_eq!(
        ledger_place(&json!({ "address": "127.0.0.1" })),
        old.place()
    );
    assert_eq!(
        ledger_place(&json!({ "address": "127.0.0.1", "port": 2222 })),
        kept.place()
    );
}

/// A change waiting on its timer holds the address, whichever port the next
/// one names: one box can answer on both. The refusal says which port the
/// other is on.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_waiting_at_the_address_holds_its_other_port_and_says_so() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    two_on_one_address(&lab).await;
    let mut args = label_on("SW1");
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, held) = lab.propose_and(args, all).await;
    assert_eq!(held.targets[0].status, TargetStatus::DeviceRollingBack);
    let out = refused(&lab, label_on("SW2")).await;
    assert!(
        out.is_error
            && out.text.contains(&held.id)
            && out
                .text
                .contains(&format!("at the same address on port {}", lab.dev.port)),
        "{}",
        out.text
    );
}

/// A run of the project that logged in at the lab's address on `port` and
/// met a device calling itself `name` there.
fn met_by_a_run(lab: &Lab, run: &str, name: &str, port: u16) {
    let conn = lab.state.db.lock().unwrap();
    crate::collection_db::open_run(&conn, run, "p1", "127.0.0.1", false, None, "live").unwrap();
    crate::collection_db::write_device(
        &conn,
        run,
        "d1",
        "127.0.0.1",
        None,
        None,
        &[],
        "",
        &format!("{name}#"),
        None,
        &[],
        None,
        &[],
        None,
    )
    .unwrap();
    crate::collection_db::set_login_port(&conn, run, "d1", port, false).unwrap();
    crate::collection_db::finish_run(&conn, run, "finished").unwrap();
}

/// Only `SW1` is drawn, and a run pointed at another port of its address
/// met `EDGE-B`, which nobody drew: a change to `SW1` is read, shown and
/// pushed on `SW1`, and undone there.
#[tokio::test(flavor = "multi_thread")]
async fn a_box_a_run_met_on_another_port_and_nobody_drew_is_never_the_one_changed() {
    let lab = lab().await;
    let other = FakeDevice::start_as(FakeKind::Ios).await;
    met_by_a_run(&lab, "col-2", "EDGE-B", other.port);
    let (outcome, c) = lab.propose_and(label_on("SW1"), all).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    let t = &c.targets[0];
    assert_eq!((t.status, t.port), (TargetStatus::Verified, lab.dev.port));
    met_by_a_run(&lab, "col-3", "EDGE-B", other.port);
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(back.targets[0].status, TargetStatus::RolledBack);
    assert_eq!(other.connections(), 0, "{:?}", other.asked());
}

/// A run between a change and its rollback that logged in to the device on
/// another port: nobody edited the device, and the port the change was
/// made on is better known than what a run was pointed at.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_since_the_change_does_not_stand_in_the_way_of_its_rollback() {
    let lab = lab().await;
    let other = FakeDevice::start_as(FakeKind::Ios).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(label_on("SW1"), all).await;
    assert_eq!(c.targets[0].status, TargetStatus::Verified);
    met_by_a_run(&lab, "col-2", "SW1", other.port);
    let back = lab.rollback(&c.id, 0).await;
    let b = &back.targets[0];
    assert_eq!(
        (b.status, b.port),
        (TargetStatus::RolledBack, lab.dev.port),
        "{}",
        b.message
    );
    assert_eq!(lab.dev.running(), before);
    assert_eq!(other.connections(), 0, "{:?}", other.asked());
}

/// But a port another device of the project keeps is that device's, and the
/// refusal says where the port is set.
#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_never_goes_to_a_port_another_device_keeps_by_then() {
    let lab = lab().await;
    let other = FakeDevice::start_as(FakeKind::Ios).await;
    let (_, c) = lab.propose_and(label_on("SW1"), all).await;
    assert_eq!(c.targets[0].status, TargetStatus::Verified);
    let dialled = lab.dev.connections();
    met_by_a_run(&lab, "col-2", "SW1", other.port);
    draw(&lab, |nodes| {
        let mut sw2 = nodes[0].clone();
        sw2["id"] = json!("n-sw2");
        sw2["data"]["label"] = json!("SW2");
        sw2["data"]["hostname"] = json!("SW2");
        sw2["data"]["sshPort"] = json!(lab.dev.port);
        nodes.push(sw2);
    });
    let back = lab.rollback(&c.id, 0).await;
    let b = &back.targets[0];
    assert_eq!(b.status, TargetStatus::RollbackFailed);
    assert!(
        b.message.contains("in the project now, not on port") && b.message.contains("inspector"),
        "{}",
        b.message
    );
    assert_eq!((lab.dev.connections(), other.connections()), (dialled, 0));
}

/// Every reading a change is judged by says which box gave it: the port is
/// in the check's row, in its ledger record and in what a model is told.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_says_the_port_it_was_read_on() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    let (_, c) = lab.propose_and(label_on("SW2"), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    let rows = &t.checks.as_ref().unwrap().rows;
    assert!(!rows.is_empty());
    for row in serde_json::to_value(rows).unwrap().as_array().unwrap() {
        assert_eq!(row["port"], second.port, "{row}");
    }
    let records = ledger::records(&lab);
    let checks: Vec<_> = records.iter().filter(|r| r.0 == "change.check").collect();
    assert!(!checks.is_empty());
    for r in checks {
        assert_eq!(r.1["port"], second.port, "{}", r.1);
    }
    for said in record::checks_for_model(t) {
        assert_eq!(said["port"], second.port, "{said}");
    }
}

/// A read of a device says which box it was made on, in the assistants'
/// activity, in the ledger and in the list of where a login was used: two
/// at one address were one and the same there. The chain still verifies
/// over a record written before the port was, and a filter by the address
/// finds both.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_is_recorded_with_the_port_it_was_made_on() {
    let lab = lab().await;
    let second = two_on_one_address(&lab).await;
    {
        let conn = lab.state.db.lock().unwrap();
        let before = crate::mcp::ledger::Record {
            at_ms: 1,
            kind: "tool.call".into(),
            project_id: Some("p1".into()),
            actor: "assistant".into(),
            body: json!({ "tool": "run_show_command", "outcome": "ok", "device": "SW1", "address": "127.0.0.1", "command": "show clock" }),
        };
        crate::mcp::ledger::append(&conn, "project:p1", &before).unwrap();
    }
    let emit = |_: &Activity| {};
    let emit_change = |_: &Change| {};
    let host = Host {
        state: &lab.state,
        templates: Some(ntc()),
        ssh_port: lab.dev.port,
        emit: &emit,
        changes: None,
        emit_change: &emit_change,
        source: Source::Chat {
            provider: "ollama".into(),
            model: "m".into(),
        },
        app: None,
    };
    let read = execute(
        &host,
        "run_show_command",
        json!({ "target": "SW2", "command": "show clock" }),
    )
    .await;
    assert!(!read.is_error, "{}", read.text);
    let place = format!("127.0.0.1:{}", second.port);
    let conn = lab.state.db.lock().unwrap();
    let noted: String = conn
        .query_row(
            "SELECT address FROM mcp_audit WHERE tool = 'run_show_command'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(noted, place);
    let used: String = conn
        .query_row(
            "SELECT target FROM credential_use WHERE purpose LIKE '%read-only show command' ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(used, place);
    let checked = crate::mcp::ledger::verify(&conn, "project:p1").unwrap();
    assert!(checked.broken.is_none(), "{:?}", checked.broken);
    let records =
        crate::mcp::ledger_view::rows(&conn, &crate::mcp::ledger_view::Scope::Project("p1".into()))
            .unwrap();
    let calls: Vec<_> = records.iter().filter(|r| r.kind == "tool.call").collect();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].devices.contains(&"127.0.0.1".to_string()));
    assert!(calls[1].devices.contains(&place), "{:?}", calls[1].devices);
}
