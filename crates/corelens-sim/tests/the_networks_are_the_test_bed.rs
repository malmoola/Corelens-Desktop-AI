//! The simulated networks under `networks/` are the test bed for
//! everything after them: each must load, each scenario must name devices
//! and evidence that exist, the evidence a scenario cites must actually show
//! its fault, and the engines must map the healthy networks whole.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use corelens_discover::crawl::{crawl, CrawlOptions};
use corelens_discover::filter::DiscoveryFilter;
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Secret, SshOptions};
use corelens_probe::sweep::parse_cidr;
use corelens_sim::network::slug;
use corelens_sim::{Network, Simulator};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn networks() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("network.yaml").is_file())
        .collect();
    out.sort();
    out
}

fn network(name: &str) -> Network {
    Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join(name),
    )
    .unwrap()
}

/// `DEVICE: command` as a scenario cites its evidence.
fn cited(evidence: &str) -> (&str, &str) {
    let (device, command) = evidence
        .split_once(':')
        .unwrap_or_else(|| panic!("evidence `{evidence}` is not `DEVICE: command`"));
    (device.trim(), command.trim())
}

#[test]
fn every_network_and_every_scenario_loads_and_names_what_exists() {
    let all = networks();
    assert!(all.len() >= 2, "networks found: {all:?}");
    for path in all {
        let net = Network::load(&path).unwrap_or_else(|e| panic!("{e}"));
        assert!(!net.devices.is_empty(), "{}: no devices", net.spec.name);
        for d in &net.devices {
            assert!(
                d.replies
                    .contains_key(&slug(identify_probe(d.spec.platform))),
                "{}/{}: no reply to the command that identifies it",
                net.spec.name,
                d.spec.name
            );
        }
        let scenarios = net.scenarios().unwrap_or_else(|e| panic!("{e}"));
        for s in &scenarios {
            assert!(
                !s.expect.devices.is_empty(),
                "{}/{}: names no device",
                net.spec.name,
                s.name
            );
            assert!(!s.symptom.trim().is_empty() && !s.fault.trim().is_empty());
            net.with(s)
                .unwrap_or_else(|e| panic!("{}/{}: {e}", net.spec.name, s.name));
        }
    }
}

/// The command each catalog fingerprints its platform with.
fn identify_probe(platform: corelens_sim::Platform) -> &'static str {
    use corelens_sim::Platform::*;
    match platform {
        Fortios => "get system status",
        Panos => "show system info",
        Aoss => "show system",
        CiscoViptela => "show system status",
        CiscoWlcAireos => "show sysinfo",
        HpeComware => "display version",
        Fortiswitch => "get system status",
        HuaweiVrp => "display version",
        MikrotikRouteros => "/system resource print",
        Cumulus => "net show system",
        CumulusNvue => "nv show system",
        Esxi => "esxcli --formatter=json system version get",
        Linux => "ip -j link",
        Windows => "Get-NetAdapter | ConvertTo-Json",
        _ => "show version",
    }
}

#[test]
fn the_evidence_a_scenario_cites_shows_its_fault() {
    for path in networks() {
        let net = Network::load(&path).unwrap();
        for s in net.scenarios().unwrap() {
            let faulty = net.with(&s).unwrap();
            assert!(
                !s.expect.evidence.is_empty()
                    || s.overrides.iter().any(|o| o.down || o.refuse_login),
                "{}/{}: cites no evidence",
                net.spec.name,
                s.name
            );
            // Every cited command is answered; at least one reads differently
            // from the healthy network (the rest may be the context a right
            // answer cites beside it, such as the ARP entry a duplicate address
            // log contradicts).
            let mut changed = 0;
            for e in &s.expect.evidence {
                let (device, command) = cited(e);
                let healthy = net
                    .device(device)
                    .unwrap_or_else(|| panic!("{}/{}: no device {device}", net.spec.name, s.name));
                let after = faulty.device(device).unwrap();
                let key = slug(command.split(" | ").next().unwrap_or(command));
                let now = after.replies.get(&key).unwrap_or_else(|| {
                    panic!(
                        "{}/{}: {device} has no reply to `{command}`",
                        net.spec.name, s.name
                    )
                });
                if healthy.replies.get(&key) != Some(now) {
                    changed += 1;
                }
            }
            assert!(
                changed > 0 || s.expect.evidence.is_empty(),
                "{}/{}: none of the cited evidence reads differently from the healthy network",
                net.spec.name,
                s.name
            );
        }
    }
}

fn login() -> Credentials {
    Credentials {
        username: "sim".into(),
        password: Secret::new("not-a-real-password"),
        enable_password: Some(Secret::new("not-a-real-enable")),
    }
}

fn crawl_options(port: u16, range: &str) -> CrawlOptions {
    CrawlOptions {
        filter: DiscoveryFilter {
            subnets: vec![parse_cidr(range).unwrap()],
            ..Default::default()
        },
        ssh: SshOptions {
            port,
            connect_timeout: Duration::from_secs(5),
            auth_timeout: Duration::from_secs(10),
            command_timeout: Duration::from_secs(20),
            ..SshOptions::default()
        },
        ..Default::default()
    }
}

async fn crawled(name: &str, seed: &str, range: &str) -> (Vec<String>, Vec<String>, Simulator) {
    let net = network(name);
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let (tx, mut rx) = mpsc::channel(4096);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let result = crawl(
        seed,
        login(),
        crawl_options(sim.port(), range),
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        tx,
        CancellationToken::new(),
    )
    .await;
    drain.abort();
    let mut names: Vec<String> = result.devices.iter().map(|d| d.hostname.clone()).collect();
    names.sort();
    let failures = result.failures.iter().map(|f| format!("{f:?}")).collect();
    (names, failures, sim)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_crawl_maps_the_whole_campus_from_one_core() {
    let (names, failures, sim) = crawled("campus", "127.31.1.1", "127.31.1.0/24").await;
    assert_eq!(
        names,
        vec!["ACC-1", "ACC-2", "ACC-3", "CORE-1", "CORE-2", "DIST-1", "DIST-2"],
        "failures: {failures:?}"
    );
    assert!(failures.is_empty(), "{failures:?}");
    let asked = sim.asked();
    assert!(
        asked
            .iter()
            .all(|a| a.device != "CORE-1" || a.command != "configure terminal"),
        "the crawl never configures"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_crawl_maps_the_whole_fabric_from_one_spine() {
    let (names, failures, _sim) = crawled("fabric", "127.32.1.1", "127.32.1.0/24").await;
    assert_eq!(
        names,
        vec!["LEAF-1", "LEAF-2", "LEAF-3", "SPINE-1", "SPINE-2"],
        "failures: {failures:?}"
    );
    assert!(failures.is_empty(), "{failures:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_crawl_reaches_the_core_from_the_palo_alto_through_its_lldp() {
    let (names, failures, _sim) = crawled("edge-paloalto", "127.35.1.1", "127.35.1.0/24").await;
    assert_eq!(
        names,
        vec!["CORE-SW", "PA-EDGE-1"],
        "failures: {failures:?}"
    );
}
