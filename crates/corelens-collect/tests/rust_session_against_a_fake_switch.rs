//! The Rust session engine logging into the fake IOS switch, driven by the
//! collector end to end as the sidecar is in
//! `real_sidecar_against_a_fake_switch.rs`: the same recognition, the same
//! plan and the same rows. Then the two guards that hold whichever engine
//! carries the session: a changed host key sends no credential, and a
//! command the read-only allowlist refuses is never written to the channel.
//!
//! Runs with no Python. Where the development sidecar is present (as
//! `CORELENS_SIDECAR_PYTHON` or `sidecar/.venv`) the rows are also compared
//! with the sidecar's.

use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target, Transport};
use corelens_collect::rust_session::{RustSession, RustStart};
use corelens_collect::session::{guarded_run, CollectorSession, StartSession};
use corelens_collect::sidecar::{Auth, Sidecar, SidecarLocation};
use serde_json::Value;

mod fake_switch;
use fake_switch::start_tapped;

const PASSWORD: &str = "correct-horse-fixture";
const ENABLE: &str = "FIXTURE-enable-canary";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates() -> PathBuf {
    repo().join("resources/templates/ntc")
}

fn dev_sidecar() -> Option<SidecarLocation> {
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo().join("sidecar"));
        return Some(SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates(),
        });
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    venv.exists().then(|| SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates(),
    })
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

/// Per step: command, outcome, error and rows.
fn steps(run: &DeviceRun) -> Vec<(String, String, Option<String>, Vec<Value>)> {
    run.results
        .iter()
        .map(|r| {
            (
                r.step.cmd.clone(),
                r.outcome.status.clone(),
                r.outcome.error.clone(),
                r.outcome.rows.clone(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_rust_session_logs_into_the_fake_switch_and_gives_the_sidecar_s_rows() {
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
    // No sidecar had any part in this run, and no reply says one had:
    // the probes and the commands read as text alone included.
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
            "`{cmd}` names another engine"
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
    let arp = by("show ip arp");
    assert_eq!(arp.outcome.rows.len(), 2, "{}", arp.outcome.raw);
    assert_eq!(arp.outcome.rows[0]["mac_address"], "0000.0000.0001");
    let cdp = by("show cdp neighbors detail");
    assert_eq!(cdp.outcome.rows[0]["mgmt_address"], "192.0.2.11");
    let cfg = by("show running-config");
    assert!(
        !cfg.outcome.raw.contains("FAKE-COMMUNITY") && !cfg.outcome.raw.contains("$1$FAKE"),
        "{}",
        cfg.outcome.raw
    );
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

    if let Some(location) = dev_sidecar() {
        let mut sidecar = Sidecar::spawn(&location).await.expect("the sidecar starts");
        let by_sidecar = collect_device(
            &mut sidecar,
            &catalogs,
            &target(port),
            &auth(),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        sidecar.quit().await;
        assert_eq!(steps(&run), steps(&by_sidecar));
        for (r, s) in run.results.iter().zip(&by_sidecar.results) {
            assert_eq!(r.outcome.raw, s.outcome.raw, "`{}`", s.step.cmd);
        }
        assert_eq!(
            (
                run.os.clone(),
                run.role.clone(),
                run.caps.clone(),
                run.prompt.clone()
            ),
            (
                by_sidecar.os,
                by_sidecar.role,
                by_sidecar.caps,
                by_sidecar.prompt
            )
        );
    } else {
        eprintln!("no development sidecar: the rows were not compared with the sidecar's");
    }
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

/// A login the switch refuses is submitted to it once, by either engine:
/// the password method refused, with that method still on offer, is not
/// followed by the same password under keyboard-interactive. Each
/// submission is a failed login on the account. Both engines answer `auth`
/// in the same words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_password_is_submitted_once_by_either_engine() {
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

    let Some(location) = dev_sidecar() else {
        eprintln!("the sidecar's half skipped: no development sidecar");
        return;
    };
    let mut sidecar = Sidecar::spawn(&location).await.expect("the sidecar starts");
    let by_sidecar = sidecar
        .open(
            "s",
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
    sidecar.quit().await;
    assert_eq!(by_sidecar.status, "auth", "{:?}", by_sidecar.error);
    assert_eq!(by_sidecar.error, by_rust.error);
    assert_eq!(tap.offered(), 2, "the sidecar submitted it more than once");
    for answered in [&by_rust, &by_sidecar] {
        assert_eq!(
            answered.extra.get("ssh_answered"),
            Some(&Value::Bool(true)),
            "{:?}",
            answered.extra
        );
    }
}
