//! The Rust session engine reaching simulated devices the two other ways a
//! collection may: through a chain of devices, each one's own `ssh` to the
//! next, and over telnet to a device that offers nothing else. With the
//! host-key rule for both: a key other than the one remembered sends
//! nothing, and is never followed by telnet; and telnet is used only where
//! the run allows it for the device.

use std::path::PathBuf;
use std::time::Duration;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{
    collect_device, hop_command, hop_command_on, DeviceRun, Quiet, RunOptions, Target, Transport,
    ViaHop,
};
use corelens_collect::rust_session::{RustSession, RustStart};
use corelens_collect::session::{Auth, CollectorSession, StartSession};
use corelens_sim::{Network, Reach, Simulator};
use serde_json::Value;

const WRONG_KEY: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalogs() -> Vec<Catalog> {
    load_dir(&repo().join("resources/catalog")).unwrap()
}

async fn engine() -> RustSession {
    RustStart::new(repo().join("resources/templates/ntc"))
        .start()
        .await
        .expect("the Rust engine starts")
}

/// The campus network, with `name` reached as `reach` says.
fn campus(changes: &[(&str, Reach)]) -> Network {
    let mut net =
        Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/campus")).unwrap();
    for (name, reach) in changes {
        net.devices
            .iter_mut()
            .find(|d| d.spec.name == *name)
            .unwrap()
            .spec
            .transport = *reach;
    }
    net
}

fn address(net: &Network, name: &str) -> String {
    net.devices
        .iter()
        .find(|d| d.spec.name == name)
        .unwrap()
        .spec
        .address
        .clone()
}

fn auth(net: &Network) -> Auth {
    let l = &net.spec.login;
    Auth {
        username: l.username.clone(),
        password: l.password.clone(),
        enable: l.enable.clone(),
        private_key: None,
    }
}

/// CORE-1, then DIST-1, then the target: each hop spelled for IOS.
fn chain(net: &Network, port: u16, target: &str, first_key: Option<String>) -> Vec<ViaHop> {
    let user = net.spec.login.username.clone();
    let (core, dist) = (address(net, "CORE-1"), address(net, "DIST-1"));
    vec![
        ViaHop {
            host: core,
            port,
            known_host_key: first_key,
            hop_command: hop_command("cisco_ios", &user, &dist).unwrap(),
            jump_login: None,
        },
        ViaHop {
            host: dist,
            port,
            known_host_key: None,
            hop_command: hop_command("cisco_ios", &user, target).unwrap(),
            jump_login: None,
        },
    ]
}

/// Per step: command, outcome and rows.
fn rows(run: &DeviceRun) -> Vec<(String, String, Vec<Value>)> {
    run.results
        .iter()
        .map(|r| {
            (
                r.step.cmd.clone(),
                r.outcome.status.clone(),
                r.outcome.rows.clone(),
            )
        })
        .collect()
}

/// ACC-1 reached through CORE-1 and DIST-1 is ACC-1: recognised, its prompt,
/// every command asked of it and not of the devices passed through, and
/// the rows a direct session gives. The first device's key is reported for
/// remembering; the far device's is not the session's to report.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chain_of_hops_reaches_the_far_device_as_it_is() {
    let net = campus(&[]);
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let catalogs = catalogs();
    let acc = address(&net, "ACC-1");
    let mut rust = engine().await;

    let direct = Target {
        host: acc.clone(),
        port: sim.port(),
        ..Default::default()
    };
    let straight = collect_device(
        &mut rust,
        &catalogs,
        &direct,
        &auth(&net),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(straight.failure, None, "{:?}", straight.log);
    let asked_before = sim.asked().len();

    let through = Target {
        via: chain(&net, sim.port(), &acc, None),
        ..direct.clone()
    };
    let run = collect_device(
        &mut rust,
        &catalogs,
        &through,
        &auth(&net),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(
        run.reached_via,
        [address(&net, "CORE-1"), address(&net, "DIST-1")],
        "{:?}",
        run.log
    );
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert!(run.prompt.contains("ACC-1#"), "{:?}", run.prompt);
    assert_eq!(
        run.host_key, None,
        "the far device's key is not the session's to remember"
    );
    assert_eq!(
        rows(&run),
        rows(&straight),
        "through the chain, the rows a direct session gives"
    );

    // On the devices passed through, only the hop itself was typed.
    let asked = sim.asked()[asked_before..].to_vec();
    for a in &asked {
        if a.device != "ACC-1" {
            assert!(
                a.command.starts_with("ssh -l "),
                "{} was asked {:?}",
                a.device,
                a.command
            );
        }
    }
    assert!(asked
        .iter()
        .any(|a| a.device == "ACC-1" && a.command == "show version"));
    assert!(asked
        .iter()
        .any(|a| a.device == "CORE-1"
            && a.command == format!("ssh -l sim {}", address(&net, "DIST-1"))));

    // The open reply carries the first device's key, first seen.
    let ios = catalogs.iter().find(|c| c.os == "cisco_ios").unwrap();
    let spec = serde_json::to_value(&ios.session).unwrap();
    let opened = rust
        .open(
            "s",
            &acc,
            sim.port(),
            "cisco_ios",
            &auth(&net),
            &spec,
            5000,
            5000,
            None,
            "ssh",
            &through.via,
        )
        .await
        .unwrap();
    assert_eq!(opened.status, "ok", "{:?}", opened.error);
    assert_eq!(
        opened.extra["via"],
        serde_json::json!([address(&net, "CORE-1"), address(&net, "DIST-1")])
    );
    assert!(
        opened.extra["via_host_key"]
            .as_str()
            .is_some_and(|k| k.starts_with("SHA256:")),
        "{:?}",
        opened.extra
    );
    assert_eq!(opened.extra["via_host_key_first_seen"], true);
    assert_eq!(opened.extra["host_key"], Value::Null);
    let _ = rust.close("s").await;

    // A hop the far device refuses is `auth`, and says through which device.
    let wrong = Auth {
        password: "wrong-password-fixture".into(),
        ..auth(&net)
    };
    let refused = rust
        .open(
            "r",
            &acc,
            sim.port(),
            "cisco_ios",
            &wrong,
            &spec,
            5000,
            5000,
            None,
            "ssh",
            &[chain(&net, sim.port(), &acc, None).remove(1)],
        )
        .await
        .unwrap();
    // DIST-1 itself refuses the wrong password first: that is the SSH login, `auth` too.
    assert_eq!(refused.status, "auth", "{:?}", refused.error);
    rust.quit().await;
}

/// A run pointed at a port for every device types it at each hop, and the
/// engine takes the command for what it is. Where a device's client is not
/// known to take a port the hop names none, and the log says to what port
/// it went instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hop_goes_to_the_runs_port_or_says_it_did_not() {
    let net = campus(&[]);
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let catalogs = catalogs();
    let (dist, acc) = (address(&net, "DIST-1"), address(&net, "ACC-1"));
    let mut rust = engine().await;
    let collected = |os: &str| {
        let mut via = chain(&net, sim.port(), &acc, None);
        for (link, next) in via.iter_mut().zip([&dist, &acc]) {
            link.hop_command = hop_command_on(os, "sim", next, sim.port()).unwrap();
        }
        Target {
            host: acc.clone(),
            port: sim.port(),
            via,
            ..Default::default()
        }
    };
    for (os, typed, said) in [
        ("cisco_ios", format!("ssh -l sim -p {} ", sim.port()), 0),
        ("cisco_nxos", "ssh -l sim ".to_string(), 2),
    ] {
        let before = sim.asked().len();
        let run = collect_device(
            &mut rust,
            &catalogs,
            &collected(os),
            &auth(&net),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        assert_eq!(run.failure, None, "{os}: {:?}", run.log);
        assert!(run.prompt.contains("ACC-1#"), "{os}: {:?}", run.prompt);
        let asked = sim.asked()[before..].to_vec();
        for (on, next) in [("CORE-1", &dist), ("DIST-1", &acc)] {
            assert!(
                asked
                    .iter()
                    .any(|a| a.device == on && a.command == format!("{typed}{next}")),
                "{os}: {on} was asked {:?}",
                asked.iter().filter(|a| a.device == on).collect::<Vec<_>>()
            );
        }
        let notes: Vec<&String> = run
            .log
            .iter()
            .filter(|l| l.contains("named no port") && l.contains(&sim.port().to_string()))
            .collect();
        assert_eq!(notes.len(), said, "{os}: {:?}", run.log);
        let went = if said == 0 { sim.port() } else { 22 };
        assert_eq!(run.login_went_to(), Some(went), "{os}");
    }
    rust.quit().await;
}

/// The key a device shows when it is hopped to is kept with the others, and
/// another one shown in a later run ends the hop before its password, with
/// no login straight from here after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hop_is_held_to_the_key_met_before() {
    use corelens_discover::hostkeys::HostKeyStore;
    use std::sync::{Arc, Mutex};
    const SHOWN: &str = "SHA256:FIXTUREfixtureONE";
    let mut net = campus(&[]);
    let acc = address(&net, "ACC-1");
    for d in net.devices.iter_mut().filter(|d| d.spec.address == acc) {
        d.spec.hop_key = Some(SHOWN.into());
    }
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let catalogs = catalogs();
    let target = Target {
        host: acc.clone(),
        port: sim.port(),
        via: chain(&net, sim.port(), &acc, None),
        ..Default::default()
    };
    let run_with = |kept: Arc<Mutex<HostKeyStore>>| {
        let (catalogs, target, auth) = (&catalogs, &target, auth(&net));
        async move {
            // An engine of its own each time, as each run has.
            let mut rust = RustStart::new(repo().join("resources/templates/ntc"))
                .with_host_keys(kept)
                .start()
                .await
                .unwrap();
            let options = RunOptions::default();
            let run = collect_device(&mut rust, catalogs, target, &auth, &options, &Quiet).await;
            rust.quit().await;
            run
        }
    };

    let kept = Arc::new(Mutex::new(HostKeyStore::new()));
    let run = run_with(Arc::clone(&kept)).await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    let met: Vec<(String, String)> = kept
        .lock()
        .unwrap()
        .entries()
        .map(|(name, key)| (name.to_string(), key.to_string()))
        .collect();
    assert!(
        matches!(met.as_slice(), [(name, key)] if name.starts_with(&format!("{acc} via ")) && key == SHOWN),
        "{met:?}"
    );
    // The same key again is the same device.
    let run = run_with(kept).await;
    assert_eq!(run.failure, None, "{:?}", run.log);

    // Remembered with another key, it is not the device it was.
    let before = sim.asked().len();
    let other = met
        .into_iter()
        .map(|(name, _)| (name, "SHA256:FIXTUREfixtureTWO".to_string()));
    let run = run_with(Arc::new(Mutex::new(HostKeyStore::from_pairs(other)))).await;
    assert_eq!(run.failure.as_deref(), Some("host_key"), "{:?}", run.log);
    assert!(
        !sim.asked()[before..].iter().any(|a| a.device == "ACC-1"),
        "nothing was typed on it"
    );
}

/// The first device answers on a forwarded port and the ones behind it on
/// 22: each hop that finds nothing on the run's port goes to 22, and the
/// device's log says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hop_that_finds_nothing_on_the_runs_port_goes_to_22() {
    let mut net = campus(&[]);
    let core = address(&net, "CORE-1");
    for d in net.devices.iter_mut().filter(|d| d.spec.address != core) {
        d.spec.hop_port = Some(22);
    }
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let catalogs = catalogs();
    let (dist, acc) = (address(&net, "DIST-1"), address(&net, "ACC-1"));
    let mut rust = engine().await;
    let mut via = chain(&net, sim.port(), &acc, None);
    for (link, next) in via.iter_mut().zip([&dist, &acc]) {
        link.hop_command = hop_command_on("cisco_ios", "sim", next, sim.port()).unwrap();
    }
    let run = collect_device(
        &mut rust,
        &catalogs,
        &Target {
            host: acc.clone(),
            port: sim.port(),
            via,
            ..Default::default()
        },
        &auth(&net),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(run.prompt.contains("ACC-1#"), "{:?}", run.prompt);
    for (from, next) in [(&core, &dist), (&dist, &acc)] {
        let said = format!(
            "nothing answered the hop from {from} to {next} on this run's port {}, so it went to port 22",
            sim.port()
        );
        assert_eq!(
            run.log.iter().filter(|l| **l == said).count(),
            1,
            "{said}: {:?}",
            run.log
        );
    }
    assert_eq!(run.login_went_to(), Some(22));
    rust.quit().await;
}

/// Where the hop does not land on either port the device is dialled from
/// here, on the run's port, and that is where its login is said to go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hop_that_does_not_land_leaves_the_login_on_the_runs_port() {
    let mut net = campus(&[]);
    let acc = address(&net, "ACC-1");
    for d in net.devices.iter_mut().filter(|d| d.spec.address == acc) {
        d.spec.hop_port = Some(1);
    }
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut rust = engine().await;
    let target = Target {
        host: acc.clone(),
        port: sim.port(),
        via: chain(&net, sim.port(), &acc, None),
        ..Default::default()
    };
    assert_eq!(target.first_login_port(), 22, "the hop names no port");
    let run = collect_device(
        &mut rust,
        &catalogs(),
        &target,
        &auth(&net),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.reached_via, Vec::<String>::new());
    assert_eq!(run.login_went_to(), Some(sim.port()), "{:?}", run.log);
    rust.quit().await;
}

/// The first device of a chain presenting a key other than the one
/// remembered: `host_key`, nothing offered to it and nothing typed; and in a
/// run that allows telnet when SSH does not answer, the device is then
/// reached directly over SSH, never by telnet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_key_on_the_way_sends_nothing_and_is_never_followed_by_telnet() {
    let net = campus(&[("ACC-2", Reach::Both)]);
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let catalogs = catalogs();
    let ios = catalogs.iter().find(|c| c.os == "cisco_ios").unwrap();
    let spec = serde_json::to_value(&ios.session).unwrap();
    let acc = address(&net, "ACC-2");
    let mut rust = engine().await;

    let via = chain(&net, sim.port(), &acc, Some(WRONG_KEY.into()));
    let refused = rust
        .open(
            "k",
            &acc,
            sim.port(),
            "cisco_ios",
            &auth(&net),
            &spec,
            5000,
            5000,
            None,
            "ssh",
            &via,
        )
        .await
        .unwrap();
    assert_eq!(refused.status, "host_key", "{:?}", refused.error);
    assert!(
        refused
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("Nothing was sent"),
        "{:?}",
        refused.error
    );
    assert!(
        sim.ssh_logins().is_empty(),
        "a password was offered: {:?}",
        sim.ssh_logins()
    );
    assert!(
        sim.asked().is_empty(),
        "something was typed: {:?}",
        sim.asked()
    );

    let target = Target {
        host: acc.clone(),
        port: sim.port(),
        transport: Transport::SshThenTelnet,
        via,
        ..Default::default()
    };
    let run = collect_device(
        &mut rust,
        &catalogs,
        &target,
        &auth(&net),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(
        run.reached_via.is_empty(),
        "reached directly: {:?}",
        run.log
    );
    assert!(
        run.log.iter().any(|l| l.contains("the hop did not land")),
        "{:?}",
        run.log
    );
    assert!(
        !sim.ssh_logins().iter().any(|d| d == "CORE-1"),
        "the device with the changed key was offered a password"
    );
    assert!(
        sim.telnet_logins().is_empty(),
        "telnet followed a changed key: {:?}",
        sim.telnet_logins()
    );

    // The far device's own key changed: `host_key` straight away, over SSH
    // alone and where telnet would follow SSH that did not answer.
    for transport in [Transport::Ssh, Transport::SshThenTelnet] {
        let impostor = Target {
            host: acc.clone(),
            port: sim.port(),
            transport,
            known_host_key: Some(WRONG_KEY.into()),
            ..Default::default()
        };
        let offered = sim.ssh_logins().len();
        let run = collect_device(
            &mut rust,
            &catalogs,
            &impostor,
            &auth(&net),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        assert_eq!(
            run.failure.as_deref(),
            Some("host_key"),
            "{transport:?}: {:?}",
            run.log
        );
        assert_eq!(
            sim.ssh_logins().len(),
            offered,
            "{transport:?}: a password was offered"
        );
        assert!(
            sim.telnet_logins().is_empty(),
            "{transport:?}: telnet was tried: {:?}",
            sim.telnet_logins()
        );
    }
    rust.quit().await;
}

/// A switch that answers only telnet. Over telnet (allowed for it) it is
/// collected as over SSH. SSH alone never reaches it and never sends it a
/// login over telnet; SSH then telnet reaches it by telnet once SSH did not
/// answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_telnet_only_switch_is_reached_by_telnet_only_where_allowed() {
    let net = campus(&[("ACC-3", Reach::Telnet)]);
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let catalogs = catalogs();
    let acc = address(&net, "ACC-3");
    let mut rust = engine().await;
    let target = |transport| Target {
        host: acc.clone(),
        port: sim.port(),
        transport,
        ..Default::default()
    };

    let ssh_only = collect_device(
        &mut rust,
        &catalogs,
        &target(Transport::Ssh),
        &auth(&net),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert!(ssh_only.failure.is_some(), "{:?}", ssh_only.log);
    assert_ne!(ssh_only.failure.as_deref(), Some("host_key"));
    assert!(
        !sim.telnet_logins()
            .iter()
            .any(|l| l.user.is_some() || l.password_given),
        "a login went over telnet though the run did not allow it: {:?}",
        sim.telnet_logins()
    );

    let telnet = collect_device(
        &mut rust,
        &catalogs,
        &target(Transport::Telnet),
        &auth(&net),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(telnet.failure, None, "{:?}", telnet.log);
    assert_eq!(telnet.os.as_deref(), Some("cisco_ios"));
    assert!(telnet.prompt.contains("ACC-3#"), "{:?}", telnet.prompt);
    assert_eq!(telnet.host_key, None, "telnet has no host key");
    assert!(
        telnet.log.iter().any(|l| l.contains("over telnet")),
        "{:?}",
        telnet.log
    );
    let version = telnet
        .results
        .iter()
        .find(|r| r.step.cmd == "show version")
        .expect("show version ran");
    assert_eq!(version.outcome.status, "ok");
    assert_eq!(version.outcome.rows[0]["hostname"], "ACC-3");
    assert!(sim
        .telnet_logins()
        .iter()
        .any(|l| l.device == "ACC-3" && l.accepted));
    assert!(sim.ssh_logins().iter().all(|d| d != "ACC-3"));

    // The same device's rows over SSH, where it answers SSH, are the same.
    let both = campus(&[("ACC-3", Reach::Both)]);
    let sim2 = Simulator::start(&both, None, 0).await.unwrap();
    let by_ssh = collect_device(
        &mut rust,
        &catalogs,
        &Target {
            host: acc.clone(),
            port: sim2.port(),
            ..Default::default()
        },
        &auth(&both),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(by_ssh.failure, None, "{:?}", by_ssh.log);
    assert_eq!(rows(&telnet), rows(&by_ssh));

    let before = sim.telnet_logins().iter().filter(|l| l.accepted).count();
    let then = collect_device(
        &mut rust,
        &catalogs,
        &target(Transport::SshThenTelnet),
        &auth(&net),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(then.failure, None, "{:?}", then.log);
    assert!(
        then.log.iter().any(|l| l.contains("trying telnet")),
        "{:?}",
        then.log
    );
    assert!(sim.telnet_logins().iter().filter(|l| l.accepted).count() > before);

    // A wrong password over telnet is `auth`, and is not tried again.
    let wrong = Auth {
        password: "wrong-password-fixture".into(),
        ..auth(&net)
    };
    let refused = collect_device(
        &mut rust,
        &catalogs,
        &target(Transport::Telnet),
        &wrong,
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(
        refused.failure.as_deref(),
        Some("auth"),
        "{:?}",
        refused.log
    );
    rust.quit().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
}
