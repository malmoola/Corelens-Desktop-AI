//! The fake device driven over its own shell: answers worked out from the
//! running configuration, confirm timers on the clock the test moves, and
//! slow replies.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Device, Secret, SshOptions};

use super::{typed_duration, FakeDevice, FakeKind, PASSWORD};

async fn connect(dev: &FakeDevice) -> Device {
    let login = Credentials {
        username: "reader".into(),
        password: Secret::new(PASSWORD),
        enable_password: None,
    };
    let options = SshOptions {
        port: dev.port,
        ..SshOptions::default()
    };
    Device::connect(
        "127.0.0.1",
        &login,
        options,
        Arc::new(Mutex::new(HostKeyStore::default())),
        None,
    )
    .await
    .expect("a session to the fake")
}

const MINUTE: Duration = Duration::from_secs(60);

/// A FortiGate has no command that turns paging off, and a login does not
/// send it the ones other platforms have: each would be a refused command
/// in its log.
#[tokio::test(flavor = "multi_thread")]
async fn a_fortigate_is_sent_nothing_to_turn_paging_off() {
    let dev = FakeDevice::start_as(FakeKind::FortiOs).await;
    let mut s = connect(&dev).await;
    assert!(s.sent_at_login().is_empty(), "{:?}", s.sent_at_login());
    assert!(s.run("get system status").await.is_ok());
    s.close().await;
    let asked: Vec<String> = dev
        .asked_all()
        .into_iter()
        .filter(|c| !c.trim().is_empty())
        .collect();
    assert_eq!(asked, ["get system status"]);
}

/// A root shell says it has no `terminal`; it has no `no page` either, and
/// is not sent it. Asked what it is, it is asked only the version
/// spellings a shell runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_is_sent_one_paging_command_and_only_a_shell_s_version_spellings() {
    let dev = FakeDevice::start_as(FakeKind::OpenWrt).await;
    let mut s = connect(&dev).await;
    let sent: Vec<&str> = s.sent_at_login().iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(sent, ["terminal length 0"]);
    assert_eq!(s.banner().await, None);
    s.close().await;
    let asked: Vec<String> = dev
        .asked_all()
        .into_iter()
        .filter(|c| !c.trim().is_empty())
        .collect();
    assert_eq!(
        asked,
        [
            "terminal length 0",
            "show version",
            "mca-cli-op info",
            "net show system",
            "nv show system",
        ],
        "{asked:?}"
    );
}

#[test]
fn a_timer_is_given_the_minutes_or_seconds_typed() {
    assert_eq!(typed_duration(&["5"], 10), 5 * MINUTE);
    assert_eq!(typed_duration(&["idle", "3"], 10), 3 * MINUTE);
    assert_eq!(
        typed_duration(&["90", "seconds"], 10),
        Duration::from_secs(90)
    );
    assert_eq!(typed_duration(&[], 10), 10 * MINUTE);
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_reverts_when_its_clock_passes_the_timer_and_not_before() {
    let dev = FakeDevice::start_as(FakeKind::IosWithArchive).await;
    let before = dev.running();
    let mut s = connect(&dev).await;
    assert!(s
        .run("show ip interface brief")
        .await
        .unwrap()
        .contains("GigabitEthernet1/0/1   unassigned      YES unset  up"));
    for line in [
        "configure terminal revert timer 5",
        "interface GigabitEthernet1/0/1",
        "shutdown",
        "end",
    ] {
        s.run(line).await.unwrap();
    }
    let brief = s.run("show ip interface brief").await.unwrap();
    assert!(
        brief.contains(
            "GigabitEthernet1/0/1   unassigned      YES unset  administratively down down"
        ),
        "{brief}"
    );
    assert!(s
        .run("show interfaces status")
        .await
        .unwrap()
        .contains("Gi1/0/1   uplink to RTR1     disabled"));
    assert!(s
        .run("show archive config rollback timer")
        .await
        .unwrap()
        .contains("Timer value: 5 min"));
    assert_eq!(dev.timer_left(), Some(5 * MINUTE));

    dev.advance(5 * MINUTE - Duration::from_secs(1));
    assert!(
        dev.unconfirmed(),
        "a second before its deadline the change still waits"
    );
    assert_ne!(dev.running(), before);

    dev.advance(Duration::from_secs(1));
    assert!(!dev.unconfirmed());
    assert_eq!(
        dev.running(),
        before,
        "the configuration from before the timer is back"
    );
    assert!(s
        .run("show ip interface brief")
        .await
        .unwrap()
        .contains("GigabitEthernet1/0/1   unassigned      YES unset  up"));
    assert!(s
        .run("show archive config rollback timer")
        .await
        .unwrap()
        .contains("No Rollback Confirmed Change pending"));
    s.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_confirmed_before_its_deadline_keeps_the_change() {
    let dev = FakeDevice::start_as(FakeKind::IosWithArchive).await;
    let mut s = connect(&dev).await;
    for line in [
        "configure terminal revert timer 5",
        "ip route 198.51.100.0 255.255.255.0 192.0.2.254",
        "end",
    ] {
        s.run(line).await.unwrap();
    }
    assert!(s
        .run("show ip route static")
        .await
        .unwrap()
        .contains("S        198.51.100.0/24 [1/0] via 192.0.2.254"));
    dev.advance(4 * MINUTE);
    s.run("configure confirm").await.unwrap();
    assert_eq!(dev.timer_left(), None);
    dev.advance(60 * MINUTE);
    assert!(
        dev.running()
            .iter()
            .any(|l| l == "ip route 198.51.100.0 255.255.255.0 192.0.2.254"),
        "{:?}",
        dev.running()
    );
    assert!(s
        .run("show ip route static")
        .await
        .unwrap()
        .contains("198.51.100.0/24"));
    s.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn junos_counts_down_its_commit_confirmed_and_rolls_itself_back() {
    let dev = FakeDevice::start_as(FakeKind::Junos).await;
    let before = dev.running();
    let mut s = connect(&dev).await;
    assert!(s
        .run("show route")
        .await
        .unwrap()
        .contains("0.0.0.0/0          *[Static/5]"));
    for line in [
        "configure exclusive",
        "set interfaces irb unit 10 disable",
        "set interfaces ge-0/0/5 disable",
        "commit confirmed 2 comment \"fixture 9\"",
        "exit",
    ] {
        s.run(line).await.unwrap();
    }
    let terse = s.run("show interfaces terse").await.unwrap();
    assert!(
        terse.contains("ge-0/0/5                down  down")
            && terse.contains("irb.10                  down  down"),
        "{terse}"
    );
    assert!(s
        .run("show route")
        .await
        .unwrap()
        .contains("(0 active, 0 holddown, 1 hidden)"));
    assert!(s
        .run("show system commit")
        .await
        .unwrap()
        .contains("commit confirmed, rollback in 2mins"));

    dev.advance(Duration::from_secs(61));
    assert!(s
        .run("show system commit")
        .await
        .unwrap()
        .contains("commit confirmed, rollback in 1mins"));
    assert_ne!(dev.running(), before);

    dev.advance(Duration::from_secs(59));
    assert_eq!(dev.running(), before);
    let log = s.run("show system commit").await.unwrap();
    assert!(
        log.lines()
            .find(|l| l.trim_start().starts_with("0 "))
            .is_some_and(|l| l.contains("by root via other")),
        "{log}"
    );
    assert!(s
        .run("show interfaces terse")
        .await
        .unwrap()
        .contains("ge-0/0/5                up    up"));
    assert!(s
        .run("show route")
        .await
        .unwrap()
        .contains("0.0.0.0/0          *[Static/5]"));
    s.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_reply_is_held_back_and_others_are_not() {
    let dev = FakeDevice::start().await;
    // Ten minutes: another reply held back by it could never pass for a
    // slow machine.
    dev.delay("Show Version", 600_000);
    let mut s = connect(&dev).await;
    let arp = tokio::time::timeout(Duration::from_secs(120), s.run("show ip arp"))
        .await
        .expect("held back by another command's delay");
    assert!(arp.unwrap().contains("192.0.2.1"));
    // A reader that gives up sooner than the device answers gets nothing.
    assert!(s
        .run_within("show version", Duration::from_millis(100))
        .await
        .is_err());
    s.close().await;
    // The reply comes, once its time has passed.
    dev.delay("Show Version", 400);
    let mut s = connect(&dev).await;
    let started = Instant::now();
    assert!(s
        .run("show version")
        .await
        .unwrap()
        .contains("Cisco IOS Software"));
    assert!(
        started.elapsed() >= Duration::from_millis(400),
        "{:?}",
        started.elapsed()
    );
    s.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nx_os_and_aos_cx_do_not_answer_ios_only_reads() {
    for kind in [FakeKind::NxOs, FakeKind::AosCx] {
        let dev = FakeDevice::start_as(kind).await;
        let mut s = connect(&dev).await;
        for command in ["show ip interface brief", "show ip route static"] {
            let said = s.run(command).await.unwrap();
            assert!(
                said.contains("% Invalid input"),
                "{kind:?} answered {command}: {said}"
            );
        }
        s.close().await;
    }
}

// `rollback <n>` loads the configuration of entry `n` of the commit log,
// counted from the newest; a confirm that changes nothing is an entry of
// its own only where the device logs every commit.
#[tokio::test(flavor = "multi_thread")]
async fn junos_rollback_n_is_the_configuration_of_log_entry_n() {
    for every in [false, true] {
        let dev = FakeDevice::start_as(FakeKind::Junos).await;
        if every {
            dev.log_every_commit();
        }
        let before = dev.running();
        let mut s = connect(&dev).await;
        for line in [
            "configure exclusive",
            "set interfaces ge-0/0/5 description fixture-a",
            "commit confirmed 5 comment \"fixture 1\"",
            "commit",
            "exit",
        ] {
            s.run(line).await.unwrap();
        }
        let changed = dev.running();
        let log = s.run("show system commit").await.unwrap();
        let entries = log.lines().filter(|l| l.contains(" by ")).count();
        assert_eq!(entries, if every { 2 } else { 1 }, "{log}");
        let back = if every { 2 } else { 1 };
        assert!(s
            .run(&format!("show configuration | compare rollback {back}"))
            .await
            .unwrap()
            .contains("+    description fixture-a;"));
        s.run("configure exclusive").await.unwrap();
        let preview = s
            .run(&format!("show | compare rollback {back}"))
            .await
            .unwrap();
        assert!(
            preview.contains("+    description fixture-a;")
                && preview.contains("-    description spare;"),
            "{preview}"
        );
        assert!(s
            .run(&format!("rollback {}", back + 1))
            .await
            .unwrap()
            .contains("does not exist"));
        s.run(&format!("rollback {back}")).await.unwrap();
        s.run("commit").await.unwrap();
        s.run("exit").await.unwrap();
        assert_eq!(dev.running(), before, "every: {every}");
        assert_ne!(changed, before);
        s.close().await;
    }
}

/// A session the test leaves quiet for a while (building its state on a
/// busy machine, say) is still open when the test next types into it: the
/// fake does not hang up on a session sooner than the client itself would
/// give up waiting for an answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_left_quiet_longer_than_half_a_minute_is_still_open() {
    let dev = FakeDevice::start_as(FakeKind::Ios).await;
    let mut s = connect(&dev).await;
    tokio::time::sleep(
        SshOptions::default()
            .command_timeout
            .min(Duration::from_secs(35)),
    )
    .await;
    let out = s
        .run("show running-config")
        .await
        .expect("the quiet session was closed");
    assert!(out.contains("hostname SW1"), "{out}");
}

// IOS XR's `rollback configuration to <id>` goes back to the configuration
// from before commit `<id>`: it undoes that commit and every one after it,
// as the command reference says, and its preview prints what it would type.
#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_rolls_back_to_the_configuration_before_the_commit_named() {
    let dev = FakeDevice::start_as(FakeKind::IosXr).await;
    let before = dev.running();
    let recorded = *dev.xr_commit_ids().last().unwrap();
    let mut s = connect(&dev).await;
    for line in [
        "configure exclusive",
        "interface GigabitEthernet0/0/0/5",
        " description fixture-a",
        "commit",
        "end",
    ] {
        s.run(line).await.unwrap();
    }
    let ours = *dev.xr_commit_ids().last().unwrap();
    assert_eq!(ours, recorded + 1);
    let list = s.run("show configuration commit list 1").await.unwrap();
    assert!(
        list.lines()
            .any(|l| l.starts_with("1 ") && l.contains(&ours.to_string())),
        "{list}"
    );
    let preview = s
        .run(&format!("show configuration rollback changes to {ours}"))
        .await
        .unwrap();
    assert!(preview.contains("description spare"), "{preview}");
    s.run(&format!("rollback configuration to {ours}"))
        .await
        .unwrap();
    assert_eq!(dev.running(), before);
    s.close().await;
}

// A trial commit belongs to the session that made it: confirmed there it
// stays; that session gone unconfirmed, or the timer run out, it reverts.
#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_a_trial_commit_lives_with_its_session_and_its_timer() {
    let dev = FakeDevice::start_as(FakeKind::IosXr).await;
    let before = dev.running();
    let mut s = connect(&dev).await;
    for line in [
        "configure exclusive",
        "interface GigabitEthernet0/0/0/5",
        " description fixture-a",
    ] {
        s.run(line).await.unwrap();
    }
    assert!(
        s.run("commit confirmed 20")
            .await
            .unwrap()
            .contains("% Invalid input"),
        "below 30 seconds"
    );
    assert!(
        s.run("commit confirmed 301")
            .await
            .unwrap()
            .contains("% Invalid input"),
        "above 300 seconds"
    );
    s.run("commit confirmed 120").await.unwrap();
    assert!(dev.unconfirmed());
    assert_eq!(dev.timer_left(), Some(Duration::from_secs(120)));
    assert!(s
        .run("do show running-config")
        .await
        .unwrap()
        .contains("description fixture-a"));
    s.close().await;
    // The session's end reaches the fake a moment later.
    let reverted = tokio::time::timeout(
        Duration::from_secs(120),
        crate::test_wait::until(|| (!dev.unconfirmed()).then_some(())),
    )
    .await;
    assert!(
        reverted.is_ok(),
        "the session's end never reverted the trial commit"
    );
    assert_eq!(
        dev.running(),
        before,
        "the session ended unconfirmed: reverted"
    );

    let mut s = connect(&dev).await;
    for line in [
        "configure exclusive",
        "interface GigabitEthernet0/0/0/5",
        " description fixture-b",
        "commit confirmed 60",
    ] {
        s.run(line).await.unwrap();
    }
    dev.advance(Duration::from_secs(60));
    assert_eq!(dev.running(), before, "the timer ran out: reverted");
    for line in [
        "interface GigabitEthernet0/0/0/5",
        " description fixture-c",
        "commit confirmed 60",
        "commit",
        "end",
    ] {
        s.run(line).await.unwrap();
    }
    assert!(!dev.unconfirmed());
    assert!(dev
        .running()
        .iter()
        .any(|l| l.contains("description fixture-c")));
    s.close().await;
}
