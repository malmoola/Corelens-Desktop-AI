//! The simulated platforms built from vendor documentation (see each
//! module under `src/platform/`), collected as a collection collects them:
//! each device recognised as its own catalog's OS, every catalog command
//! read back whole from the reply the device holds, through the Rust
//! session engine. These are simulator results: they say the engine reads
//! the documented behaviour, not that it has met a device.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::rust_session::RustStart;
use corelens_collect::session::{Auth, CollectorSession, StartSession};
use corelens_sim::network::Device;
use corelens_sim::{Network, Platform, Simulator};

/// Each platform built from documentation, the catalog it is collected
/// with, and the simulated network that carries it.
const DOCUMENTED: &[(Platform, &str, &str)] = &[
    (
        Platform::MikrotikRouteros,
        "mikrotik_routeros",
        "edge-and-rack",
    ),
    (Platform::UbiquitiEdgeos, "ubiquiti_edgeos", "edge-and-rack"),
    (Platform::Vyos, "vyos", "edge-and-rack"),
    (Platform::Cumulus, "cumulus", "edge-and-rack"),
    (Platform::CumulusNvue, "cumulus_nvue", "edge-and-rack"),
    (Platform::Sonic, "sonic", "edge-and-rack"),
];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates() -> PathBuf {
    repo().join("resources/templates/ntc")
}

fn options() -> RunOptions {
    RunOptions {
        engine: Some(std::sync::Arc::new(corelens_catalog::textfsm::Engine::new(
            templates(),
        ))),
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

fn auth_of(d: &Device) -> Auth {
    Auth {
        username: d.login.username.clone(),
        password: d.login.password.clone(),
        enable: d.login.enable.clone(),
        private_key: None,
    }
}

async fn collect_all<S: CollectorSession>(
    mut engine: S,
    catalogs: &[Catalog],
    net: &Network,
    hint: Option<&str>,
) -> (BTreeMap<String, DeviceRun>, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let mut runs = BTreeMap::new();
    for d in &net.devices {
        let target = Target {
            host: d.spec.address.clone(),
            port: sim.port(),
            os_hint: hint.map(str::to_string),
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        };
        runs.insert(
            d.spec.name.clone(),
            collect_device(
                &mut engine,
                catalogs,
                &target,
                &auth_of(d),
                &options(),
                &Quiet,
            )
            .await,
        );
    }
    engine.quit().await;
    (runs, sim)
}

/// A reply's lines as a session hands them over.
fn normalised(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .to_string()
}

/// Every device of every documented platform, its pager on: recognised as
/// its catalog's OS, every catalog command without a placeholder planned
/// and read back whole from the device's reply, never the platform's
/// refusal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_documented_platform_is_recognised_and_every_catalog_command_read_whole() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let rust = RustStart::new(templates());
    for (platform, os, name) in DOCUMENTED {
        let net = network(name).paging_on();
        let mine: Vec<&Device> = net
            .devices
            .iter()
            .filter(|d| d.spec.platform == *platform)
            .collect();
        assert!(!mine.is_empty(), "{name}: no {platform:?} device");
        let catalog = catalogs.iter().find(|c| c.os == *os).unwrap();
        let (by_rust, _) = collect_all(rust.start().await.unwrap(), &catalogs, &net, None).await;
        for d in &mine {
            let run = &by_rust[&d.spec.name];
            let who = format!("{name}/{} ({platform:?})", d.spec.name);
            assert_eq!(run.failure, None, "{who}: {:?}", run.log);
            assert_eq!(
                run.os.as_deref(),
                Some(*os),
                "{who}: recognised as another OS: {:?}",
                run.log
            );
            for c in catalog.commands.iter().filter(|c| !c.cmd.contains('{')) {
                let sent = corelens_catalog::plan::send_as(catalog, c.ssh_parser(), c.cmd.clone());
                let reply = d.reply_to(&sent).unwrap_or_else(|| {
                    panic!("{who}: no reply to `{sent}`: the network does not exercise it")
                });
                let r = run
                    .results
                    .iter()
                    .find(|r| r.step.cmd == sent)
                    .unwrap_or_else(|| panic!("{who}: `{sent}` was not planned"));
                assert_eq!(
                    r.outcome.status, "ok",
                    "{who}: `{sent}`: {:?}",
                    r.outcome.error
                );
                assert_eq!(
                    normalised(&r.outcome.raw),
                    normalised(reply),
                    "{who}: `{sent}` was not read back whole"
                );
                assert_ne!(
                    normalised(&r.outcome.raw),
                    normalised(&platform.unknown(&sent)),
                    "{who}: `{sent}` was refused"
                );
            }
            assert!(
                run.results.iter().any(|r| !r.outcome.rows.is_empty()),
                "{who}: no rows"
            );
        }
    }
}

/// RouterOS's console takes its terminal size on the user name
/// (`+cet511w4098h`, which the catalog's session adds): 4098 rows, so a
/// session pages nothing even where the console would page every four
/// lines. The session logs in with the options and reads every command
/// whole; no reply stops at the pager.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn routeros_login_options_keep_its_pager_away() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut net = network("edge-and-rack");
    net.devices
        .retain(|d| d.spec.platform == Platform::MikrotikRouteros);
    for d in &mut net.devices {
        d.spec.page_lines = Some(4);
    }
    assert!(!net.devices.is_empty(), "no RouterOS device");
    let (runs, sim) = collect_all(
        RustStart::new(templates()).start().await.unwrap(),
        &catalogs,
        &net,
        Some("mikrotik_routeros"),
    )
    .await;
    assert!(
        sim.paged().is_empty(),
        "replies stopped at the pager: {:?}",
        sim.paged()
    );
    for (name, run) in &runs {
        assert_eq!(run.failure, None, "{name}: {:?}", run.log);
        assert!(
            run.results.iter().all(|r| r.outcome.status == "ok"),
            "{name}: {:?}",
            run.results
                .iter()
                .map(|r| (&r.step.cmd, &r.outcome.status))
                .collect::<Vec<_>>()
        );
        assert!(
            run.prompt.starts_with("[sim@"),
            "{name}: the prompt's user carries the login options: {}",
            run.prompt
        );
    }
}
