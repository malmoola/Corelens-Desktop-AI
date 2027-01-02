//! The simulated networks under `networks/` are the test bed for
//! everything after them: each must load, each scenario must name devices
//! and evidence that exist, the evidence a scenario cites must actually show
//! its fault, and the engines must map the healthy networks whole.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use corelens_discover::crawl::{crawl, CrawlOptions, ReachMode};
use corelens_discover::filter::DiscoveryFilter;
use corelens_discover::hostkeys::{host_id, HostKeyStore};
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
        Linux => "ip -j link",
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
    crawled_as(name, seed, range, ReachMode::default()).await
}

async fn crawled_as(
    name: &str,
    seed: &str,
    range: &str,
    reach: ReachMode,
) -> (Vec<String>, Vec<String>, Simulator) {
    crawled_net(&network(name), seed, range, reach).await
}

async fn crawled_net(
    net: &Network,
    seed: &str,
    range: &str,
    reach: ReachMode,
) -> (Vec<String>, Vec<String>, Simulator) {
    crawled_knowing(net, seed, range, reach, |_| HostKeyStore::new()).await
}

/// [`crawled_net`] with the host keys `known` has for the run's port.
async fn crawled_knowing(
    net: &Network,
    seed: &str,
    range: &str,
    reach: ReachMode,
    known: impl Fn(u16) -> HostKeyStore,
) -> (Vec<String>, Vec<String>, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let (tx, mut rx) = mpsc::channel(4096);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let result = crawl(
        seed,
        login(),
        CrawlOptions {
            reach,
            ..crawl_options(sim.port(), range)
        },
        Arc::new(std::sync::Mutex::new(known(sim.port()))),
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

/// A crawl that hops through the devices, pointed at a port for every one of
/// them: each hop goes to that port where the client it is typed on takes
/// one (IOS), and names none where it is not known to (NX-OS).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crawls_hops_go_to_the_port_it_was_pointed_at() {
    let hops = |sim: &Simulator| -> Vec<String> {
        sim.asked()
            .into_iter()
            .map(|a| a.command)
            .filter(|c| c.starts_with("ssh "))
            .collect()
    };
    let (names, failures, sim) = crawled_as(
        "campus",
        "127.31.1.1",
        "127.31.1.0/24",
        ReachMode::ThroughParent,
    )
    .await;
    assert!(names.len() > 3, "{names:?} {failures:?}");
    let named = format!("ssh -l sim -p {} 127.31.1.", sim.port());
    let typed = hops(&sim);
    assert!(
        typed.len() > 3 && typed.iter().all(|c| c.starts_with(&named)),
        "{named}: {typed:?}"
    );
    let (names, failures, sim) = crawled_as(
        "fabric",
        "127.32.1.1",
        "127.32.1.0/24",
        ReachMode::ThroughParent,
    )
    .await;
    assert!(names.len() > 1, "{names:?} {failures:?}");
    let typed = hops(&sim);
    assert!(
        !typed.is_empty() && typed.iter().all(|c| c.starts_with("ssh -l sim 127.32.1.")),
        "{typed:?}"
    );
}

/// The seed answers on a forwarded port and every device behind it on 22: a
/// hop that finds nothing on the run's port is typed once more without it,
/// and the whole network is mapped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crawl_through_a_forwarded_port_reaches_the_devices_on_22() {
    let mut net = network("campus");
    for d in net
        .devices
        .iter_mut()
        .filter(|d| d.spec.address != "127.31.1.1")
    {
        d.spec.hop_port = Some(22);
    }
    let (names, failures, sim) = crawled_net(
        &net,
        "127.31.1.1",
        "127.31.1.0/24",
        ReachMode::ThroughParent,
    )
    .await;
    assert_eq!(
        names,
        vec!["ACC-1", "ACC-2", "ACC-3", "CORE-1", "CORE-2", "DIST-1", "DIST-2"],
        "{failures:?}"
    );
    // Several devices are reached at once, so the two are not one after
    // the other in the journal.
    let typed = |command: String| {
        sim.asked()
            .iter()
            .filter(|a| a.device == "CORE-1" && a.command == command)
            .count()
    };
    let first = typed(format!("ssh -l sim -p {} 127.31.1.11", sim.port()));
    assert!(first > 0);
    assert_eq!(
        typed("ssh -l sim 127.31.1.11".into()),
        first,
        "each on the run's port first, then once without"
    );
}

/// A device that shows another key than the one remembered when it is
/// hopped to is sent no login straight from here either; one whose key is
/// met for the first time is read as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crawl_does_not_go_round_a_changed_key() {
    let mut net = network("campus");
    for d in net
        .devices
        .iter_mut()
        .filter(|d| d.spec.address == "127.31.1.11")
    {
        d.spec.hop_key = Some("SHA256:FIXTUREfixtureONE".into());
    }
    for (kept, read) in [
        ("SHA256:FIXTUREfixtureONE", true),
        ("SHA256:FIXTUREfixtureTWO", false),
    ] {
        let (names, failures, sim) = crawled_knowing(
            &net,
            "127.31.1.1",
            "127.31.1.0/24",
            ReachMode::ThroughParentThenDirect,
            |port| {
                HostKeyStore::from_pairs((1..=40).map(|n| {
                    (
                        host_id(&format!("127.31.1.11 via 127.31.1.{n}"), port),
                        kept.to_string(),
                    )
                }))
            },
        )
        .await;
        assert_eq!(
            names.contains(&"DIST-1".to_string()),
            read,
            "{names:?} {failures:?}"
        );
        assert_eq!(sim.asked().iter().any(|a| a.device == "DIST-1"), read);
        assert_eq!(
            failures.iter().any(|f| f.contains("HostKeyChanged")),
            !read,
            "{failures:?}"
        );
    }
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

/// An FTD's prompt is a bare `>`: its name is the one its version states.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crawl_names_a_firewall_whose_prompt_does_not() {
    let (names, failures, _sim) = crawled("site-ftd-eos", "127.42.1.1", "127.42.1.0/24").await;
    assert!(
        names.contains(&"FTD-1".to_string()),
        "{names:?} {failures:?}"
    );
    assert!(
        names.iter().all(|n| !n.trim().is_empty()),
        "{names:?} {failures:?}"
    );
}

/// The campus's first access switch logged in to at its user level, with
/// `enable` given (none where it is empty), and refusing `refused` there.
async fn at_the_user_level(
    enable: &str,
    refused: &[&str],
) -> corelens_discover::crawl::CrawlResult {
    let mut net = network("campus");
    for d in &mut net.devices {
        if d.spec.name == "ACC-1" {
            d.spec.privileged = false;
            d.spec.refuse = refused.iter().map(|c| c.to_string()).collect();
        }
    }
    let at = net
        .devices
        .iter()
        .find(|d| d.spec.name == "ACC-1")
        .unwrap()
        .spec
        .address
        .clone();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let (tx, mut rx) = mpsc::channel(4096);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let result = crawl(
        &at,
        Credentials {
            enable_password: (!enable.is_empty()).then(|| Secret::new(enable)),
            ..login()
        },
        CrawlOptions {
            max_hops: 0,
            ..crawl_options(sim.port(), "127.31.1.0/24")
        },
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        tx,
        CancellationToken::new(),
    )
    .await;
    drain.abort();
    result
}

/// A device that took the login and refused the enable password is not one
/// that refused the login. What its user level answered is kept, and said
/// to be that; where it answered nothing, the device failed for the enable
/// password and for nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crawl_tells_a_refused_enable_password_from_a_refused_login() {
    let said = |r: &corelens_discover::crawl::CrawlResult| {
        (
            r.devices
                .iter()
                .map(|d| {
                    let of = serde_json::to_value(d).unwrap();
                    (d.hostname.clone(), of["incomplete"]["reason"].clone())
                })
                .collect::<Vec<_>>(),
            r.failures
                .iter()
                .map(|f| (serde_json::to_value(f.kind).unwrap(), f.reason.clone()))
                .collect::<Vec<_>>(),
        )
    };
    let (devices, failures) = said(&at_the_user_level("not-the-enable", &[]).await);
    assert_eq!(
        devices,
        [("ACC-1".to_string(), serde_json::json!("enable-refused"))],
        "{failures:?}"
    );
    let (devices, _) = said(&at_the_user_level("not-a-real-enable", &[]).await);
    assert_eq!(devices, [("ACC-1".to_string(), serde_json::Value::Null)]);

    let everything = [
        "show cdp neighbors detail",
        "show lldp neighbors detail",
        "show ip interface brief",
        "show ip arp",
        "show arp",
        "show mac address-table",
        "show etherchannel summary",
        "show ip route",
        "show ip route 0.0.0.0",
        "show vlan brief",
        "show interfaces trunk",
        "show interfaces status",
        "show spanning-tree",
        "show interfaces",
    ];
    // It said what it is and refused every table, as a firewall does at its
    // user level: that much is kept.
    let named = at_the_user_level("not-the-enable", &everything).await;
    let (devices, failures) = said(&named);
    assert_eq!(
        devices,
        [("ACC-1".to_string(), serde_json::json!("enable-refused"))],
        "{failures:?}"
    );
    assert!(failures.is_empty(), "{failures:?}");
    assert!(named.devices[0].platform.is_some(), "{named:?}");
    assert!(named.devices[0].serial.is_some(), "{named:?}");

    let nothing = [&everything[..], &["show version"]].concat();
    let (devices, failures) = said(&at_the_user_level("not-the-enable", &nothing).await);
    assert!(devices.is_empty(), "{devices:?}");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].0, serde_json::json!("enable-refused"));
    assert!(
        failures[0].1.contains("refused the enable password"),
        "{failures:?}"
    );

    // Asked for one it was never given, the crawl says that: nothing that
    // somebody typed was refused.
    let (devices, failures) = said(&at_the_user_level("", &[]).await);
    assert_eq!(
        devices,
        [("ACC-1".to_string(), serde_json::json!("enable-missing"))],
        "{failures:?}"
    );
    let (devices, failures) = said(&at_the_user_level("", &nothing).await);
    assert!(devices.is_empty(), "{devices:?}");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].0, serde_json::json!("enable-missing"));
    assert!(
        failures[0]
            .1
            .contains("asks for an enable password, and none was given"),
        "{failures:?}"
    );
}
