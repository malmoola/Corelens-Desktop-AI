//! The approval dialog's list of what the push types is what the device
//! is sent, on every platform; and the trial at proposal on Junos and IOS
//! XR types the lines into the candidate, reads the device's own diff and
//! discards it, committing nothing before approval.

use super::*;
use crate::mcp::changes::platform::typed::TypedKind;

fn change_for(kind: FakeKind) -> Value {
    let on = |commands: &[&str]| json!({ "target": "SW1", "commands": commands, "reason": "label the spare port" });
    match kind {
        FakeKind::Junos => on(&["set interfaces ge-0/0/5 description LAB-PORT"]),
        FakeKind::IosXr => on(&["domain name LAB-PORT.example"]),
        FakeKind::Eos => on(&["snmp-server location fixture-lab"]),
        FakeKind::FortiOs => on(&[
            "config system interface",
            "edit \"port5\"",
            "set description \"LAB-PORT\"",
            "next",
            "end",
        ]),
        FakeKind::PanOs => on(&["set network interface ethernet ethernet1/2 comment LAB-PORT"]),
        FakeKind::Asa => {
            on(&["access-list OUTSIDE-IN line 2 extended permit tcp any host 192.0.2.81 eq 443"])
        }
        _ => on(&["interface Gi1/0/24", " description LAB-PORT"]),
    }
}

/// What the device was sent before the engineer decided, and the change
/// as the dialog showed it.
async fn shown_and_pushed(kind: FakeKind) -> (Lab, Change, Vec<String>, Vec<String>) {
    let lab = lab_as(kind).await;
    let running = lab.dev.running();
    let mut seen = (Vec::new(), Vec::new());
    let (_, c) = lab
        .propose_and(change_for(kind), |c| {
            seen = (lab.dev.asked(), lab.dev.running());
            all(c)
        })
        .await;
    let (asked, held) = seen;
    assert_eq!(
        held, running,
        "{kind:?}: nothing reached the running configuration before approval"
    );
    (lab, c, asked, running)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lines_the_dialog_says_are_typed_are_the_lines_the_device_is_sent() {
    for kind in [
        FakeKind::Ios,
        FakeKind::IosWithArchive,
        FakeKind::NxOs,
        FakeKind::AosCx,
        FakeKind::Asa,
        FakeKind::Junos,
        FakeKind::FortiOs,
        FakeKind::PanOs,
        FakeKind::Eos,
        FakeKind::IosXr,
    ] {
        let (lab, c, before, _) = shown_and_pushed(kind).await;
        let t = &c.targets[0];
        assert!(
            matches!(
                t.status,
                TargetStatus::Verified | TargetStatus::VerifyFailed
            ),
            "{kind:?}: {:?} {}",
            t.status,
            t.message
        );
        // The fakes record a line without the indentation it was typed with.
        let typed: Vec<String> = t.typed.iter().map(|l| l.text.trim().to_string()).collect();
        assert!(
            t.typed.iter().any(|l| l.kind == TypedKind::Line),
            "{kind:?}"
        );
        let after: Vec<String> = lab.dev.asked()[before.len()..]
            .iter()
            .map(|a| a.trim().to_string())
            .collect();
        assert!(
            after.windows(typed.len()).any(|w| w == typed.as_slice()),
            "{kind:?}: the dialog showed\n{typed:#?}\nthe device was sent\n{after:#?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn junos_and_ios_xr_show_the_device_s_own_diff_from_a_trial_that_commits_nothing() {
    for (kind, shows) in [
        (FakeKind::Junos, "LAB-PORT"),
        (FakeKind::IosXr, "LAB-PORT.example"),
    ] {
        let (_, c, before, _) = shown_and_pushed(kind).await;
        let trial = c.targets[0]
            .trial
            .as_ref()
            .unwrap_or_else(|| panic!("{kind:?}: no trial"));
        assert!(trial.note.is_empty(), "{kind:?}: {}", trial.note);
        assert!(trial.diff.contains(shows), "{kind:?}: {}", trial.diff);
        assert!(
            !before.iter().any(|a| a.trim_start().starts_with("commit")),
            "{kind:?}: a commit before approval: {before:?}"
        );
        let discard = if kind == FakeKind::Junos {
            "rollback 0"
        } else {
            "abort"
        };
        assert!(before.iter().any(|a| a == discard), "{kind:?}: {before:?}");
    }
    for kind in [
        FakeKind::Ios,
        FakeKind::Eos,
        FakeKind::PanOs,
        FakeKind::FortiOs,
    ] {
        let (_, c, _, _) = shown_and_pushed(kind).await;
        assert!(c.targets[0].trial.is_none(), "{kind:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_the_candidate_refuses_is_found_before_approval_and_nothing_is_committed() {
    let lab = lab_as(FakeKind::Junos).await;
    lab.dev.refuse("ge-0/0/5");
    let running = lab.dev.running();
    let out = lab
        .call("propose_config_change", change_for(FakeKind::Junos))
        .await;
    let said = serde_json::to_string(&out).unwrap();
    assert!(
        said.contains("refused") && said.contains("nothing was committed"),
        "{said}"
    );
    assert_eq!(lab.dev.running(), running);
    assert!(!lab.dev.asked().iter().any(|a| a.starts_with("commit")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_that_acts_outside_the_candidate_is_never_typed_before_approval() {
    let lab = lab_as(FakeKind::Junos).await;
    let args = json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/5 description LAB-PORT", "run show version"], "reason": "label" });
    let mut before = Vec::new();
    let mut trial = None;
    let _ = lab
        .propose_and(args, |c| {
            before = lab.dev.asked();
            trial = c.targets[0].trial.clone();
            (Vec::new(), Vec::new())
        })
        .await;
    assert!(
        trial.as_ref().is_some_and(|t| !t.note.is_empty()),
        "{trial:?}"
    );
    assert!(
        !before
            .iter()
            .any(|a| a.starts_with("set ") || a.starts_with("run ")),
        "{before:?}"
    );
}
