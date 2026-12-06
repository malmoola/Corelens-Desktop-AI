//! A high-risk device is approved only with its name typed, whether or not
//! any of its lines is a hard block, and so is one whose reach cannot be
//! assessed, which without a collection run is every one.

use super::*;

const ROUTE: &str = "ip route 198.51.100.0 255.255.255.0 192.0.2.1";

#[tokio::test(flavor = "multi_thread")]
async fn a_high_risk_route_needs_the_name_typed_and_runs_with_it() {
    let lab = lab().await;
    let args =
        json!({ "target": "SW1", "commands": [ROUTE], "reason": "test", "verify_commands": [] });
    let (_, id) = lab
        .when_shown(lab.call("propose_config_change", args), |c| {
            let t = &c.targets[0];
            assert_eq!(
                (t.assessment.class, t.assessment.hard_blocks.len()),
                (risk::Class::High, 0),
                "{:?}",
                t.assessment
            );
            // A tick alone, an empty name and the wrong name are refused.
            let refused =
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap_err();
            assert!(
                refused.contains("can stop traffic") && refused.contains("type its name"),
                "{refused}"
            );
            assert!(
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &["".into()], None)
                    .is_err()
            );
            assert!(decide_as_operator(
                &lab.state,
                &lab.hub,
                &c.id,
                vec![0],
                &["sw1".into()],
                None
            )
            .is_err());
            assert!(lab.hub.is_waiting(&c.id), "a refused click decides nothing");
            assert!(
                !lab.dev.asked().iter().any(|a| a == "configure terminal"),
                "nothing reached the device"
            );
            decide_as_operator(
                &lab.state,
                &lab.hub,
                &c.id,
                vec![0],
                &[" SW1 ".into()],
                None,
            )
            .unwrap();
            c.id
        })
        .await;
    // Typed, it runs. With no collection run, no check that reads routes
    // can be planned, so nothing is compared and the change is held.
    let stored = store::get(&lab.state.db.lock().unwrap(), &id)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        stored.targets[0].message
    );
    assert!(
        stored.targets[0]
            .message
            .contains("no check could be planned"),
        "{}",
        stored.targets[0].message
    );
    assert!(
        lab.dev.running().iter().any(|l| l == ROUTE),
        "{:?}",
        lab.dev.running()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn shutting_a_port_off_the_management_path_needs_the_name_typed() {
    let lab = lab().await;
    lab.dev.set_management_address("127.0.0.1");
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " shutdown"], "reason": "test", "verify_commands": [] });
    let (_, id) = lab
        .when_shown(lab.call("propose_config_change", args), |c| {
            let t = &c.targets[0];
            assert_eq!(
                (t.assessment.class, t.assessment.hard_blocks.len()),
                (risk::Class::High, 0),
                "{:?}",
                t.assessment
            );
            assert!(
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None)
                    .unwrap_err()
                    .contains("type its name")
            );
            assert!(lab.hub.is_waiting(&c.id));
            decide_as_operator(
                &lab.state,
                &lab.hub,
                &c.id,
                Vec::new(),
                &[],
                Some("not now".into()),
            )
            .unwrap();
            c.id
        })
        .await;
    let stored = store::get(&lab.state.db.lock().unwrap(), &id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.status, ChangeStatus::Denied);
    assert_eq!(lab.dev.running(), before);
}

/// Without a collection run nothing a line touches can be assessed, so a
/// device whose lines are low or medium risk by their text alone needs its
/// name typed like a high-risk one, and the dialog's reason says why. With
/// a run whose impact is known a tick is enough: the simulator's tests
/// hold that.
#[tokio::test(flavor = "multi_thread")]
async fn with_no_run_a_low_or_medium_risk_device_needs_its_name_typed() {
    for (commands, class) in [
        (
            vec!["interface Gi1/0/24", " description LAB-PORT"],
            risk::Class::Low,
        ),
        (
            vec!["interface Gi1/0/24", " switchport access vlan 20"],
            risk::Class::Medium,
        ),
    ] {
        let lab = lab().await;
        let args = json!({ "target": "SW1", "commands": commands, "reason": "test", "verify_commands": [] });
        let (_, c) = lab
            .propose_and(args, |c| {
                let t = &c.targets[0];
                let b = t.blast_radius.as_ref().unwrap();
                assert_eq!(
                    (b.class_by_text, t.assessment.class),
                    (class, risk::Class::High),
                    "{:?}",
                    t.assessment
                );
                assert!(
                    b.has_unknown() && b.staleness == impact_source::Staleness::NoRun,
                    "{b:?}"
                );
                assert!(
                    b.objects
                        .iter()
                        .all(|o| !o.known
                            && o.unknown.as_ref().is_some_and(|u| u["reason"] == "no_run")),
                    "{b:?}"
                );
                let refused = decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None)
                    .unwrap_err();
                assert!(
                    refused.contains("cannot assess") && refused.contains("type its name"),
                    "{refused}"
                );
                assert!(lab.hub.is_waiting(&c.id), "a refused click decides nothing");
                (vec![0], vec!["SW1".into()])
            })
            .await;
        assert_eq!(
            c.status,
            ChangeStatus::Done,
            "{class:?}: {}",
            c.targets[0].message
        );
    }
}
