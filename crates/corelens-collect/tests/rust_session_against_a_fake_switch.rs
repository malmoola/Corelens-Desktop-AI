//! The Rust session engine logging into the fake IOS switch, driven by the
//! collector end to end: recognition, the plan, the rows, a live check, a
//! command the switch stays silent on for longer than the login wait. Then
//! the two guards that hold whatever carries the session: a changed host
//! key sends no credential, and a command the read-only allowlist refuses
//! is never written to the channel.

use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::live;
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target, Transport};
use corelens_collect::rust_session::{RustSession, RustStart};
use corelens_collect::session::{guarded_run, Auth, CollectorSession, StartSession};
use serde_json::Value;

mod fake_switch;
use fake_switch::{start_switch, start_tapped, SLOW_COMMAND, SLOW_FOR};

const PASSWORD: &str = "correct-horse-fixture";
const ENABLE: &str = "FIXTURE-enable-canary";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates() -> PathBuf {
    repo().join("resources/templates/ntc")
}

async fn engine() -> RustSession {
    RustStart::new(templates())
        .start()
        .await
        .expect("the Rust engine starts")
}

fn target(port: u16) -> Target {
    Target {
        host: "127.0.0.1".into(),
        port,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    }
}

fn auth() -> Auth {
    Auth {
        username: "reader".into(),
        password: PASSWORD.into(),
        enable: Some(ENABLE.into()),
        private_key: None,
    }
}

fn catalogs() -> Vec<Catalog> {
    load_dir(&repo().join("resources/catalog")).unwrap()
}

/// What the switch has seen, once it has stopped seeing more: a session's
/// last line can still be on its way when the session has closed.
async fn settled(tap: &fake_switch::Tap) -> Vec<String> {
    let mut seen = tap.typed();
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let now = tap.typed();
        if now.len() == seen.len() {
            return now;
        }
        seen = now;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_rust_session_logs_into_the_fake_switch_and_the_collector_reads_it() {
    let (port, tap) = start_tapped().await;
    let catalogs = catalogs();
    let mut rust = engine().await;
    let run = collect_device(
        &mut rust,
        &catalogs,
        &target(port),
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    // Every reply names the Rust engine as the one that carried it, the
    // probes and the commands read as text alone included.
    assert!(!run.probes.is_empty());
    for (cmd, outcome) in run
        .probes
        .iter()
        .map(|p| (&p.cmd, &p.outcome))
        .chain(run.results.iter().map(|r| (&r.step.cmd, &r.outcome)))
    {
        assert_eq!(
            outcome.engine.as_deref(),
            Some("rust"),
            "`{cmd}` does not name the engine that carried it"
        );
    }
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert_eq!(run.identified_by.as_deref(), Some("show version"));
    assert!(run.prompt.contains("SW1#"), "{:?}", run.prompt);
    assert_eq!(run.role.as_deref(), Some("switch"));
    assert!(run.caps.contains(&"ospf".to_string()), "{:?}", run.caps);
    let by = |cmd: &str| {
        run.results
            .iter()
            .find(|r| r.step.cmd == cmd)
            .unwrap_or_else(|| panic!("{cmd} not run"))
    };
    let version = by("show version");
    assert_eq!(version.outcome.status, "ok");
    assert_eq!(version.outcome.rows[0]["hostname"], "SW1");
    assert_eq!(version.outcome.rows[0]["version"], "15.2(4)E7");
    assert_eq!(version.outcome.rows[0]["serial"][0], "FAKE0000001");
    let arp = by("show ip arp");
    assert_eq!(arp.outcome.rows.len(), 2, "{}", arp.outcome.raw);
    assert_eq!(arp.outcome.rows[0]["ip_address"], "192.0.2.1");
    assert_eq!(arp.outcome.rows[0]["mac_address"], "0000.0000.0001");
    let cdp = by("show cdp neighbors detail");
    assert_eq!(cdp.outcome.rows[0]["neighbor_name"], "SW2.lab.example.net");
    assert_eq!(cdp.outcome.rows[0]["mgmt_address"], "192.0.2.11");
    assert_eq!(
        cdp.outcome.rows[0]["local_interface"],
        "GigabitEthernet1/0/1"
    );
    let cfg = by("show running-config");
    assert!(
        !cfg.outcome.raw.contains("FAKE-COMMUNITY") && !cfg.outcome.raw.contains("$1$FAKE"),
        "{}",
        cfg.outcome.raw
    );
    assert!(cfg.outcome.raw.contains("hostname SW1"));
    assert!(
        run.results
            .iter()
            .any(|r| r.outcome.status == "unsupported"),
        "the switch's `% Invalid input` is the catalog's failed_when_contains"
    );
    // The catalog's session steps were typed, and closing typed its on_close.
    let typed = settled(&tap).await;
    for step in ["terminal length 0", "terminal width 512", "exit"] {
        assert!(typed.iter().any(|l| l == step), "{step}: {typed:?}");
    }

    // The patterns the sessions compiled are kept: a second collection compiles none.
    let compiled = rust.patterns().compiled();
    assert!(compiled > 0);
    let known = Target {
        known_host_key: run.host_key.clone(),
        ..target(port)
    };
    let again = collect_device(
        &mut rust,
        &catalogs,
        &known,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(again.failure, None, "{:?}", again.log);
    assert!(!again.host_key_first_seen);
    assert_eq!(
        rust.patterns().compiled(),
        compiled,
        "a pattern was compiled twice"
    );
    rust.quit().await;
}

/// A live check: the IOS catalog's `live_path` commands filled from a hop,
/// sent under the same guard, the replies kept; a command that needs a
/// value the hop lacks is skipped with the reason, never sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_check_asks_the_device_about_one_destination() {
    let port = start_switch().await;
    let catalogs = catalogs();
    let ios = catalogs.iter().find(|c| c.os == "cisco_ios").unwrap();
    let mut rust = engine().await;
    let target = Target {
        os_hint: Some("cisco_ios".into()),
        ..target(port)
    };
    let auth = Auth {
        username: "reader".into(),
        password: PASSWORD.into(),
        enable: None,
        private_key: None,
    };
    let vars: std::collections::BTreeMap<String, String> = [
        ("dst", "203.0.113.5"),
        ("src", "192.0.2.10"),
        ("vrf", "default"),
        ("nh", "198.51.100.2"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let run = live::ask(
        &mut rust,
        ios,
        &target,
        &auth,
        &RunOptions::default(),
        &vars,
        None,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    let by = |cmd: &str| {
        run.answers
            .iter()
            .find(|a| a.command == cmd)
            .unwrap_or_else(|| {
                panic!(
                    "{cmd}: {:?}",
                    run.answers
                        .iter()
                        .map(|a| (&a.command, &a.status))
                        .collect::<Vec<_>>()
                )
            })
    };
    let route = by("show ip route 203.0.113.5");
    assert_eq!(route.status, "ok");
    assert!(route.raw.contains("198.51.100.2"), "{}", route.raw);
    let cef = by("show ip cef exact-route 192.0.2.10 203.0.113.5");
    assert!(cef.raw.contains("addr 198.51.100.2"), "{}", cef.raw);
    // A value the hop did not give, and the traceroute (verify's job): not sent.
    let mac = by("show mac address-table address (the next hop's MAC)");
    assert_eq!(mac.status, "skipped");
    assert!(mac
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("the next hop's MAC"));
    assert_eq!(
        by("traceroute 203.0.113.5 source 192.0.2.10").status,
        "skipped"
    );
    // A command the device refuses is recorded as such, not fatal.
    assert_eq!(by("show ip arp 198.51.100.2").status, "unsupported");
    assert!(run
        .answers
        .iter()
        .filter(|a| a.status == "skipped")
        .all(|a| a.reason.is_some()));
    assert!(run.host_key_first_seen && run.host_key.is_some());
    rust.quit().await;
}

/// A command the switch says nothing to for longer than the login wait is
/// read whole: its own timeout is what bounds it, and the session is still
/// in step for the command after it. The session asks the switch for one
/// terminal, the one every session asks for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_silent_for_longer_than_the_login_wait_is_read() {
    let (port, tap) = start_tapped().await;
    let catalogs = catalogs();
    let spec = serde_json::to_value(
        &catalogs
            .iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap()
            .session,
    )
    .unwrap();
    let auth = Auth {
        username: "reader".into(),
        password: PASSWORD.into(),
        enable: None,
        private_key: None,
    };
    let mut rust = engine().await;
    // A login wait half as long as the command stays silent.
    let login_ms = (SLOW_FOR.as_millis() / 2) as u64;
    let opened = rust
        .open(
            "s",
            "127.0.0.1",
            port,
            "cisco_ios",
            &auth,
            &spec,
            3000,
            login_ms,
            None,
            "ssh",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(opened.status, "ok", "{:?}", opened.error);
    let answered = guarded_run(&mut rust, "s", SLOW_COMMAND, "none", &[], 30_000)
        .await
        .unwrap();
    assert_eq!(answered.status, "ok", "{:?}", answered.error);
    assert!(
        answered.raw.contains("System Temperature State: GREEN"),
        "{:?}",
        answered.raw
    );
    let next = guarded_run(&mut rust, "s", "show ip arp", "none", &[], 10_000)
        .await
        .unwrap();
    assert_eq!(next.status, "ok", "{:?}", next.error);
    assert!(next.raw.contains("0000.0000.0010"), "{:?}", next.raw);
    let _ = rust.close("s").await;
    rust.quit().await;
    assert_eq!(
        tap.terminals(),
        [("vt100".to_string(), 200, 200)],
        "one terminal asked for, 200 columns by 200 rows"
    );
}

/// A host key other than the one remembered: `host_key`, never `error`,
/// and no password offered — over SSH alone and where telnet would follow
/// a failed SSH login.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_host_key_sends_no_credential() {
    let (port, tap) = start_tapped().await;
    let catalogs = catalogs();
    let mut rust = engine().await;
    let first = collect_device(
        &mut rust,
        &catalogs,
        &target(port),
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(first.failure, None, "{:?}", first.log);
    assert!(first.host_key_first_seen);
    let presented = first
        .host_key
        .clone()
        .expect("the key the switch presented");
    assert!(
        presented.starts_with("SHA256:") && presented.len() > 40,
        "{presented}"
    );
    for transport in [Transport::Ssh, Transport::SshThenTelnet] {
        let typed = settled(&tap).await.len();
        let offered = tap.offered();
        let impostor = Target {
            known_host_key: Some("SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into()),
            transport,
            ..target(port)
        };
        let refused = collect_device(
            &mut rust,
            &catalogs,
            &impostor,
            &auth(),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        assert_eq!(
            refused.failure.as_deref(),
            Some("host_key"),
            "{transport:?}: {:?}",
            refused.log
        );
        assert!(
            refused
                .log
                .iter()
                .any(|l| l.contains(&presented) && l.contains("Nothing was sent")),
            "{:?}",
            refused.log
        );
        assert_eq!(
            tap.offered(),
            offered,
            "{transport:?}: a password was offered to a host with the wrong key"
        );
        assert_eq!(
            settled(&tap).await.len(),
            typed,
            "{transport:?}: something was typed"
        );
        assert!(!refused
            .log
            .iter()
            .any(|l| l.contains(PASSWORD) || l.contains(ENABLE)));
    }
    // The same key remembered is accepted.
    let known = Target {
        known_host_key: Some(presented.clone()),
        ..target(port)
    };
    let again = collect_device(
        &mut rust,
        &catalogs,
        &known,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(again.failure, None, "{:?}", again.log);
    assert_eq!(again.host_key.as_deref(), Some(presented.as_str()));
    let wrong = Auth {
        password: "wrong-password-fixture".into(),
        ..auth()
    };
    let run = collect_device(
        &mut rust,
        &catalogs,
        &target(port),
        &wrong,
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("auth"), "{:?}", run.log);
    rust.quit().await;
}

/// Every case in the allowlist's shared cases run against an open Rust
/// session: what the allowlist passes is typed, what it refuses is
/// answered `refused` and never reaches the channel.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_command_is_never_written_to_the_channel() {
    let (port, tap) = start_tapped().await;
    let catalogs = catalogs();
    let ios = catalogs.iter().find(|c| c.os == "cisco_ios").unwrap();
    let spec = serde_json::to_value(&ios.session).unwrap();
    let mut rust = engine().await;
    let opened = rust
        .open(
            "s",
            "127.0.0.1",
            port,
            "cisco_ios",
            &auth(),
            &spec,
            5000,
            5000,
            None,
            "ssh",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(opened.status, "ok", "{:?}", opened.error);
    let cases: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(repo().join("resources/catalog/allowlist-cases.json")).unwrap(),
    )
    .unwrap();
    let mut sent = Vec::new();
    let mut refused = 0;
    for case in &cases {
        let cmd = case["command"].as_str().unwrap();
        let before = tap.typed().len();
        let reply = guarded_run(&mut rust, "s", cmd, "none", &[], 5000)
            .await
            .unwrap();
        if case["verdict"] == "ok" {
            assert_ne!(reply.status, "refused", "{cmd:?}: {:?}", reply.error);
            sent.push(cmd.trim().to_string());
        } else {
            refused += 1;
            assert_eq!(reply.status, "refused", "{cmd:?}");
            assert_eq!(tap.typed().len(), before, "{cmd:?} reached the channel");
        }
    }
    assert!(refused > 0 && !sent.is_empty());
    let _ = rust.close("s").await;
    rust.quit().await;
    // Every line the switch saw after the session's own steps is an
    // allowed command, in order, and then the session's `exit`.
    let typed: Vec<String> = settled(&tap)
        .await
        .into_iter()
        .filter(|l| !l.is_empty())
        .collect();
    let start = typed
        .iter()
        .position(|l| l == &sent[0])
        .expect("the first allowed command was typed");
    assert_eq!(
        &typed[start..],
        [sent.as_slice(), &["exit".to_string()]].concat().as_slice()
    );
}

/// The login's password and enable secret, and what the device said,
/// reach neither the debug log nor any reply the engine gives.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn secrets_and_device_output_never_reach_the_log() {
    let (port, _tap) = start_tapped().await;
    let path = std::env::temp_dir().join(format!(
        "corelens-rust-session-canary-{}.log",
        std::process::id()
    ));
    corelens_discover::debuglog::start(&path, "canary").unwrap();
    let catalogs = catalogs();
    let mut rust = engine().await;
    let run = collect_device(
        &mut rust,
        &catalogs,
        &target(port),
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    let wrong = Auth {
        password: "FIXTURE-wrong-canary".into(),
        ..auth()
    };
    let refused = collect_device(
        &mut rust,
        &catalogs,
        &target(port),
        &wrong,
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    rust.quit().await;
    corelens_discover::debuglog::stop();
    let log = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(refused.failure.as_deref(), Some("auth"));
    assert!(log.contains("127.0.0.1"), "the log was written: {log}");
    for canary in [
        PASSWORD,
        ENABLE,
        "FIXTURE-wrong-canary",
        "SW2.lab.example.net",
        "FAKE-COMMUNITY",
        "192.0.2.11",
    ] {
        assert!(!log.contains(canary), "{canary} reached the debug log");
        for r in [&run, &refused] {
            assert!(
                !r.log.iter().any(|l| l.contains(canary)
                    && (canary == PASSWORD || canary == ENABLE || canary.starts_with("FIXTURE"))),
                "{canary} in the run's log"
            );
        }
    }
}

/// A login the switch refuses is submitted to it once: the password
/// method refused, with that method still on offer, is not followed by the
/// same password under keyboard-interactive. Each submission is a failed
/// login on the account. The answer is `auth`, in these words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_password_is_submitted_once() {
    let (port, tap) = start_tapped().await;
    let catalogs = catalogs();
    let spec = serde_json::to_value(
        &catalogs
            .iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap()
            .session,
    )
    .unwrap();
    let wrong = Auth {
        password: "wrong-password-fixture".into(),
        ..auth()
    };
    let mut rust = engine().await;
    let by_rust = rust
        .open(
            "r",
            "127.0.0.1",
            port,
            "cisco_ios",
            &wrong,
            &spec,
            5000,
            5000,
            None,
            "ssh",
            &[],
        )
        .await
        .unwrap();
    rust.quit().await;
    assert_eq!(by_rust.status, "auth", "{:?}", by_rust.error);
    assert_eq!(
        by_rust.error.as_deref(),
        Some("127.0.0.1 rejected the credentials")
    );
    assert_eq!(tap.offered(), 1, "the refused password was submitted again");

    assert_eq!(
        by_rust.extra.get("ssh_answered"),
        Some(&Value::Bool(true)),
        "{:?}",
        by_rust.extra
    );
}
