//! Approving a save approves the diff the dialog showed: what is running
//! is read again in the session that saves, and a configuration that moved
//! since the proposal is not written.

use super::*;

// The save wrote whatever was running at approval: a line another
// administrator added after the proposal went into the startup
// configuration though the dialog never showed it.
#[tokio::test(flavor = "multi_thread")]
async fn a_save_approved_after_the_running_configuration_moved_writes_nothing() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let startup = lab.dev.startup();
    let (saved, id) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "SW1", "reason": "keep the label" }),
            ),
            |c| {
                assert!(
                    c.targets[0]
                        .predicted
                        .iter()
                        .any(|d| d.text.contains("LAB-PORT")),
                    "{:?}",
                    c.targets[0].predicted
                );
                lab.dev.edit_running("ntp server 192.0.2.123");
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap();
                c.id
            },
        )
        .await;
    assert_eq!(
        lab.dev.startup(),
        startup,
        "nothing was written: {}",
        saved.text
    );
    assert!(
        !lab.dev.asked().iter().any(|a| a == "write memory"),
        "{:?}",
        lab.dev.asked()
    );
    let t = &lab.stored(&id).targets[0];
    assert_eq!(t.status, TargetStatus::SaveFailed, "{}", t.message);
    assert!(
        t.message.contains("propose the save again"),
        "{}",
        t.message
    );
    assert!(
        saved.text.contains("propose the save again"),
        "the assistant is told why: {}",
        saved.text
    );
    assert!(
        t.snapshot.contains("description LAB-PORT")
            && !t.snapshot.contains(crate::mcp::fake_device::PASSWORD),
        "the record keeps what the save showed, redacted: {}",
        t.snapshot
    );
}
