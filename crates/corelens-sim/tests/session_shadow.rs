//! Session shadowing on the simulated networks: every device collected by
//! one session engine, then its commands sent again through the other in
//! one more session, after the first has closed, and each reply compared
//! (`corelens_collect::shadow`).
//!
//! The simulated replies were written from documentation to fit the
//! catalogs, so agreement here says the two engines read the same text the
//! same way; it is not evidence about hardware.
//!
//! The comparison between the two engines needs the development sidecar
//! (`sidecar/.venv`, or `CORELENS_SIDECAR_PYTHON`): without it, it would
//! compare one engine with itself, so it is `#[ignore]`d and run by
//! `scripts/session-conformance.sh` with the conformance suite. The seeded
//! difference needs no sidecar and always runs.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::textfsm::Engine as Templates;
use corelens_catalog::{load_dir, verdict, Catalog};
use corelens_collect::collector::EngineSlot;
use corelens_collect::engine::{Choice, EngineLocation};
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target};
use corelens_collect::rust_session::wire::SessionStep;
use corelens_collect::rust_session::RustStart;
use corelens_collect::session::{CollectorSession, StartSession};
use corelens_collect::shadow::{replay, ShadowKey, ABSENT};
use corelens_collect::sidecar::{Auth, SidecarLocation};
use corelens_sim::{Network, Simulator};
use tokio_util::sync::CancellationToken;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates_dir() -> PathBuf {
    repo().join("resources/templates/ntc")
}

fn catalogs() -> Vec<Catalog> {
    load_dir(&repo().join("resources/catalog")).unwrap()
}

fn options() -> RunOptions {
    RunOptions {
        engine: Some(Arc::new(Templates::new(templates_dir()))),
        ..Default::default()
    }
}

fn network(name: &str) -> Network {
    Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join(name),
    )
    .unwrap()
}

fn target(address: &str, port: u16) -> Target {
    Target {
        host: address.into(),
        port,
        os_hint: None,
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    }
}

fn auth_of(d: &corelens_sim::network::Device) -> Auth {
    Auth {
        username: d.login.username.clone(),
        password: d.login.password.clone(),
        enable: d.login.enable.clone(),
        private_key: None,
    }
}

/// The development sidecar, which the comparison cannot do without.
fn sidecar() -> SidecarLocation {
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo().join("sidecar"));
        return SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates_dir(),
        };
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    assert!(venv.exists(), "a session shadow compares against the Python sidecar: create sidecar/.venv (sidecar/README.md) or set CORELENS_SIDECAR_PYTHON");
    SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates_dir(),
    }
}

/// Every line of a reply file at least `min` characters long, trimmed.
fn lines_of(path: &std::path::Path, min: usize) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| l.len() >= min)
        .map(str::to_string)
        .collect()
}

/// A device collected from the healthy campus, then repeated against the
/// same campus with one fault laid over it, which edits some of that
/// device's replies: each command whose reply changed is reported with its
/// device and the line it first differs at, each side as a keyed hash; no
/// other command is; nothing of either reply is in what is reported. A
/// device the fault leaves alone has no difference at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_seeded_difference_is_reported_with_its_command_and_device() {
    let healthy = network("campus");
    let scenario = healthy.scenario("duplex-mismatch").unwrap();
    let first = Simulator::start(&healthy, None, 0).await.unwrap();
    let second = Simulator::start(&healthy, Some(&scenario), 0)
        .await
        .unwrap();
    let catalogs = catalogs();
    let key = ShadowKey::new([9; 32]);
    let rust = RustStart::new(templates_dir());
    for (name, changed) in [("ACC-1", true), ("CORE-1", false)] {
        let device = healthy
            .devices
            .iter()
            .find(|d| d.spec.name == name)
            .unwrap();
        let auth = auth_of(device);
        let mut engine = rust.start().await.unwrap();
        let collected = collect_device(
            &mut engine,
            &catalogs,
            &target(&device.spec.address, first.port()),
            &auth,
            &options(),
            &Quiet,
        )
        .await;
        engine.quit().await;
        assert_eq!(collected.failure, None, "{name}: {:?}", collected.log);
        let mut again = rust.start().await.unwrap();
        let found = replay(
            &mut again,
            &catalogs,
            &target(&device.spec.address, second.port()),
            &auth,
            &options(),
            &collected,
            &key,
        )
        .await;
        again.quit().await;
        assert_eq!(found.failure, None, "{name}");
        assert_eq!(found.host, device.spec.address);
        let sent = collected
            .results
            .iter()
            .filter(|r| r.outcome.status != "skipped")
            .count();
        assert_eq!(
            found.compared, sent,
            "{name}: every command the first session sent was compared"
        );
        if !changed {
            assert!(
                found.mismatches.is_empty(),
                "{name}: {:?}",
                found.mismatches
            );
            continue;
        }
        // The commands the fault edits for this device, and that a collection asks.
        let edited: Vec<(&str, PathBuf)> = scenario
            .overrides
            .iter()
            .filter(|o| o.device == name)
            .filter_map(|o| Some((o.command.as_deref()?, scenario.dir.join(o.file.as_deref()?))))
            .collect();
        let asked: Vec<&str> = collected
            .results
            .iter()
            .map(|r| r.step.cmd.as_str())
            .collect();
        let expected: Vec<&str> = edited
            .iter()
            .map(|(c, _)| *c)
            .filter(|c| asked.contains(c))
            .collect();
        assert!(
            expected.contains(&"show interfaces status"),
            "the seeded command is collected: {asked:?}"
        );
        let reported: Vec<&str> = found.mismatches.iter().map(|m| m.cmd.as_str()).collect();
        let mut want = expected.clone();
        want.sort();
        let mut got = reported.clone();
        got.sort();
        assert_eq!(
            got, want,
            "{name}: exactly the edited commands are reported"
        );
        let kept = serde_json::to_string(&found).unwrap();
        for m in &found.mismatches {
            assert_eq!(m.part, "text", "{m:?}");
            assert!(m.line >= 1);
            assert_ne!(m.primary, m.shadow);
            assert!(
                [&m.primary, &m.shadow].iter().all(|h| h.as_str() == ABSENT
                    || (h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))),
                "{m:?}"
            );
            // The line it names is one the first session read, by its
            // hash, and the second side's is a line of the edited reply.
            let (_, file) = edited.iter().find(|(c, _)| *c == m.cmd).unwrap();
            let after = std::fs::read_to_string(file).unwrap();
            let read = &collected
                .results
                .iter()
                .find(|r| r.step.cmd == m.cmd)
                .unwrap()
                .outcome
                .raw;
            let lines: Vec<&str> = read.lines().collect();
            assert_eq!(
                m.primary,
                key.hash(lines[m.line as usize - 1]),
                "{}: line {}",
                m.cmd,
                m.line
            );
            assert!(
                after.lines().any(|l| key.hash(l) == m.shadow),
                "{}: the second side is a line of the edited reply",
                m.cmd
            );
        }
        for (_, file) in &edited {
            for line in lines_of(file, 8) {
                assert!(
                    !kept.contains(&line),
                    "reply text {line:?} is in the shadow: {kept}"
                );
            }
        }
    }
}

/// A simulated platform's name as the networks write it: `CiscoIos` is
/// `cisco_ios`.
fn platform_name(p: corelens_sim::platform::Platform) -> String {
    let mut out = String::new();
    for (i, c) in format!("{p:?}").chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// What the shadow found for one OS: devices shadowed, commands compared,
/// and the differences, so an OS is moved to the Rust engine on its own
/// count.
#[derive(Default)]
struct Tally {
    devices: usize,
    compared: usize,
    differences: usize,
}

/// Every simulated network, paging on, collected by one engine and
/// shadowed by the other, both ways round: no device differs anywhere;
/// every command the first session sent is sent again and compared; each
/// device is logged in to once more for it, and nothing is configured.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "session shadow: needs the development sidecar; run scripts/session-conformance.sh"]
async fn every_simulated_network_shadows_with_zero_mismatches() {
    let location = sidecar();
    let catalogs = catalogs();
    let key = ShadowKey::new([11; 32]);
    let mut differences = Vec::new();
    let mut compared = 0usize;
    // `SHADOW_OS=cisco_ios` (a comma list) shadows only those platforms'
    // devices; the whole set is the default and what the nightly job runs.
    let only: Vec<String> = std::env::var("SHADOW_OS")
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mut tally: BTreeMap<String, Tally> = BTreeMap::new();
    let mut networks: Vec<PathBuf> =
        std::fs::read_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("network.yaml").is_file())
            .collect();
    networks.sort();
    for (first, choice) in [
        ("sidecar", Choice::sidecar()),
        ("rust", Choice::every_os_rust()),
    ] {
        for path in &networks {
            let net = Network::load(path).unwrap().paging_on();
            let sim = Simulator::start(&net, None, 0).await.unwrap();
            let engines = EngineLocation::with_choice(location.clone(), choice.clone());
            let mut slot = EngineSlot::new(engines);
            let cancel = CancellationToken::new();
            let mut logins_before: BTreeMap<String, usize> = BTreeMap::new();
            for d in &net.devices {
                let platform = platform_name(d.spec.platform);
                if !only.is_empty() && !only.contains(&platform) {
                    continue;
                }
                let t = Target {
                    os_hint: d.spec.os_hint.clone(),
                    ..target(&d.spec.address, sim.port())
                };
                let auth = auth_of(d);
                let run = slot
                    .collect(&catalogs, &t, &auth, &options(), &Quiet, &cancel)
                    .await
                    .expect("not cancelled");
                let where_ = format!("{} {} (first {first})", net.spec.name, d.spec.name);
                if run.failure.is_some() {
                    // A device the simulated network leaves unreachable is
                    // not shadowed; the conformance suite compares its failure.
                    continue;
                }
                let logins = |sim: &Simulator| {
                    sim.ssh_logins()
                        .iter()
                        .filter(|n| **n == d.spec.name)
                        .count()
                };
                logins_before.insert(d.spec.name.clone(), logins(&sim));
                let found = slot
                    .shadow(&catalogs, &t, &auth, &options(), &run, &key, &cancel)
                    .await
                    .expect("not cancelled");
                assert_eq!(
                    (found.primary.as_str(), found.shadow.as_str()),
                    (
                        first,
                        if first == "sidecar" {
                            "rust"
                        } else {
                            "sidecar"
                        }
                    ),
                    "{where_}"
                );
                let before = differences.len();
                if let Some(f) = &found.failure {
                    differences.push(format!("{where_}: the second session ended: {f}"));
                }
                for m in &found.mismatches {
                    differences.push(format!(
                        "{where_}: `{}` differs ({} line {})",
                        m.cmd, m.part, m.line
                    ));
                }
                let sent = run
                    .results
                    .iter()
                    .filter(|r| {
                        r.outcome.status != "skipped"
                            && r.outcome.error.as_deref() != Some("context not entered")
                    })
                    .count();
                if found.compared != sent {
                    differences.push(format!(
                        "{where_}: {} of {sent} commands compared",
                        found.compared
                    ));
                }
                compared += found.compared;
                let os = run
                    .os
                    .clone()
                    .unwrap_or_else(|| format!("{platform} (os not read)"));
                let t = tally.entry(os).or_default();
                t.devices += 1;
                t.compared += found.compared;
                t.differences += differences.len() - before;
                assert_eq!(
                    logins(&sim),
                    logins_before[&d.spec.name] + 1,
                    "{where_}: one more login for the shadow"
                );
            }
            slot.quit().await;
            // A VDOM is entered with `config vdom` / `edit` / `end`, which
            // the session-step vocabulary passes; nothing else is typed.
            let typed: Vec<String> = sim
                .configured()
                .into_iter()
                .flat_map(|(_, lines)| lines)
                .filter(|l| !verdict(l).is_ok() && SessionStep::new(l).is_err())
                .collect();
            assert!(
                typed.is_empty(),
                "{}: configured outside the session steps: {typed:?}",
                net.spec.name
            );
        }
    }
    eprintln!("session shadow per OS (both engines first, so each device twice):");
    for (os, t) in &tally {
        eprintln!(
            "  {os}: {} devices, {} commands compared, {} differences",
            t.devices, t.compared, t.differences
        );
    }
    assert!(
        compared > if only.is_empty() { 1000 } else { 1 },
        "only {compared} commands compared"
    );
    assert!(
        differences.is_empty(),
        "{} differences:\n{}",
        differences.len(),
        differences.join("\n")
    );
}
