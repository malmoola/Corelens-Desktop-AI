//! Arista EOS, on a fake of its own: a change is copied to flash first,
//! typed into a configuration session of its own, compared with `show
//! session-config diffs`, committed under the session's commit timer, and
//! confirmed by a second commit of that session only once its checks pass.
//! A refused line aborts the session; a session diff that shows more than
//! the change aborts it too. While the timer waits, a rollback aborts the
//! session; once it is settled, the copy on flash is restored, after the
//! device's own diff of it. A session left open, or one waiting on its
//! timer, stops a new one, and a device waiting on its timer takes no other
//! change or save.

use super::*;

const HELD: &str = "waiting for its timer or for your decision";

fn location() -> Value {
    json!({ "target": "SW1", "commands": ["snmp-server location fixture-lab"], "reason": "say where it is" })
}

fn location_failing_verification() -> Value {
    let mut args = location();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    args
}

fn session(c: &Change) -> String {
    format!("corelens-{}", c.id)
}

fn copy(c: &Change) -> String {
    format!("flash:corelens-{}.cfg", c.id)
}

fn typed_name(c: &Change) -> (Vec<u32>, Vec<String>) {
    (vec![0], vec![c.targets[0].device.clone()])
}

fn at(asked: &[String], what: &str) -> usize {
    asked
        .iter()
        .position(|a| a == what)
        .unwrap_or_else(|| panic!("`{what}` was not sent: {asked:?}"))
}

/// The device's whole timer and a second more.
fn past(t: &Target) -> Duration {
    Duration::from_secs(
        u64::from(t.timer.as_ref().expect("a timer sized at proposal").minutes) * 60 + 1,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_change_runs_in_its_own_session_under_the_commit_timer_and_is_confirmed_after_its_checks(
) {
    let lab = lab_as(FakeKind::Eos).await;
    let before = lab.dev.running();
    let (outcome, c) = lab.propose_and(location(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.platform, platform::Platform::AristaEos);
    assert_eq!(
        t.status,
        TargetStatus::Verified,
        "{} {:?}",
        t.message,
        lab.dev.asked()
    );
    let timer = t.timer.as_ref().expect("a commit timer sized at proposal");
    assert_eq!(
        timer.command,
        format!(
            "commit timer {:02}:{:02}:00",
            timer.minutes / 60,
            timer.minutes % 60
        )
    );
    let asked = lab.dev.asked();
    let copied = at(&asked, &format!("copy running-config {}", copy(&c)));
    let opened = at(&asked, &format!("configure session {}", session(&c)));
    let line = at(&asked, "snmp-server location fixture-lab");
    let diffs = at(&asked, "show session-config diffs");
    let committed = at(&asked, &timer.command);
    let confirmed = at(&asked, &format!("configure session {} commit", session(&c)));
    assert!(
        copied < opened
            && opened < line
            && line < diffs
            && diffs < committed
            && committed < confirmed,
        "{asked:?}"
    );
    // The sessions are read before one is opened, and the timer before it
    // is confirmed.
    assert!(
        asked[..opened]
            .iter()
            .any(|a| a == "show configuration sessions"),
        "{asked:?}"
    );
    assert!(
        asked[committed..confirmed]
            .iter()
            .any(|a| a == "show configuration sessions"),
        "{asked:?}"
    );
    assert!(!lab.dev.unconfirmed());
    assert!(lab
        .dev
        .running()
        .contains(&"snmp-server location fixture-lab".to_string()));
    assert_eq!(lab.dev.startup(), before, "a change never saves");
    assert!(
        !asked
            .iter()
            .any(|a| a.starts_with("write") || a.contains("startup-config")),
        "{asked:?}"
    );
    assert!(
        lab.dev
            .eos_sessions()
            .contains(&(session(&c), "completed".to_string())),
        "{:?}",
        lab.dev.eos_sessions()
    );
    assert!(outcome.text.contains("Not saved"), "{}", outcome.text);
    // Confirmed, it stays when the timer would have run out.
    lab.dev.advance(past(t));
    assert!(
        lab.dev
            .running()
            .contains(&"snmp-server location fixture-lab".to_string()),
        "the confirm kept it"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_past_the_commit_timer_the_device_reverts_the_session_commit_and_the_read_back_says_so()
{
    let lab = lab_as(FakeKind::Eos).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(location_failing_verification(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(t.confirm_by_ms.is_some() && lab.dev.unconfirmed());
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| *a == format!("configure session {} commit", session(&c))),
        "nothing confirms a change its checks held"
    );
    assert_ne!(lab.dev.running(), before);
    lab.dev.advance(past(t));
    assert_eq!(
        lab.dev.running(),
        before,
        "the device put back the configuration from before the commit"
    );
    let mark = lab.dev.asked().len();
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        lab.asked_since(mark),
        ["show configuration sessions", "show running-config"],
        "only the two reads"
    );
    let t = &after.targets[0];
    assert_eq!(t.status, TargetStatus::RolledBack, "{}", t.message);
    assert!(
        t.message.contains("Rolled back by the device"),
        "{}",
        t.message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_rollback_after_the_confirm_restores_the_copy_once_its_diff_shows_only_the_change() {
    let lab = lab_as(FakeKind::Eos).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(location(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let mark = lab.dev.asked().len();
    let proposed = lab.plan_rollback(&c.id, 0);
    assert_eq!(
        proposed.targets[0].mechanism,
        Some(rollback::Mechanism::DeviceCopy)
    );
    assert_eq!(
        proposed.targets[0].commands,
        [format!("configure replace {}", copy(&c))]
    );
    assert_eq!(
        proposed.targets[0].preview.as_deref(),
        Some(format!("diff running-config {}", copy(&c)).as_str())
    );
    let back = lab.settle(&proposed.id, typed_name).await;
    let asked = lab.asked_since(mark);
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{} {asked:?}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    let preview = at(&asked, &format!("diff running-config {}", copy(&c)));
    let replace = at(&asked, &format!("configure replace {}", copy(&c)));
    assert!(preview < replace, "{asked:?}");
}

// Someone else changed the switch after the change was confirmed: restoring
// the copy would take their line out too. The device's own diff shows it,
// and nothing is restored.
#[tokio::test(flavor = "multi_thread")]
async fn eos_a_rollback_whose_diff_shows_more_than_the_change_restores_nothing() {
    let lab = lab_as(FakeKind::Eos).await;
    let (_, c) = lab.propose_and(location(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.dev.configure(&["snmp-server contact fixture-other"]);
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    assert!(
        !asked.iter().any(|a| a.starts_with("configure replace")),
        "{asked:?}"
    );
    assert_eq!(lab.dev.running(), changed);
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains("Nothing was written") && t.message.contains("fixture-other"),
        "{}",
        t.message
    );
}

// Another administrator takes an mtu out of a second interface after the
// change took one out of the first. The device's diff shows that line in a
// hunk of its own whose `interface` line is outside its context: read under
// the block of the hunk before, it looks like the change's own line, and
// restoring the copy would put their line back.
#[tokio::test(flavor = "multi_thread")]
async fn eos_a_rollback_diff_line_in_a_later_hunk_is_never_read_under_an_earlier_hunk_s_block() {
    let lab = lab_as(FakeKind::Eos).await;
    lab.dev.configure(&[
        "interface Ethernet5",
        " mtu 9000",
        " speed forced 10000full",
        " load-interval 30",
        " logging event link-status",
        "interface Ethernet9",
        " speed forced 10000full",
        " load-interval 30",
        " logging event link-status",
        " mtu 9000",
    ]);
    let args = json!({ "target": "SW1", "commands": ["interface Ethernet5", "   no mtu 9000"], "reason": "back to the default mtu" });
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.dev.configure(&["interface Ethernet9", " no mtu 9000"]);
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    assert!(
        asked.iter().any(|a| a.starts_with("diff running-config")),
        "{asked:?}"
    );
    assert!(
        !asked.iter().any(|a| a.starts_with("configure replace")),
        "{asked:?}"
    );
    assert_eq!(
        lab.dev.running(),
        changed,
        "the other administrator's change stays"
    );
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains("Nothing was written") && t.message.contains("mtu 9000"),
        "{}",
        t.message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_rollback_while_the_timer_waits_aborts_the_change_s_own_session() {
    let lab = lab_as(FakeKind::Eos).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(location_failing_verification(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    let proposed = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    assert_eq!(
        proposed.targets[0].mechanism,
        Some(rollback::Mechanism::AbortSession)
    );
    assert_eq!(
        proposed.targets[0].commands,
        [format!("configure session {} abort", session(&c))]
    );
    let mark = lab.dev.asked().len();
    let back = lab.settle(&proposed.id, typed_name).await;
    let asked = lab.asked_since(mark);
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{} {asked:?}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    assert!(!lab.dev.unconfirmed());
    let preview = at(&asked, &format!("diff running-config {}", copy(&c)));
    let abort = at(&asked, &format!("configure session {} abort", session(&c)));
    assert!(
        asked[preview..abort]
            .iter()
            .any(|a| a == "show configuration sessions"),
        "the timer is read before the abort: {asked:?}"
    );
}

// Another administrator's session waits on its own commit timer: aborting
// "the" pending session would take back their change, so nothing is sent.
#[tokio::test(flavor = "multi_thread")]
async fn eos_an_abort_is_sent_only_while_the_timer_waiting_is_the_change_s_own() {
    let lab = lab_as(FakeKind::Eos).await;
    let (_, c) = lab.propose_and(location_failing_verification(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    let proposed = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    // Their timer replaces the one this change started, as the device
    // allows one at a time.
    lab.dev.commit_elsewhere();
    lab.dev.pending_confirm_elsewhere();
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.settle(&proposed.id, typed_name).await;
    let asked = lab.asked_since(mark);
    assert!(!asked.iter().any(|a| a.ends_with(" abort")), "{asked:?}");
    assert_eq!(lab.dev.running(), changed);
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RollbackFailed,
        "{}",
        back.targets[0].message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_session_left_open_elsewhere_stops_a_new_one_and_says_whose() {
    let lab = lab_as(FakeKind::Eos).await;
    lab.dev.eos_session_left_open("maint-fixture");
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(location(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("maint-fixture") && t.message.contains("pending"),
        "{}",
        t.message
    );
    assert!(
        t.message.starts_with("Nothing was changed"),
        "{}",
        t.message
    );
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("configure session")),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_session_waiting_on_its_timer_elsewhere_stops_a_new_one() {
    let lab = lab_as(FakeKind::Eos).await;
    lab.dev.pending_confirm_elsewhere();
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(location(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("show configuration sessions"),
        "{}",
        t.message
    );
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("configure session")),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(lab.dev.running(), before);
    assert!(lab.dev.unconfirmed(), "their timer is left to them");
}

// A sessions read Corelens cannot read is not taken as "none open".
#[tokio::test(flavor = "multi_thread")]
async fn eos_a_sessions_read_that_says_nothing_known_stops_the_push() {
    let lab = lab_as(FakeKind::Eos).await;
    // A line of its own, as the device prints it: without its line end
    // the prompt never starts a line, the read hangs until it is given up
    // on, and the push stops at the copy instead, for another reason.
    lab.dev.answer(
        "show configuration sessions",
        "% Unavailable command (not supported on this hardware platform)\n",
    );
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(location(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message
            .contains(crate::mcp::changes::platform::eos::UNREAD),
        "{}",
        t.message
    );
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("configure session")),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_refused_line_aborts_the_session_and_nothing_reaches_the_running_configuration() {
    let lab = lab_as(FakeKind::Eos).await;
    lab.dev.refuse("location BAD");
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": ["snmp-server contact fixture-first", "snmp-server location BAD"], "reason": "two lines" });
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("refused") && t.message.contains("nothing was left changed"),
        "{}",
        t.message
    );
    let asked = lab.dev.asked();
    let refused = at(&asked, "snmp-server location BAD");
    assert_eq!(
        asked.get(refused + 1).map(String::as_str),
        Some("abort"),
        "{asked:?}"
    );
    assert!(!asked.iter().any(|a| a.starts_with("commit")), "{asked:?}");
    assert_eq!(lab.dev.running(), before);
    assert!(
        !lab.dev
            .eos_sessions()
            .iter()
            .any(|(n, _)| *n == session(&c)),
        "the session is gone: {:?}",
        lab.dev.eos_sessions()
    );
}

// The device's own diff of the session shows a line the change did not
// type: committing would put it on the running configuration unapproved.
#[tokio::test(flavor = "multi_thread")]
async fn eos_a_session_diff_beyond_the_change_s_lines_is_aborted_not_committed() {
    let lab = lab_as(FakeKind::Eos).await;
    lab.dev
        .knock_on("location", &["snmp-server contact fixture-extra"]);
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(location(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("show session-config diffs") && t.message.contains("fixture-extra"),
        "{}",
        t.message
    );
    let asked = lab.dev.asked();
    let diffs = at(&asked, "show session-config diffs");
    assert_eq!(
        asked.get(diffs + 1).map(String::as_str),
        Some("abort"),
        "{asked:?}"
    );
    assert!(!asked.iter().any(|a| a.starts_with("commit")), "{asked:?}");
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_device_waiting_on_its_commit_timer_takes_no_other_change_or_save() {
    let lab = lab_as(FakeKind::Eos).await;
    let (_, first) = lab.propose_and(location_failing_verification(), all).await;
    assert_eq!(
        first.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        first.targets[0].message
    );
    let mark = lab.dev.asked().len();
    let second = json!({ "target": "SW1", "commands": ["snmp-server contact fixture-second"], "reason": "another" });
    let out = lab.call("propose_config_change", second).await;
    assert!(
        out.is_error && out.text.contains(HELD) && out.text.contains(&first.id),
        "{}",
        out.text
    );
    let saved = lab
        .call(
            "propose_save_config",
            json!({ "target": "SW1", "reason": "keep it" }),
        )
        .await;
    assert!(
        saved.is_error && saved.text.contains(HELD),
        "{}",
        saved.text
    );
    assert_eq!(
        lab.dev.asked().len(),
        mark,
        "nothing was sent to the device"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_keep_confirms_the_change_s_session_while_its_timer_waits() {
    let lab = lab_as(FakeKind::Eos).await;
    let (_, c) = lab.propose_and(location_failing_verification(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
    assert_eq!(
        keep.targets[0].commands,
        [format!("configure session {} commit", session(&c))]
    );
    let kept = lab.settle(&keep.id, typed_name).await;
    assert_eq!(
        kept.targets[0].status,
        TargetStatus::Kept,
        "{}",
        kept.targets[0].message
    );
    assert!(!lab.dev.unconfirmed());
    lab.dev.advance(past(&c.targets[0]));
    assert!(lab
        .dev
        .running()
        .contains(&"snmp-server location fixture-lab".to_string()));
}

// Later releases name the session waiting on its timer on a line of their
// own, its row in the table `committed`.
#[tokio::test(flavor = "multi_thread")]
async fn eos_the_sessions_read_of_later_releases_is_read_the_same() {
    let lab = lab_as(FakeKind::Eos).await;
    lab.dev.eos_sessions_named_line();
    let (_, c) = lab.propose_and(location(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    assert!(!lab.dev.unconfirmed());
    let lab = lab_as(FakeKind::Eos).await;
    lab.dev.eos_sessions_named_line();
    lab.dev.pending_confirm_elsewhere();
    let (_, c) = lab.propose_and(location(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::PushFailed,
        "{}",
        c.targets[0].message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_a_save_is_its_own_approval_and_writes_memory() {
    let lab = lab_as(FakeKind::Eos).await;
    let (_, c) = lab.propose_and(location(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    assert_ne!(lab.dev.startup(), lab.dev.running());
    let (saved, _) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "SW1", "reason": "keep it" }),
            ),
            |c| {
                assert_eq!(c.kind, Kind::Save);
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap();
            },
        )
        .await;
    assert!(saved.text.contains("Saved"), "{}", saved.text);
    assert_eq!(lab.dev.startup(), lab.dev.running());
    assert!(lab.dev.asked().iter().any(|a| a == "write memory"));
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_lines_that_would_drive_the_session_are_refused_at_proposal() {
    let lab = lab_as(FakeKind::Eos).await;
    for line in [
        "rollback clean-config",
        "configure session other",
        "configure replace flash:fixture.cfg",
        "commit",
        "abort",
        "copy flash:fixture.cfg running-config",
    ] {
        let out = lab
            .call(
                "propose_config_change",
                json!({ "target": "SW1", "commands": [line], "reason": "x" }),
            )
            .await;
        assert!(out.is_error, "{line}: {}", out.text);
    }
    assert!(lab.shown.lock().unwrap().is_empty());
    assert!(
        !lab.dev.asked().iter().any(|a| a.starts_with("configure")),
        "{:?}",
        lab.dev.asked()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn eos_show_commands_run_and_others_are_refused() {
    let lab = lab_as(FakeKind::Eos).await;
    let out = lab.call("run_show_command", json!({ "target": "SW1", "command": "show version", "investigation_id": crate::mcp::investigations::TEST_ID })).await;
    assert!(
        !out.is_error && out.text.contains("Software image version"),
        "{}",
        out.text
    );
    let out = lab.call("run_show_command", json!({ "target": "SW1", "command": "bash ls", "investigation_id": crate::mcp::investigations::TEST_ID })).await;
    assert!(out.is_error, "{}", out.text);
    assert!(!lab.dev.asked().iter().any(|a| a == "bash ls"));
}
