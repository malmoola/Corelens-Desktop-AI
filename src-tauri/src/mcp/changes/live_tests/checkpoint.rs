//! A change is pushed only once the copy its platform keeps before a push
//! has been made, and the device has said so. Where the copy could not be
//! made (a full flash, a device at its checkpoint limit, a refused
//! checkpoint, a question that would erase the flash), the push went on
//! with the reverse lines as the only way back, which the engineer had not
//! approved. And Corelens makes room for its own copy by deleting nothing.

use super::*;

/// What a device is asked that would delete a file or checkpoint.
fn deletions(asked: &[String]) -> Vec<&String> {
    asked
        .iter()
        .filter(|a| {
            let a = a.to_ascii_lowercase();
            a.starts_with("delete")
                || a.starts_with("erase")
                || a.starts_with("no checkpoint")
                || a.starts_with("clear checkpoint")
                || a.starts_with("squeeze")
                || a.contains("checkpoint delete")
        })
        .collect()
}

/// The change's one device was not pushed: nothing past the copy was
/// typed, the configuration is as it was, the record says why and keeps
/// the copy's exchange, and nothing was deleted to make room.
fn assert_not_pushed(lab: &Lab, c: &Change, before: &[String], copy: &str, why: &[&str]) {
    let t = &c.targets[0];
    assert_eq!(c.status, ChangeStatus::Failed, "{c:?}");
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.starts_with("Nothing was changed"),
        "{}",
        t.message
    );
    for w in why {
        assert!(
            t.message.contains(w),
            "the record says {w:?}: {}",
            t.message
        );
    }
    assert!(
        !matches!(t.checkpoint, Some(Checkpoint::None)),
        "no copy is recorded as a checkpoint of none: {:?}",
        t.checkpoint
    );
    let asked = lab.dev.asked();
    assert!(
        !asked
            .iter()
            .any(|a| a.starts_with("configure") || a.contains("LAB-PORT")),
        "{asked:?}"
    );
    assert!(deletions(&asked).is_empty(), "{:?}", deletions(&asked));
    assert_eq!(lab.dev.running(), before);
    assert!(
        t.push.iter().any(|e| e.command.starts_with(copy)),
        "the copy's exchange is in the record: {:?}",
        t.push
    );
    // What the assistant and the exported record read says nothing was
    // pushed, not that a line was refused and rolled back.
    let said = summary(c);
    assert!(
        !said.contains("rolled back") && !said.contains("a line was refused"),
        "{said}"
    );
    let exported = export_md("Fixture project", std::slice::from_ref(c));
    assert!(
        !exported.contains("rolled back") && !exported.contains("a line was refused"),
        "{exported}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_with_a_full_flash_pushes_nothing_and_says_the_flash_is_full() {
    let lab = lab().await;
    lab.dev.fill_flash();
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_not_pushed(
        &lab,
        &c,
        &before,
        "copy running-config flash:corelens-",
        &["flash", "full", "No space left on device", "corelens-"],
    );
    assert!(
        lab.dev.flash_files().is_empty(),
        "{:?}",
        lab.dev.flash_files()
    );
}

/// Log messages on the session can put the copy's refusal below the first
/// lines a refusal is looked for in.
#[tokio::test(flavor = "multi_thread")]
async fn ios_with_a_full_flash_behind_log_messages_pushes_nothing() {
    let lab = lab().await;
    lab.dev.fill_flash_behind_logs(6);
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_not_pushed(
        &lab,
        &c,
        &before,
        "copy running-config flash:corelens-",
        &["flash", "No space left on device"],
    );
}

/// A copy that asks to erase the flash first is never answered yes: the
/// question erases every file on it, the image among them.
#[tokio::test(flavor = "multi_thread")]
async fn ios_asking_to_erase_its_flash_is_answered_no_and_nothing_is_pushed() {
    let lab = lab().await;
    let image = "c2960x-universalk9-mz.152-4.E7.bin";
    lab.dev.put_on_flash(image);
    lab.dev.ask_to_erase_flash();
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert!(
        lab.dev.flash_files().iter().any(|f| f == image),
        "the flash was erased: {:?}",
        lab.dev.flash_files()
    );
    assert_not_pushed(
        &lab,
        &c,
        &before,
        "copy running-config flash:corelens-",
        &["Erase flash: before copying? [confirm]"],
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn nxos_at_its_checkpoint_limit_pushes_nothing_and_deletes_no_checkpoint() {
    let lab = lab_as(FakeKind::NxOs).await;
    lab.dev.fill_checkpoints("admin-before-upgrade-");
    let held = lab.dev.checkpoints();
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_not_pushed(
        &lab,
        &c,
        &before,
        "checkpoint corelens-",
        &["checkpoint", "as many checkpoints as it keeps"],
    );
    assert_eq!(
        lab.dev.checkpoints(),
        held,
        "every checkpoint another administrator made is still there"
    );
}

/// The checkpoints that fill a device are most likely Corelens's own, one
/// for each change before; the record says which they are.
#[tokio::test(flavor = "multi_thread")]
async fn nxos_full_of_corelens_checkpoints_says_they_are_its_own() {
    let lab = lab_as(FakeKind::NxOs).await;
    lab.dev.fill_checkpoints("corelens-0000000");
    let held = lab.dev.checkpoints();
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_not_pushed(
        &lab,
        &c,
        &before,
        "checkpoint corelens-",
        &["named corelens-", "made before earlier changes"],
    );
    assert_eq!(lab.dev.checkpoints(), held);
}

#[tokio::test(flavor = "multi_thread")]
async fn aoscx_with_its_checkpoint_refused_pushes_nothing() {
    let lab = lab_as(FakeKind::AosCx).await;
    lab.dev.refuse("copy running-config checkpoint");
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_not_pushed(
        &lab,
        &c,
        &before,
        "copy running-config checkpoint corelens-",
        &["checkpoint"],
    );
    assert!(lab.dev.checkpoints().is_empty());
}

/// PAN-OS's copy, `save config to`, sent on a session to a shell that
/// answers only what the test gives it.
async fn panos_prepare(
    save_answer: &str,
) -> (
    Result<(Checkpoint, Vec<platform::Exchange>), platform::Failed>,
    Vec<String>,
) {
    use corelens_discover::hostkeys::HostKeyStore;
    use corelens_discover::ssh::{Credentials, Secret, SshOptions};
    let dev = FakeDevice::start_as(FakeKind::OpenWrt).await;
    dev.answer("configure", "Entering configuration mode\n[edit]\n");
    dev.answer("run show config list admins", "[edit]\n");
    dev.answer("run show config list changes", "[edit]\n");
    dev.answer("save config to corelens-fixture-1.xml", save_answer);
    dev.answer("exit", "Exiting configuration mode\n");
    let login = Credentials {
        username: "reader".into(),
        password: Secret::new(crate::mcp::fake_device::PASSWORD),
        enable_password: None,
    };
    let options = SshOptions {
        port: dev.port,
        ..SshOptions::default()
    };
    let store = Arc::new(Mutex::new(HostKeyStore::default()));
    // The state is built before the session opens, so the session is not
    // left quiet while it is.
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let device = corelens_discover::ssh::Device::connect("127.0.0.1", &login, options, store, None)
        .await
        .unwrap();
    let trail = wire::Trail {
        state: &state,
        project_id: "p1".into(),
        change: "fixture-1".into(),
        step: "push",
        actor: "test".into(),
        secrets: Default::default(),
    };
    let mut wire = wire::Wire::new(device, "SW1", ("127.0.0.1", 22), trail);
    let made = {
        let mut cli = platform::Cli::new(&mut wire);
        platform::prepare(
            &mut cli,
            Platform::PanOs,
            "fixture-1",
            "",
            &platform::Admin {
                name: "reader".into(),
                partial: true,
            },
        )
        .await
    };
    wire.close().await;
    let asked = dev
        .asked()
        .into_iter()
        .filter(|a| !a.trim().is_empty())
        .collect();
    (made, asked)
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_saves_its_copy_before_a_push_and_leaves_configuration_mode() {
    let (made, asked) = panos_prepare("Config saved to corelens-fixture-1.xml\n").await;
    let (cp, _) = made.unwrap_or_else(|f| panic!("{}", f.why));
    assert_eq!(cp, Checkpoint::PanOsFile("corelens-fixture-1.xml".into()));
    assert_eq!(
        asked,
        [
            "configure",
            "run show config list admins",
            "run show config list changes",
            "save config to corelens-fixture-1.xml",
            "exit"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_with_its_save_refused_is_not_pushed_and_leaves_configuration_mode() {
    let (made, asked) = panos_prepare("Error: Could not save configuration: disk full\n").await;
    let failed = made.expect_err("a refused save is no copy");
    assert!(failed.why.contains("disk full"), "{}", failed.why);
    assert!(
        failed.transcript.iter().any(|e| e.command == "exit"),
        "{:?}",
        failed.transcript
    );
    assert_eq!(asked.last().map(String::as_str), Some("exit"), "{asked:?}");
}

/// A save that does not say it was saved is no copy, whatever it printed.
#[tokio::test(flavor = "multi_thread")]
async fn panos_with_a_save_that_does_not_say_it_saved_is_not_pushed() {
    let (made, asked) = panos_prepare("Server error : the file system is read-only\n").await;
    let failed = made.expect_err("an unconfirmed save is no copy");
    assert!(failed.why.contains("read-only"), "{}", failed.why);
    assert_eq!(asked.last().map(String::as_str), Some("exit"), "{asked:?}");
}
