//! A change is pushed only once the copy its platform keeps before a push
//! has been made. Where the copy could not be made (a full flash, a device
//! at its checkpoint limit, a refused checkpoint), the push went on with
//! the reverse lines as the only way back, which the engineer had not
//! approved. And Corelens makes room for its own copy by deleting nothing.

use super::*;

/// What a device is asked that would delete a file or checkpoint.
fn deletions(asked: &[String]) -> Vec<&String> {
    asked
        .iter()
        .filter(|a| {
            let a = a.to_ascii_lowercase();
            a.starts_with("delete") || a.starts_with("erase") || a.starts_with("no checkpoint") || a.starts_with("clear checkpoint") || a.starts_with("squeeze") || a.contains("checkpoint delete")
        })
        .collect()
}

/// The change's one device was not pushed: nothing past the copy was
/// typed, the configuration is as it was, the record says why, and
/// nothing was deleted to make room.
fn assert_not_pushed(lab: &Lab, c: &Change, before: &[String], why: &[&str]) {
    let t = &c.targets[0];
    assert_eq!(c.status, ChangeStatus::Failed, "{c:?}");
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(t.message.starts_with("Nothing was changed"), "{}", t.message);
    for w in why {
        assert!(t.message.contains(w), "the record says {w:?}: {}", t.message);
    }
    assert!(!matches!(t.checkpoint, Some(Checkpoint::None)), "no copy is recorded as a checkpoint of none: {:?}", t.checkpoint);
    let asked = lab.dev.asked();
    assert!(!asked.iter().any(|a| a.starts_with("configure") || a.contains("LAB-PORT")), "{asked:?}");
    assert!(deletions(&asked).is_empty(), "{:?}", deletions(&asked));
    assert_eq!(lab.dev.running(), before);
    assert!(t.push.iter().any(|e| platform::refused(&e.output).is_some()), "the copy's refusal is in the record: {:?}", t.push);
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_with_a_full_flash_pushes_nothing_and_says_the_flash_is_full() {
    let lab = lab().await;
    lab.dev.fill_flash();
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_not_pushed(&lab, &c, &before, &["flash", "full", "No space left on device"]);
    assert!(lab.dev.flash_files().is_empty(), "{:?}", lab.dev.flash_files());
}

#[tokio::test(flavor = "multi_thread")]
async fn nxos_at_its_checkpoint_limit_pushes_nothing_and_deletes_no_checkpoint() {
    let lab = lab_as(FakeKind::NxOs).await;
    lab.dev.fill_checkpoints();
    let held = lab.dev.checkpoints();
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_not_pushed(&lab, &c, &before, &["checkpoint", "as many checkpoints as it keeps"]);
    assert_eq!(lab.dev.checkpoints(), held, "every checkpoint another administrator made is still there");
}

#[tokio::test(flavor = "multi_thread")]
async fn aoscx_with_its_checkpoint_refused_pushes_nothing() {
    let lab = lab_as(FakeKind::AosCx).await;
    lab.dev.refuse("copy running-config checkpoint");
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_not_pushed(&lab, &c, &before, &["checkpoint"]);
    assert!(lab.dev.checkpoints().is_empty());
}
