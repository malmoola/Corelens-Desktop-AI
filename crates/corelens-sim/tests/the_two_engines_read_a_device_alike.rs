//! Both engines against the simulated networks, with no platform named,
//! as a Discover run starts: the collector (the catalog's sessions and
//! readers, shown through the topology's view) and the classic crawler.
//! A controller that asks for the login again in its shell is logged in
//! to by both; a switch whose catalog hints no role is still drawn as one;
//! a prompt's count of commands is no part of a name; and a device's model
//! and release are parsed or left empty, the release in the same words
//! from both. These are simulator results: they say the engines read the
//! simulated devices alike, not that they have met one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use corelens_catalog::textfsm::Engine;
use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::rust_session::RustStart;
use corelens_collect::session::{Auth, CollectorSession, StartSession};
use corelens_discover::crawl::{crawl_from, CrawlOptions, CrawlResult, CrawledDevice, Transport};
use corelens_discover::filter::DiscoveryFilter;
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Secret, SshOptions};
use corelens_discover::types::DeviceClass;
use corelens_probe::sweep::parse_cidr;
use corelens_sim::network::Device;
use corelens_sim::{Network, Simulator};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates() -> PathBuf {
    repo().join("resources/templates/ntc")
}

fn catalogs() -> Vec<Catalog> {
    load_dir(&repo().join("resources/catalog")).unwrap()
}

fn network(name: &str) -> Network {
    Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join(name),
    )
    .unwrap()
}

fn device<'a>(net: &'a Network, name: &str) -> &'a Device {
    net.devices
        .iter()
        .find(|d| d.spec.name == name)
        .unwrap_or_else(|| panic!("{}: no device {name}", net.spec.name))
}

/// The devices collected as a run with no platform named collects them,
/// each with `password` where one is given in place of its own.
async fn collected(
    catalogs: &[Catalog],
    net: &Network,
    devices: &[&Device],
    password: Option<&str>,
) -> BTreeMap<String, DeviceRun> {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let mut engine = RustStart::new(templates()).start().await.unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(templates()))),
        ..RunOptions::default()
    };
    let mut runs = BTreeMap::new();
    for d in devices {
        let target = Target {
            host: d.spec.address.clone(),
            port: sim.port(),
            os_hint: None,
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        };
        let auth = Auth {
            username: d.login.username.clone(),
            password: password.unwrap_or(&d.login.password).to_string(),
            enable: d.login.enable.clone(),
            private_key: None,
        };
        let run = collect_device(&mut engine, catalogs, &target, &auth, &options, &Quiet).await;
        runs.insert(d.spec.name.clone(), run);
    }
    engine.quit().await;
    runs
}

/// A collected device as the run stores it and the topology is handed it:
/// its rows by table, its prompt, and the role the run concluded.
fn device_in(run: &DeviceRun) -> corelens_topology::DeviceIn {
    let mut stored = Vec::new();
    for r in &run.results {
        let rows = if r.outcome.status == "ok" {
            corelens_collect::tables::rows_of(&r.step.parser, &r.outcome)
        } else {
            Vec::new()
        };
        stored.extend(
            corelens_collect::tables::rows_for_step(&r.step, &rows)
                .into_iter()
                .map(|n| (r.step.id.clone(), n)),
        );
    }
    corelens_collect::tables::across_commands(&mut stored, |s: &String| s.as_str());
    let mut tables: BTreeMap<String, Vec<corelens_topology::Row>> = BTreeMap::new();
    for (command, n) in stored {
        tables
            .entry(n.table.clone())
            .or_default()
            .push(corelens_topology::Row {
                command,
                columns: n.columns,
                extra: n.extra,
                at: None,
            });
    }
    corelens_topology::DeviceIn {
        device_id: format!("dev-{}", run.host.replace('.', "-")),
        host: run.host.clone(),
        os: run.os.clone(),
        role: run.role.clone(),
        prompt: run.prompt.clone(),
        version_text: run.version_text.clone(),
        tables,
    }
}

/// What the review screen is handed of the collected devices, by address.
fn viewed(runs: &BTreeMap<String, DeviceRun>) -> BTreeMap<String, CrawledDevice> {
    let ins: Vec<corelens_topology::DeviceIn> = runs
        .values()
        .filter(|r| r.failure.is_none())
        .map(device_in)
        .collect();
    corelens_topology::crawl_view::view(&corelens_topology::build(&ins))
        .devices
        .into_iter()
        .map(|d| (d.address.clone(), d))
        .collect()
}

/// The classic crawl of `net` from `seeds`, logging in with `password`.
async fn crawled(net: &Network, seeds: &[&Device], password: &str) -> CrawlResult {
    crawled_over(net, seeds, password, Transport::Ssh).await
}

/// The same, over what the run is told to use, on the port the network
/// answers on.
async fn crawled_over(
    net: &Network,
    seeds: &[&Device],
    password: &str,
    transport: Transport,
) -> CrawlResult {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let (tx, mut rx) = mpsc::channel(4096);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let addresses: Vec<String> = seeds.iter().map(|d| d.spec.address.clone()).collect();
    let range = format!(
        "{}.0/24",
        addresses[0].rsplit_once('.').expect("an IPv4 address").0
    );
    let result = crawl_from(
        &addresses,
        Credentials {
            username: seeds[0].login.username.clone(),
            password: Secret::new(password),
            enable_password: seeds[0].login.enable.as_deref().map(Secret::new),
        },
        CrawlOptions {
            filter: DiscoveryFilter {
                subnets: vec![parse_cidr(&range).unwrap()],
                ..Default::default()
            },
            max_hops: 0,
            transport,
            ssh: SshOptions {
                port: sim.port(),
                connect_timeout: Duration::from_secs(5),
                auth_timeout: Duration::from_secs(10),
                command_timeout: Duration::from_secs(20),
                ..SshOptions::default()
            },
            ..Default::default()
        },
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        tx,
        CancellationToken::new(),
    )
    .await;
    drain.abort();
    result
}

/// A wireless controller that asks for the user name and the password
/// again in its shell once the SSH login is taken, in a run that names no
/// platform: both engines answer the shell's login and go on, the
/// collector to recognising it as what it is. Left at `User:`, the
/// collector ended it as a session that timed out and the classic crawler
/// as a device that stopped responding.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_controller_that_asks_for_the_login_again_is_logged_in_to_by_both_engines() {
    let catalogs = catalogs();
    let net = network("office-mixed");
    let wlc = device(&net, "WLC-1");

    let runs = collected(&catalogs, &net, &[wlc], None).await;
    let run = &runs["WLC-1"];
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_wlc_aireos"), "{:?}", run.log);
    let view = viewed(&runs);
    assert_eq!(view[&wlc.spec.address].hostname, "WLC-1");

    let result = crawled(&net, &[wlc], &wlc.login.password).await;
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    let reached: Vec<&str> = result.devices.iter().map(|d| d.address.as_str()).collect();
    assert_eq!(reached, [wlc.spec.address.as_str()]);
}

/// A classic crawl over telnet goes to the port it was given, as a
/// collection does: it dialled 23 whatever the form said, and found nothing
/// listening on a console server's port. The device is drawn with that port
/// as its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_classic_crawl_over_telnet_goes_to_the_port_it_was_given() {
    let mut net = network("campus");
    for d in &mut net.devices {
        d.spec.transport = corelens_sim::network::Reach::Telnet;
    }
    let sw = device(&net, "ACC-3");
    let result = crawled_over(&net, &[sw], &sw.login.password, Transport::Telnet).await;
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    assert_eq!(result.devices[0].hostname, "ACC-3");
    let port = result.devices[0].details.telnet_port;
    assert!(port.is_some_and(|p| p != 23), "{port:?}");
    assert_eq!(result.devices[0].details.ssh_port, None);
}

/// The classic crawler's reading of each of `devices`, by address: one
/// crawl for each login the devices share.
async fn crawled_by_address(net: &Network, devices: &[&Device]) -> BTreeMap<String, CrawledDevice> {
    let mut by_login: BTreeMap<(String, String), Vec<&Device>> = BTreeMap::new();
    for d in devices {
        by_login
            .entry((d.login.username.clone(), d.login.password.clone()))
            .or_default()
            .push(d);
    }
    let mut read = BTreeMap::new();
    for ((_, password), seeds) in by_login {
        let result = crawled(net, &seeds, &password).await;
        assert!(result.failures.is_empty(), "{:?}", result.failures);
        for d in result.devices {
            read.insert(d.address.clone(), d);
        }
    }
    read
}

/// A switch whose catalog reads no role out of its version text is still
/// drawn as a switch: it runs spanning tree, has ports in VLANs and learns
/// addresses, and its tables say so. `unknown`, the word for a role no hint
/// read, was taken for a role the device had been given, so the tables were
/// never asked and the device was drawn as nothing in particular.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_switch_whose_catalog_hints_no_role_is_still_drawn_as_a_switch() {
    let catalogs = catalogs();
    let net = network("multivendor-campus");
    let switches = [device(&net, "CW-CORE-1"), device(&net, "CW-ACC-1")];

    let mut runs = collected(&catalogs, &net, &switches, None).await;
    for d in switches {
        let run = runs.get_mut(&d.spec.name).unwrap();
        assert_eq!(run.failure, None, "{}: {:?}", d.spec.name, run.log);
        assert_eq!(run.os.as_deref(), Some("hpe_comware"), "{}", d.spec.name);
        // As where the version text names a model no hint reads.
        run.role = Some("unknown".into());
    }
    let view = viewed(&runs);
    for d in switches {
        assert_eq!(
            view[&d.spec.address].class,
            DeviceClass::Switch,
            "{}",
            d.spec.name
        );
    }
}

/// A router bridges its LAN ports and learns the hosts there in a
/// forwarding table, as a switch does. That table alone does not make a
/// switch of it: the branch's two RouterOS routers, each with an OSPF
/// neighbour, are not drawn as switches.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_router_that_bridges_its_lan_is_not_drawn_as_a_switch() {
    let catalogs = catalogs();
    let net = network("edge-and-rack");
    let routers = [device(&net, "mt-br1"), device(&net, "mt-br2")];

    let runs = collected(&catalogs, &net, &routers, None).await;
    for d in routers {
        let run = &runs[&d.spec.name];
        assert_eq!(run.failure, None, "{}: {:?}", d.spec.name, run.log);
        assert_eq!(
            run.os.as_deref(),
            Some("mikrotik_routeros"),
            "{}",
            d.spec.name
        );
        // The bridge's hosts and the OSPF neighbour were both read.
        let tables = device_in(run).tables;
        for table in ["mac_table", "routing_neighbor"] {
            assert!(
                tables.get(table).is_some_and(|rows| !rows.is_empty()),
                "{}: no {table} rows read",
                d.spec.name
            );
        }
    }
    let view = viewed(&runs);
    for d in routers {
        assert_ne!(
            view[&d.spec.address].class,
            DeviceClass::Switch,
            "{}",
            d.spec.name
        );
    }
}

/// ExtremeXOS counts the commands typed in a session in its prompt, after
/// the switch's name (`name.3 #`). The count is no part of the name: both
/// engines call the switch what it is called, whichever command its prompt
/// was read at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_switch_that_counts_commands_in_its_prompt_is_called_by_its_name() {
    let catalogs = catalogs();
    let net = network("multivendor-campus");
    let exos = device(&net, "EXOS-ACC-1");

    let runs = collected(&catalogs, &net, &[exos], None).await;
    let run = &runs["EXOS-ACC-1"];
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("extreme_exos"), "{:?}", run.log);
    assert_eq!(viewed(&runs)[&exos.spec.address].hostname, "EXOS-ACC-1");

    let read = crawled_by_address(&net, &[exos]).await;
    assert_eq!(read[&exos.spec.address].hostname, "EXOS-ACC-1");
}

/// The classic crawl of every device of `net` that shares the first one's login.
async fn crawled_whole(net: &Network) -> BTreeMap<String, CrawledDevice> {
    let seeds: Vec<&Device> = net.devices.iter().collect();
    let result = crawled(net, &seeds, &seeds[0].login.password).await;
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    result
        .devices
        .into_iter()
        .map(|d| (d.hostname.clone(), d))
        .collect()
}

/// The classic crawler says which neighbour tables each device answered
/// for, so that a switch nobody asked, or whose platform has no reading for
/// them, is not said not to see the switch it is plugged into. And the far
/// end of a cable is a port's name: a described port's description is what
/// somebody typed on it, whatever the platform that heard it prints first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_classic_crawler_says_whose_neighbours_it_read_and_names_far_ports() {
    use corelens_discover::types::Protocol;
    let tables = |d: &CrawledDevice| d.details.neighbor_tables.clone().expect("said");
    let office = crawled_whole(&network("office-mixed")).await;
    assert_eq!(tables(&office["CX-CORE-1"]), [Protocol::Lldp]);
    assert_eq!(tables(&office["XR-PE-1"]), [Protocol::Cdp, Protocol::Lldp]);
    // The SG300 refuses both commands it is asked, and nothing here reads
    // the neighbours of the other two.
    for quiet in ["SG-ACC-2", "VEDGE-1", "WLC-1"] {
        assert!(tables(&office[quiet]).is_empty(), "{quiet}");
        assert!(office[quiet].neighbors.is_empty(), "{quiet}");
    }
    let far = |d: &CrawledDevice, local: &str| {
        d.neighbors
            .iter()
            .find(|n| n.local_interface.as_deref() == Some(local))
            .unwrap_or_else(|| panic!("nothing on {local}: {:?}", d.neighbors))
            .remote_interface
            .clone()
    };
    assert_eq!(
        far(&office["CX-CORE-1"], "1/1/3").as_deref(),
        Some("gi1/1/28")
    );

    // A Junos switch that sends an ifIndex for its port and a described
    // port's description beside it: neither names the port.
    let junos = crawled_whole(&network("access-junos")).await;
    assert_eq!(far(&junos["DIST-1"], "Gi1/0/1"), None);
    assert_eq!(
        far(&junos["DIST-1"], "Gi1/0/2").as_deref(),
        Some("ge-0/0/47")
    );
    assert_eq!(
        tables(&junos["DIST-1"]),
        [Protocol::Cdp, Protocol::Lldp],
        "both answered"
    );

    // A host learned from the far end of a VXLAN tunnel is plugged in
    // there, and on no port of the switch that learned it.
    let fabric = crawled_whole(&network("fabric")).await;
    for d in fabric.values() {
        for a in &d.attached {
            assert!(!a.port.starts_with("nve"), "{}: {a:?}", d.hostname);
        }
    }
}

/// One device of each platform the simulated networks hold, by network.
const ONE_OF_EACH: &[(&str, &[&str])] = &[
    (
        "office-mixed",
        &["XR-PE-1", "CX-CORE-1", "SW-ACC-1", "SG-ACC-2", "WLC-1"],
    ),
    ("access-junos", &["DIST-1", "ACC-J1"]),
    ("fabric", &["LEAF-1"]),
    (
        "multivendor-campus",
        &[
            "CW-CORE-1",
            "HW-AGG-1",
            "ICX-ACC-1",
            "EXOS-ACC-1",
            "MC-1",
            "FSW-1",
        ],
    ),
    (
        "edge-and-rack",
        &[
            "mt-br1",
            "er-edge1",
            "vyos-edge1",
            "cl-leaf1",
            "nv-leaf2",
            "sonic-spine1",
        ],
    ),
    ("site-ftd-eos", &["FTD-1", "CORE-SW"]),
    ("edge-paloalto", &["PA-EDGE-1"]),
    ("branch-fortigate", &["FGT-1"]),
    ("site-asa", &["FW-1"]),
    ("datacenter-rack", &["OS10-1"]),
];

/// Whether `value` is a line of one of the device's replies as the device
/// wrote it, and not something read out of one: a whole line of several
/// words, or words still set apart in columns.
fn is_a_raw_line(device: &Device, value: &str) -> bool {
    value.contains("  ")
        || device.replies.values().any(|reply| {
            reply.lines().any(|line| {
                line.split_whitespace().count() > 1 && line.trim().eq_ignore_ascii_case(value)
            })
        })
}

/// A device's model and release are read out of what it says, or left
/// empty: never the first line of its version reply, which on one platform
/// is the date, on another a rule of dashes and on a third the path an
/// image was built at. And where both engines read a release they write
/// the same words, so a run with the other engine finds nothing changed in
/// the device.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_model_and_a_release_are_read_or_left_empty_and_the_release_is_one_from_both_engines() {
    let catalogs = catalogs();
    let mut wrong: Vec<String> = Vec::new();
    let mut classic: BTreeMap<String, CrawledDevice> = BTreeMap::new();
    let mut collector: BTreeMap<String, CrawledDevice> = BTreeMap::new();
    for (name, devices) in ONE_OF_EACH {
        let net = network(name);
        let devices: Vec<&Device> = devices.iter().map(|d| device(&net, d)).collect();
        let runs = collected(&catalogs, &net, &devices, None).await;
        for (device, run) in &runs {
            assert_eq!(run.failure, None, "{name} {device}: {:?}", run.log);
        }
        let view = viewed(&runs);
        let read = crawled_by_address(&net, &devices).await;
        for d in devices {
            let who = &d.spec.name;
            let by_collector = view
                .get(&d.spec.address)
                .unwrap_or_else(|| panic!("{name} {who}: not in the collector's view"));
            let by_classic = read
                .get(&d.spec.address)
                .unwrap_or_else(|| panic!("{name} {who}: not read by the classic crawler"));
            for (engine, seen) in [("collector", by_collector), ("classic", by_classic)] {
                for (what, value) in [("model", &seen.platform), ("release", &seen.version)] {
                    if value.as_deref().is_some_and(|v| is_a_raw_line(d, v)) {
                        wrong.push(format!(
                            "{who}: the {engine}'s {what} is a raw line: {value:?}"
                        ));
                    }
                }
            }
            if let (Some(a), Some(b)) = (&by_collector.version, &by_classic.version) {
                if a != b {
                    wrong.push(format!(
                        "{who}: the collector's release is {a:?} and the classic crawler's {b:?}"
                    ));
                }
            }
            classic.insert(who.clone(), by_classic.clone());
            collector.insert(who.clone(), by_collector.clone());
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // The platforms a release was first seen written two ways on, or as a
    // raw line: what each engine reads, in so many words.
    for (who, release) in [
        ("DIST-1", "17.9.4a"),
        ("XR-PE-1", "7.9.2"),
        ("CX-CORE-1", "FL.10.13.1040"),
        ("SW-ACC-1", "WC.16.11.0021"),
        ("SG-ACC-2", "1.4.8.6"),
        ("LEAF-1", "10.3(4a)"),
        // A Threat Defense image: its own release, not its ASA engine's.
        ("FTD-1", "7.4.1"),
    ] {
        assert_eq!(classic[who].version.as_deref(), Some(release), "{who}");
        assert_eq!(collector[who].version.as_deref(), Some(release), "{who}");
    }
    // Neither of these two says its model in its version reply. The first
    // names it on its chassis line and the second in its system description,
    // and both engines ask for both.
    for read in [&classic, &collector] {
        assert_eq!(
            read["SW-ACC-1"].platform.as_deref(),
            Some("JL256A 2930F-48G-PoE+-4SFP+")
        );
        assert_eq!(read["SG-ACC-2"].platform.as_deref(), Some("SG300-28"));
    }
    assert_eq!(classic["XR-PE-1"].platform.as_deref(), Some("ASR9K"));
    // An ArubaOS-Switch is a switch whatever its model, and an AireOS
    // controller a wireless controller, to the classic crawler too.
    assert_eq!(classic["SW-ACC-1"].class, DeviceClass::Switch);
    assert_eq!(classic["WLC-1"].class, DeviceClass::WirelessController);
}

/// One route in the words both engines write it in: a run with the other
/// engine finds nothing changed in a network where nothing did. A connected
/// network has no next hop, whatever the platform prints in that column
/// (its own address, or the loopback of its own addresses), and a protocol
/// is itself and not the kind of route it learned or the process's name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_route_is_written_alike_by_both_engines() {
    let catalogs = catalogs();
    let mut wrong: Vec<String> = Vec::new();
    let mut compared = 0;
    for (name, devices) in ONE_OF_EACH {
        let net = network(name);
        let devices: Vec<&Device> = devices.iter().map(|d| device(&net, d)).collect();
        let view = viewed(&collected(&catalogs, &net, &devices, None).await);
        let read = crawled_by_address(&net, &devices).await;
        for d in devices {
            let said = |c: &CrawledDevice| {
                use std::collections::BTreeSet;
                // A prefix with its protocols, one that was not selected
                // among them where the device lists it, and its next hops.
                let mut by: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> =
                    BTreeMap::new();
                for r in &c.details.routes {
                    // The device's own address on a network is connected.
                    let protocol = match r.protocol.as_str() {
                        "local" => "connected",
                        p => p,
                    };
                    let at = by.entry(r.prefix.to_lowercase()).or_default();
                    at.0.insert(protocol.into());
                    at.1.extend(r.next_hops.iter().cloned());
                }
                by
            };
            let (Some(a), Some(b)) = (view.get(&d.spec.address), read.get(&d.spec.address)) else {
                panic!("{name} {}: not read by both", d.spec.name);
            };
            let (a, b) = (said(a), said(b));
            for (engine, routes) in [("collector", &a), ("classic", &b)] {
                for (prefix, (protocols, hops)) in routes {
                    if protocols.iter().all(|p| p == "connected") && !hops.is_empty() {
                        wrong.push(format!(
                            "{} {prefix}: the {engine} has a connected network by {hops:?}",
                            d.spec.name
                        ));
                    }
                }
            }
            for (prefix, by_collector) in &a {
                let Some(by_classic) = b.get(prefix) else {
                    continue;
                };
                compared += 1;
                // `other` is a protocol the classic crawler has no word for.
                let same =
                    !by_collector.0.is_disjoint(&by_classic.0) || by_classic.0.contains("other");
                if !same || by_collector.1 != by_classic.1 {
                    wrong.push(format!(
                        "{} {prefix}: {by_collector:?} and {by_classic:?}",
                        d.spec.name
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared > 50, "only {compared} routes were compared");
}

/// The page reads these files in `src/lib/partialReads.test.ts`: two networks
/// of `collected-networks.json` as the classic crawler hands them over. Of
/// the campus it names the loopback as the address to check and leaves out
/// the port the way out is on; of the network of many vendors it reads no
/// neighbours on most devices, and says so. Less the hosts, the ports, the
/// spanning tree and what each field was read from, one device a line.
/// Rewritten with `UPDATE_PAGE_FIXTURE=1`; otherwise a drift fails here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_page_s_fixtures_of_the_classic_crawl_are_what_it_hands_over() {
    for (name, file) in [
        ("campus", "campus-classic-crawl.json"),
        ("multivendor-campus", "multivendor-classic-crawl.json"),
    ] {
        classic_fixture(name, file).await;
    }
}

async fn classic_fixture(network_name: &str, file: &str) {
    use serde_json::{json, Value};
    let net = network(network_name);
    let seeds: Vec<&Device> = net.devices.iter().collect();
    let result = crawled(&net, &seeds, &seeds[0].login.password).await;
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    let mut devices = result.devices;
    devices.sort_by(|a, b| a.hostname.cmp(&b.hostname));
    let mut not_visited = result.not_visited;
    not_visited.sort_by(|a, b| a.short_name.cmp(&b.short_name));
    let lines: Vec<String> = devices
        .iter()
        .map(|d| {
            let mut v = serde_json::to_value(d).unwrap();
            let o = v.as_object_mut().unwrap();
            if let Some(Value::Array(neighbors)) = o.get_mut("neighbors") {
                // In the order they were heard, which is not always the same.
                neighbors.sort_by_key(|n| n["localInterface"].to_string());
            }
            if let Some(Value::Array(routes)) = o.get_mut("routes") {
                let mut seen = std::collections::BTreeSet::new();
                routes.retain(|r| {
                    seen.insert(r["protocol"].as_str().unwrap_or_default().to_string())
                });
            }
            for left_out in [
                "ports",
                "portVlans",
                "spanningTree",
                "vlans",
                "counters",
                "vrfRoutes",
                "ownMacs",
                // Which says when each thing was read.
                "evidence",
                // The simulator's own port, another at each run.
                "sshPort",
            ] {
                o.remove(left_out);
            }
            o.insert("attached".into(), json!([]));
            serde_json::to_string(&v).unwrap()
        })
        .collect();
    let named: Vec<String> = not_visited
        .iter()
        .map(|n| serde_json::to_string(n).unwrap())
        .collect();
    let json = format!(
        "{{\"devices\": [\n{}\n], \"notVisited\": [\n{}\n]}}\n",
        lines.join(",\n"),
        named.join(",\n")
    );
    let path = repo().join("src/lib/fixtures").join(file);
    if std::env::var("UPDATE_PAGE_FIXTURE").is_ok() {
        std::fs::write(&path, &json).unwrap();
    }
    assert!(
        std::fs::read_to_string(&path).unwrap_or_default() == json,
        "{} is not what the classic crawler hands the page now: rerun with UPDATE_PAGE_FIXTURE=1 and check the page's tests",
        path.display()
    );
}

/// Each device of the networks built from vendors' documentation, with what
/// it is, its model and its release as the collector reads them. A maker's
/// name was written as the model of the devices whose replies had no reader
/// (`HPE`, `Extreme`, `Cisco`), their releases were empty, and a RouterOS
/// router, an OS10 switch and an ArubaOS-Switch were of no known kind.
type Identified = (
    &'static str,
    &'static str,
    DeviceClass,
    Option<&'static str>,
    Option<&'static str>,
);
const IDENTIFIED: &[Identified] = {
    use DeviceClass::{Router, Server, Switch, WirelessController};
    &[
        (
            "multivendor-campus",
            "CW-CORE-1",
            Switch,
            Some("5940 48XGT 6QSFP+"),
            Some("7.1.070 Release 2612"),
        ),
        (
            "multivendor-campus",
            "HW-AGG-1",
            Switch,
            Some("S6730-H24X6C"),
            Some("S6730 V200R021C10SPC600"),
        ),
        (
            "multivendor-campus",
            "ICX-ACC-1",
            Switch,
            Some("ICX7150-24P"),
            Some("08.0.95hT211"),
        ),
        (
            "multivendor-campus",
            "EXOS-ACC-1",
            Switch,
            Some("X440G2-24p-10G4"),
            Some("31.7.1.4"),
        ),
        (
            "multivendor-campus",
            "MC-1",
            WirelessController,
            Some("Aruba7030-US"),
            Some("8.10.0.10"),
        ),
        (
            "office-mixed",
            "SW-ACC-1",
            Switch,
            Some("JL256A 2930F-48G-PoE+-4SFP+"),
            Some("WC.16.11.0021"),
        ),
        (
            "office-mixed",
            "SG-ACC-2",
            Switch,
            Some("SG300-28"),
            Some("1.4.8.6"),
        ),
        (
            "office-mixed",
            "VEDGE-1",
            Router,
            Some("vedge-2000"),
            Some("20.6.4"),
        ),
        (
            "edge-and-rack",
            "mt-br1",
            Router,
            Some("SIM-RB5009"),
            Some("7.14.3"),
        ),
        (
            "edge-and-rack",
            "vyos-edge1",
            Router,
            Some("Simulated router"),
            Some("1.4.0"),
        ),
        (
            "edge-and-rack",
            "nv-leaf2",
            Switch,
            Some("SIM-LEAF-NV"),
            Some("5.9.1"),
        ),
        (
            "datacenter-rack",
            "OS10-1",
            Switch,
            Some("S5248F-ON"),
            Some("10.5.5.0"),
        ),
        // A Linux host names no model, and no maker is written as one.
        ("datacenter-rack", "pve-1", Server, None, None),
        (
            "site-ftd-eos",
            "CORE-SW",
            Switch,
            Some("DCS-7050SX3-48YC8-F"),
            Some("4.30.4M"),
        ),
    ]
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_device_is_of_its_kind_with_the_model_it_names_and_never_its_maker() {
    let catalogs = catalogs();
    let mut wrong = Vec::new();
    let names: std::collections::BTreeSet<&str> = IDENTIFIED.iter().map(|d| d.0).collect();
    for name in names {
        let net = network(name);
        let of: Vec<_> = IDENTIFIED.iter().filter(|d| d.0 == name).collect();
        let devices: Vec<&Device> = of.iter().map(|d| device(&net, d.1)).collect();
        let runs = collected(&catalogs, &net, &devices, None).await;
        let view = viewed(&runs);
        for (_, who, class, model, release) in of {
            let seen = &view[&device(&net, who).spec.address];
            let is = (
                seen.class,
                seen.platform.as_deref(),
                seen.version.as_deref(),
            );
            if is != (*class, *model, *release) {
                wrong.push(format!("{who}: {is:?}, not {:?}", (class, model, release)));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A device logged in to whose own replies say nothing of its kind is what
/// its neighbour heard it say it is, to the classic crawler; and one known
/// by its system alone is of the kind that system runs on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_classic_crawler_gives_each_device_its_kind() {
    use DeviceClass::{Router, Server, Switch, WirelessController};
    for (name, kinds) in [
        (
            "office-mixed",
            &[
                ("VEDGE-1", Router),
                ("SG-ACC-2", Switch),
                ("SW-ACC-1", Switch),
            ][..],
        ),
        (
            "multivendor-campus",
            &[
                ("HW-AGG-1", Switch),
                ("ICX-ACC-1", Switch),
                ("EXOS-ACC-1", Switch),
                ("MC-1", WirelessController),
            ][..],
        ),
        (
            "edge-and-rack",
            &[
                ("mt-br1", Router),
                ("vyos-edge1", Router),
                ("er-edge1", Router),
            ][..],
        ),
        (
            "datacenter-rack",
            &[("lnx-1", Server), ("OS10-1", Switch), ("ONYX-1", Switch)][..],
        ),
    ] {
        let net = network(name);
        let devices: Vec<&Device> = net.devices.iter().collect();
        let read = crawled_by_address(&net, &devices).await;
        for (who, class) in kinds {
            let seen = &read[&device(&net, who).spec.address];
            assert_eq!(seen.class, *class, "{name} {who}");
        }
        for n in read.values().flat_map(|d| &d.neighbors) {
            assert!(
                n.platform
                    .as_deref()
                    .is_none_or(|p| p.len() < 40 && !p.contains(',')),
                "{name}: a whole description as {}'s model: {:?}",
                n.short_name,
                n.platform
            );
        }
    }
}

/// What a neighbour says of itself is a model or nothing: never its maker,
/// its copyright or its kernel. A server that says it is Linux is a server,
/// though its LLDP agent says it bridges, routes and is an access point.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_neighbour_is_shown_with_its_model_or_none() {
    let catalogs = catalogs();
    let net = network("access-junos");
    let devices: Vec<&Device> = net.devices.iter().collect();
    let runs = collected(&catalogs, &net, &devices, None).await;
    let view = viewed(&runs);
    let heard = |name: &str| {
        view.values()
            .flat_map(|d| &d.neighbors)
            .find(|n| n.short_name == name)
            .unwrap_or_else(|| panic!("{name} was not heard"))
            .clone()
    };
    assert_eq!(heard("ACC-J3").platform.as_deref(), Some("ex2300-48p"));
    assert_eq!(heard("ACC-J3").class, DeviceClass::Switch);
    assert_eq!(heard("srv-1").platform, None);
    assert_eq!(heard("srv-1").class, DeviceClass::Server);
    // One that writes its model in brackets, heard by a switch that was
    // read while it was not.
    let net = network("multivendor-campus");
    let core = device(&net, "CW-CORE-1");
    let view = viewed(&collected(&catalogs, &net, &[core], None).await);
    let exos = view[&core.spec.address]
        .neighbors
        .iter()
        .find(|n| n.short_name == "EXOS-ACC-1")
        .unwrap();
    assert_eq!(exos.platform.as_deref(), Some("X440G2-24p-10G4"));
    assert_eq!(exos.class, DeviceClass::Switch);
}

/// A reply that was answered and not read is said with its command, and
/// one that was read is not, whatever it held: every device of every
/// network, and every table the multivendor campus answers, its routes
/// among them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_reply_of_every_network_is_read() {
    let catalogs = catalogs();
    let mut unread = Vec::new();
    for name in every_network() {
        let net = network(&name);
        let devices: Vec<&Device> = net.devices.iter().collect();
        let runs = collected(&catalogs, &net, &devices, None).await;
        for (who, run) in &runs {
            let os = run.os.as_deref().unwrap_or("");
            assert_eq!(run.failure, None, "{name} {who}: {:?}", run.log);
            unread.extend(
                corelens_collect::unread::commands(&run.results)
                    .into_iter()
                    .map(|c| format!("{name} {who} ({os}): {c}")),
            );
        }
    }
    assert!(unread.is_empty(), "{}", unread.join("\n"));
    let net = network("multivendor-campus");
    let devices: Vec<&Device> = net.devices.iter().collect();
    let runs = collected(&catalogs, &net, &devices, None).await;
    for (who, run) in &runs {
        let tables = device_in(run).tables;
        for table in ["device", "ip_address", "route", "neighbor"] {
            // The controller answers no neighbour command.
            if (who.as_str(), table) == ("MC-1", "neighbor") {
                continue;
            }
            assert!(
                tables.get(table).is_some_and(|rows| !rows.is_empty()),
                "{who}: no {table} rows read"
            );
        }
    }
}

/// Every network the simulator holds, but those whose devices are another's
/// again.
fn every_network() -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().join("network.yaml").is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with("campus-") && !n.starts_with("chain-"))
            .collect();
    names.sort();
    names
}

/// Every device of every network, read by both engines with no platform
/// named: the same kind, the same model in the same letters, the same
/// release, and the same first serial number, whichever engine read it. The
/// classic crawler wrote a model in capitals on nine platforms, cut a
/// Nexus's to its family, left a word on an ASR's or gave none, called a
/// vEdge nothing in particular and was never let in to an Onyx switch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_device_is_one_kind_and_one_model_to_both_engines() {
    let catalogs = catalogs();
    let mut wrong = Vec::new();
    for name in every_network() {
        let net = network(&name);
        let devices: Vec<&Device> = net.devices.iter().collect();
        let runs = collected(&catalogs, &net, &devices, None).await;
        let view = viewed(&runs);
        for d in devices {
            let who = format!("{name} {}", d.spec.name);
            // Alone, so that nothing is known of it from a neighbour.
            let result = crawled(&net, &[d], &d.login.password).await;
            let Some(classic) = result.devices.first() else {
                wrong.push(format!("{who}: no classic login: {:?}", result.failures));
                continue;
            };
            let collector = &view[&d.spec.address];
            for (what, a, b) in [
                ("name", Some(&collector.hostname), Some(&classic.hostname)),
                (
                    "model",
                    collector.platform.as_ref(),
                    classic.platform.as_ref(),
                ),
                (
                    "release",
                    collector.version.as_ref(),
                    classic.version.as_ref(),
                ),
            ] {
                if a != b {
                    wrong.push(format!("{who}: the {what} is {a:?} and {b:?}"));
                }
            }
            if collector.class != classic.class {
                wrong.push(format!(
                    "{who}: the kind is {:?} and {:?}",
                    collector.class, classic.class
                ));
            }
            // A router's inventory lists its cards too, in one engine.
            if let (Some(a), Some(b)) = (&collector.serial, &classic.serial) {
                if !a.split(", ").any(|s| b.split(", ").any(|x| x == s)) {
                    wrong.push(format!("{who}: the serial is {a:?} and {b:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What a device says in a reply beside its version: the serial number of a
/// Comware, a VRP and a RouterOS box, and the default gateway of a switch
/// that does not route, which is no route and was not collected. The same
/// from both engines.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_serial_number_and_a_switch_s_own_gateway_are_read_by_both_engines() {
    let catalogs = catalogs();
    let mut wrong = Vec::new();
    for (name, who, serial, gateway) in [
        (
            "multivendor-campus",
            "CW-CORE-1",
            Some("FAKE62010001"),
            None,
        ),
        ("multivendor-campus", "CW-ACC-1", Some("FAKE62020001"), None),
        ("multivendor-campus", "HW-AGG-1", Some("FAKE62030001"), None),
        (
            "multivendor-campus",
            "ICX-ACC-1",
            Some("FAKE62040001"),
            None,
        ),
        (
            "multivendor-campus",
            "EXOS-ACC-1",
            Some("FAKE62050001"),
            None,
        ),
        ("multivendor-campus", "MC-1", Some("FAKE62060001"), None),
        ("edge-and-rack", "mt-br1", Some("FAKEMT630001"), None),
        ("office-mixed", "VEDGE-1", Some("FAKEVE00001"), None),
        (
            "office-mixed",
            "SG-ACC-2",
            Some("FAKESG30002"),
            Some("127.61.1.3"),
        ),
        (
            "office-mixed",
            "SW-ACC-1",
            Some("CN00FAKE04"),
            Some("127.61.1.3"),
        ),
        ("campus", "ACC-1", None, Some("10.255.1.254")),
        ("branch-fortigate", "BR-SW-1", None, Some("10.40.99.1")),
    ] {
        let net = network(name);
        let d = device(&net, who);
        let runs = collected(&catalogs, &net, &[d], None).await;
        let view = viewed(&runs);
        let classic = crawled(&net, &[d], &d.login.password).await.devices;
        for (engine, seen) in [
            ("collector", &view[&d.spec.address]),
            ("classic", &classic[0]),
        ] {
            if serial.is_some() && seen.serial.as_deref() != serial {
                wrong.push(format!("{who}: the {engine}'s serial is {:?}", seen.serial));
            }
            if gateway.is_some() && seen.default_next_hop.as_deref() != gateway {
                wrong.push(format!(
                    "{who}: the {engine}'s gateway is {:?}",
                    seen.default_next_hop
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The configuration's lines an IOS switch is asked for, by the start of
/// the command.
fn routing_probe(d: &mut Device) -> &mut String {
    let (_, reply) = d
        .replies
        .iter_mut()
        .find(|(slug, _)| slug.starts_with("show-run-include-ip-routing"))
        .unwrap();
    reply
}

/// A static route in the configuration does not say that a switch routes:
/// one used at layer 2 has its management VRF's, and its default gateway is
/// still the one it is set with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_layer_2_switch_with_a_static_route_configured_still_says_its_gateway() {
    let mut net = network("campus");
    let acc = net
        .devices
        .iter_mut()
        .find(|d| d.spec.name == "ACC-1")
        .unwrap();
    routing_probe(acc).push_str("ip route vrf Mgmt-vrf 0.0.0.0 0.0.0.0 192.0.2.1\n");
    let acc = device(&net, "ACC-1");
    let runs = collected(&catalogs(), &net, &[acc], None).await;
    let run = &runs["ACC-1"];
    assert_eq!(
        corelens_collect::unread::commands(&run.results),
        Vec::<String>::new()
    );
    assert!(!device_in(run).tables.contains_key("route"));
    let view = viewed(&runs);
    assert_eq!(
        view[&acc.spec.address].default_next_hop.as_deref(),
        Some("10.255.1.254")
    );
}

/// A login that may not read the configuration or the routing protocols
/// does not make a switch that routes one that does not: its table is asked
/// for all the same, and its default route's next hop is no gateway setting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_switch_whose_probes_were_refused_still_gives_its_routes() {
    let mut net = network("campus");
    let core = net
        .devices
        .iter_mut()
        .find(|d| d.spec.name == "CORE-1")
        .unwrap();
    let refused = "% Authorization failed.\n";
    *routing_probe(core) = refused.into();
    core.replies
        .insert("show-ip-protocols".into(), refused.into());
    let core = device(&net, "CORE-1");
    let runs = collected(&catalogs(), &net, &[core], None).await;
    let tables = device_in(&runs["CORE-1"]).tables;
    assert!(tables["route"].len() > 5, "{:?}", tables["route"]);
    assert!(
        tables
            .values()
            .flatten()
            .all(|r| !r.extra.contains_key("default_gateway")),
        "a switch that routes was said to be set with a gateway"
    );
}

/// The version replies captured from real devices that ship with the
/// templates: a model both engines read out of one is the same words.
#[test]
fn a_captured_version_reply_names_one_model_to_both_engines() {
    let catalogs = catalogs();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(templates()))),
        ..RunOptions::default()
    };
    let mut wrong = Vec::new();
    let mut compared = 0;
    for (os, dir) in [
        ("cisco_ios", "cisco_ios/show_version"),
        ("cisco_iosxr", "cisco_xr/show_version"),
        ("huawei_vrp", "huawei_vrp/display_version"),
        ("juniper_junos", "juniper_junos/show_version"),
        ("arista_eos", "arista_eos/show_version"),
        ("ruckus_icx", "brocade_fastiron/show_version"),
        ("cisco_asa", "cisco_asa/show_version"),
    ] {
        let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
        let files = std::fs::read_dir(repo().join("resources/templates/tests").join(dir)).unwrap();
        for file in files.filter_map(|e| e.ok()).map(|e| e.path()) {
            if file.extension().is_none_or(|x| x != "raw") {
                continue;
            }
            let raw = std::fs::read_to_string(&file).unwrap();
            let command = catalog
                .commands
                .iter()
                .find(|c| c.cmd.ends_with(" version"))
                .unwrap_or_else(|| panic!("{os} asks its version"));
            let mut step = corelens_collect::reply::step_of(command);
            if !step.parser.starts_with("textfsm:") && !step.parser.starts_with("reader:") {
                step.parser = command.shadow.clone().expect("a template beside the JSON");
            }
            let read = corelens_collect::reply::rows_from_reply(&step, &raw, catalog, &options);
            let collector = read
                .rows
                .iter()
                .find_map(|r| r.columns.get("model"))
                .and_then(|m| corelens_discover::model::written(m));
            let classic = corelens_discover::deviceinfo::from_answers("", "", &raw, &[]).model;
            if let (Some(a), Some(b)) = (&collector, &classic) {
                compared += 1;
                if a != b {
                    wrong.push(format!("{}: {a:?} and {b:?}", file.display()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(compared >= 20, "only {compared} captures were compared");
}
