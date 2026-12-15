//! The real sidecar — scrapli over paramiko, TextFSM with the vendored
//! templates — logging into a fake IOS switch served by russh, driven by
//! the collector end to end: fingerprint through a generic session, then
//! the catalog session, probes, plan, commands parsed into rows.
//!
//! Needs the development sidecar (`sidecar/.venv`, see sidecar/README.md)
//! or `CORELENS_SIDECAR_PYTHON`; without either the test says so and
//! passes, because `cargo test` must run on a machine with no Python.

use std::path::PathBuf;

use corelens_catalog::load_dir;
use corelens_collect::live;
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target};
use corelens_collect::sidecar::{Auth, Sidecar, SidecarLocation};

mod fake_switch;
use fake_switch::{start_switch, start_tapped, SLOW_COMMAND, SLOW_FOR};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dev_sidecar() -> Option<SidecarLocation> {
    let templates = repo().join("resources/templates/ntc");
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo().join("sidecar"));
        return Some(SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates,
        });
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    venv.exists().then(|| SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_real_sidecar_logs_into_a_fake_switch_and_the_collector_reads_it() {
    let Some(location) = dev_sidecar() else {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    };
    let (port, tap) = start_tapped().await;
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut sidecar = Sidecar::spawn(&location)
        .await
        .expect("the sidecar starts from the venv");
    let hello = sidecar.hello.clone().unwrap();
    assert_eq!(
        hello.extra.get("protocol").and_then(|v| v.as_u64()),
        Some(1)
    );
    let target = Target {
        host: "127.0.0.1".into(),
        port,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let auth = Auth {
        username: "reader".into(),
        password: "correct-horse-fixture".into(),
        enable: None,
        private_key: None,
    };
    let run = collect_device(
        &mut sidecar,
        &catalogs,
        &target,
        &auth,
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    let events = sidecar.drain_events();
    assert_eq!(
        run.failure,
        None,
        "log: {:?}\nevents: {:?}",
        run.log,
        events
            .iter()
            .map(|e| format!("{:?}", e.extra))
            .collect::<Vec<_>>()
    );
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert_eq!(run.identified_by.as_deref(), Some("show version"));
    assert!(run.prompt.contains("SW1#"), "{:?}", run.prompt);
    assert_eq!(run.role.as_deref(), Some("switch"));
    assert!(run.caps.contains(&"ospf".to_string()), "{:?}", run.caps);
    let by = |cmd: &str| {
        run.results
            .iter()
            .find(|r| r.step.cmd == cmd)
            .unwrap_or_else(|| {
                panic!(
                    "{cmd} not run: {:?}",
                    run.results.iter().map(|r| &r.step.cmd).collect::<Vec<_>>()
                )
            })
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
    let unsupported = run
        .results
        .iter()
        .filter(|r| r.outcome.status == "unsupported")
        .count();
    assert!(
        unsupported > 0,
        "the fake refuses most commands, and that is recorded, not fatal"
    );
    // First contact reported the key; the same key remembered is accepted.
    assert!(run.host_key_first_seen);
    let presented = run.host_key.clone().expect("the key the switch presented");
    assert!(
        presented.starts_with("SHA256:") && presented.len() > 40,
        "{presented}"
    );
    let remembered = Target {
        known_host_key: Some(presented.clone()),
        ..target.clone()
    };
    let again = collect_device(
        &mut sidecar,
        &catalogs,
        &remembered,
        &auth,
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(again.failure, None, "{:?}", again.log);
    assert!(!again.host_key_first_seen);
    assert_eq!(again.host_key.as_deref(), Some(presented.as_str()));
    // A different remembered key: refused before any password is offered.
    let offered_before = tap.offered();
    let impostor = Target {
        known_host_key: Some("SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into()),
        ..target.clone()
    };
    let refused = collect_device(
        &mut sidecar,
        &catalogs,
        &impostor,
        &auth,
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(
        refused.failure.as_deref(),
        Some("host_key"),
        "{:?}",
        refused.log
    );
    assert!(
        refused
            .log
            .iter()
            .any(|l| l.contains("not the one Corelens remembered") && l.contains(&presented)),
        "{:?}",
        refused.log
    );
    assert_eq!(
        tap.offered(),
        offered_before,
        "a password was offered to a host with the wrong key"
    );
    let wrong = Auth {
        username: "reader".into(),
        password: "wrong-password-fixture".into(),
        enable: None,
        private_key: None,
    };
    let run2 = collect_device(
        &mut sidecar,
        &catalogs,
        &target,
        &wrong,
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run2.failure.as_deref(), Some("auth"), "{:?}", run2.log);
    sidecar.quit().await;
}

/// A live check through the real sidecar — the IOS catalog's
/// `live_path` commands filled from a hop, sent under the same guard, the
/// replies kept; a command that needs a value the hop lacks is skipped with
/// the reason, never sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_check_asks_the_device_about_one_destination() {
    let Some(location) = dev_sidecar() else {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    };
    let port = start_switch().await;
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let ios = catalogs.iter().find(|c| c.os == "cisco_ios").unwrap();
    let mut sidecar = Sidecar::spawn(&location)
        .await
        .expect("the sidecar starts from the venv");
    let target = Target {
        host: "127.0.0.1".into(),
        port,
        os_hint: Some("cisco_ios".into()),
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let auth = Auth {
        username: "reader".into(),
        password: "correct-horse-fixture".into(),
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
        &mut sidecar,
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
    let mac = by("show mac address-table address {mac}");
    assert_eq!(mac.status, "skipped");
    assert!(mac.reason.as_deref().unwrap_or("").contains("{mac}"));
    assert_eq!(by("traceroute {dst} source {src}").status, "skipped");
    // A command the device refuses is recorded as such, not fatal.
    assert_eq!(by("show ip arp 198.51.100.2").status, "unsupported");
    assert!(run
        .answers
        .iter()
        .filter(|a| a.status == "skipped")
        .all(|a| a.reason.is_some()));
    assert!(run.host_key_first_seen && run.host_key.is_some());
    sidecar.quit().await;
}

/// A command the switch says nothing to for longer than the login wait is
/// read whole, by either engine: its own timeout is what bounds it, and the
/// session is still in step for the command after it. Both engines ask the
/// switch for the same terminal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_silent_for_longer_than_the_login_wait_is_read_by_either_engine() {
    use corelens_collect::rust_session::RustStart;
    use corelens_collect::session::{guarded_run, CollectorSession, StartSession};

    async fn slow<S: CollectorSession>(conn: &mut S, engine: &str) -> (String, u32, u32) {
        let (port, tap) = start_tapped().await;
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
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
            password: "correct-horse-fixture".into(),
            enable: None,
            private_key: None,
        };
        // A login wait half as long as the command stays silent.
        let login_ms = (SLOW_FOR.as_millis() / 2) as u64;
        let opened = conn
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
        assert_eq!(opened.status, "ok", "{engine}: {:?}", opened.error);
        let answered = guarded_run(conn, "s", SLOW_COMMAND, "none", &[], 30_000)
            .await
            .unwrap();
        assert_eq!(answered.status, "ok", "{engine}: {:?}", answered.error);
        assert!(
            answered.raw.contains("System Temperature State: GREEN"),
            "{engine}: {:?}",
            answered.raw
        );
        let next = guarded_run(conn, "s", "show ip arp", "none", &[], 10_000)
            .await
            .unwrap();
        assert_eq!(next.status, "ok", "{engine}: {:?}", next.error);
        assert!(
            next.raw.contains("0000.0000.0010"),
            "{engine}: {:?}",
            next.raw
        );
        let _ = conn.close("s").await;
        let terminals = tap.terminals();
        assert_eq!(terminals.len(), 1, "{engine}: {terminals:?}");
        terminals[0].clone()
    }

    let mut rust = RustStart::new(repo().join("resources/templates/ntc"))
        .start()
        .await
        .expect("the Rust engine starts");
    let rust_terminal = slow(&mut rust, "rust").await;
    rust.quit().await;
    let Some(location) = dev_sidecar() else {
        eprintln!("the sidecar's half skipped: no development sidecar");
        return;
    };
    let mut sidecar = Sidecar::spawn(&location)
        .await
        .expect("the sidecar starts from the venv");
    let sidecar_terminal = slow(&mut sidecar, "sidecar").await;
    sidecar.quit().await;
    assert_eq!(sidecar_terminal, rust_terminal);
}
