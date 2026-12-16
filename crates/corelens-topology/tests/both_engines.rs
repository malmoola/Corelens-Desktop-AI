//! One firewall's replies read by both engines: the classic crawl, over a
//! session to a simulated device that answers with them, and a collection,
//! through the catalog's readers and the builder. What each hands the page
//! about the same replies is compared: the hosts behind the firewall, the
//! way out, and the next hops of the default route.
//!
//! The replies are the crawl's own test site (`fixtures/fortigate_site`
//! and the FortiGate replies of `fixtures/fortios76`): the layouts of a
//! FortiGate 60F, every name, address, MAC and serial invented. Each engine
//! reads the replies it has a command for. The device store is the crawl's
//! alone (a collection asks for `diagnose user device list` in its place,
//! which the site has no reply to), so it is left out here and both read
//! the hosts from the lease list and the ARP table.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use corelens_catalog::textfsm::Engine;
use corelens_collect::capabilities::role_hint;
use corelens_collect::reply::{rows_from_reply, step_of};
use corelens_collect::run::RunOptions;
use corelens_collect::tables::{across_commands, Normalised};
use corelens_discover::crawl::{crawl_from, CrawlOptions, CrawledDevice};
use corelens_discover::filter::DiscoveryFilter;
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Secret, SshOptions};
use corelens_discover::types::Neighbor;
use corelens_sim::network::slug;
use corelens_sim::{Network, Simulator};
use corelens_topology::*;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// The address the site's own replies give the firewall's `lan` interface.
const FIREWALL: &str = "127.0.0.2";
const NAME: &str = "LAB-FGT-HQ";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture(folder: &str, file: &str) -> String {
    let path = repo()
        .join("crates/corelens-discover/fixtures")
        .join(folder)
        .join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every command the firewall answers, with its reply.
fn replies() -> Vec<(&'static str, String)> {
    let table = fixture(
        "fortios76",
        "get_router_info_routing_table_all_fortigate.txt",
    );
    vec![
        (
            "get system status",
            // Under the name the session's prompt gives it.
            fixture("fortios76", "get_system_status_fortigate.txt")
                .replace("Hostname: LAB-FGT\n", &format!("Hostname: {NAME}\n")),
        ),
        (
            "get router info routing-table details 0.0.0.0",
            table.clone(),
        ),
        ("get router info routing-table all", table),
        (
            "get system interface",
            fixture("fortigate_site", "get_system_interface.txt"),
        ),
        (
            "get system arp",
            // The site's ARP table and the lab's routing table are two
            // captures: here they name one interface for the provider's
            // router, as one device's two tables do.
            fixture("fortigate_site", "get_system_arp.txt")
                .replace("00:00:5e:00:01:6b wan1\n", "00:00:5e:00:01:6b wan2\n"),
        ),
        (
            "show switch-controller managed-switch",
            fixture(
                "fortigate_site",
                "show_switch_controller_managed_switch.txt",
            ),
        ),
        (
            "get wireless-controller wtp-status",
            fixture("fortigate_site", "get_wireless_controller_wtp_status.txt"),
        ),
        (
            "execute dhcp lease-list",
            fixture("fortigate_site", "execute_dhcp_lease_list.txt"),
        ),
        (
            "diagnose wireless-controller wlac -c wtp",
            fixture(
                "fortigate_site",
                "diagnose_wireless_controller_wlac_c_wtp.txt",
            ),
        ),
        (
            "diagnose wireless-controller wlac -d sta",
            fixture(
                "fortigate_site",
                "diagnose_wireless_controller_wlac_d_sta.txt",
            ),
        ),
        (
            "show system virtual-switch",
            fixture("fortigate_site", "show_system_virtual_switch.txt"),
        ),
        (
            "diagnose netlink aggregate list",
            fixture("fortigate_site", "diagnose_netlink_aggregate_list.txt"),
        ),
        (
            "diagnose netlink aggregate name Fortilink",
            fixture(
                "fortigate_site",
                "diagnose_netlink_aggregate_name_fortilink.txt",
            ),
        ),
    ]
}

/// The firewall as a classic crawl hands it over, with what the crawl saw
/// and did not log in to.
async fn crawled() -> (CrawledDevice, Vec<Neighbor>) {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "both-engines-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let folder = root.join(NAME.to_lowercase());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        root.join("network.yaml"),
        format!(
            "name: both-engines\nsource: authored\nlogin: {{username: sim, password: not-a-real-password}}\ndevices:\n  - {{name: {NAME}, address: {FIREWALL}, platform: fortios}}\n"
        ),
    )
    .unwrap();
    for (command, reply) in replies() {
        std::fs::write(folder.join(format!("{}.txt", slug(command))), reply).unwrap();
    }
    let network = Network::load(&root).unwrap_or_else(|e| panic!("{e}"));
    let sim = Simulator::start(&network, None, 0).await.unwrap();
    let (tx, mut rx) = mpsc::channel(4096);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let options = CrawlOptions {
        filter: DiscoveryFilter {
            // Nothing but the firewall is there to answer.
            subnets: vec![corelens_probe::sweep::parse_cidr(&format!("{FIREWALL}/32")).unwrap()],
            ..Default::default()
        },
        ssh: SshOptions {
            port: sim.port(),
            connect_timeout: Duration::from_secs(5),
            auth_timeout: Duration::from_secs(10),
            command_timeout: Duration::from_secs(20),
            ..SshOptions::default()
        },
        retries: 0,
        ..Default::default()
    };
    let result = crawl_from(
        &[FIREWALL.to_string()],
        Credentials {
            username: "sim".into(),
            password: Secret::new("not-a-real-password"),
            enable_password: None,
        },
        options,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        tx,
        CancellationToken::new(),
    )
    .await;
    drain.abort();
    sim.stop();
    let _ = std::fs::remove_dir_all(&root);
    let firewall = result
        .devices
        .iter()
        .find(|d| d.address == FIREWALL)
        .unwrap_or_else(|| panic!("the firewall was not reached: {:?}", result.failures))
        .clone();
    (firewall, result.not_visited)
}

/// The firewall as a collection hands it over: the same replies through
/// the catalog's readers into table rows, the builder, and the view the
/// page is given.
fn collected() -> (CrawledDevice, Vec<Neighbor>) {
    let catalog =
        corelens_catalog::load::load_file(&repo().join("resources/catalog/fortios.yaml")).unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..Default::default()
    };
    let mut version_text = String::new();
    let mut stored: Vec<(String, Normalised)> = Vec::new();
    for (command, reply) in replies() {
        // A reply the catalog has no command for is one a collection
        // never asks for.
        let Some(asked) = catalog
            .commands
            .iter()
            .find(|c| c.cmd == command && c.ssh_parser() != "none")
        else {
            continue;
        };
        if command == "get system status" {
            version_text = reply.clone();
        }
        let mut step = step_of(asked);
        step.parser = asked.ssh_parser().to_string();
        let read = rows_from_reply(&step, &reply, &catalog, &options);
        assert_eq!(
            read.outcome.status, "ok",
            "{command}: {:?}",
            read.outcome.error
        );
        stored.extend(read.rows.into_iter().map(|n| (step.id.clone(), n)));
    }
    across_commands(&mut stored, |s| s.as_str());
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (command, n) in stored {
        tables.entry(n.table).or_default().push(Row {
            command,
            columns: n.columns,
            extra: n.extra,
            at: None,
        });
    }
    let graph = build(&[DeviceIn {
        device_id: "fw".into(),
        host: FIREWALL.into(),
        os: Some(catalog.os.clone()),
        role: Some(role_hint(&catalog, &version_text)).filter(|r| r != "unknown"),
        prompt: format!("{NAME} # "),
        version_text,
        tables,
    }]);
    let view = crawl_view::view_with(
        &graph,
        &crawl_view::ViewOptions {
            seeds: vec![FIREWALL.to_string()],
            ..Default::default()
        },
    );
    let firewall = view
        .devices
        .iter()
        .find(|d| d.address == FIREWALL)
        .unwrap_or_else(|| panic!("no firewall among {:?}", view.devices))
        .clone();
    (firewall, view.not_visited)
}

/// Where each host is, as the page reads it: the place, the kind of
/// place, its address and the access point a wireless client is on.
fn hosts(device: &CrawledDevice) -> Vec<Value> {
    let sent = serde_json::to_value(device).unwrap();
    let mut out: Vec<Value> = sent["attached"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            json!({
                "mac": a["mac"],
                "port": a["port"],
                "portKind": a["portKind"],
                "address": a["address"],
                "portPopulation": a["portPopulation"],
                "accessPoint": a.get("accessPoint").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    out.sort_by_key(|h| h["mac"].as_str().unwrap_or_default().to_string());
    out
}

/// The neighbour a default route made, whole, as it is sent to the page.
fn way_out(neighbors: &[Neighbor]) -> Value {
    let found: Vec<&Neighbor> = neighbors
        .iter()
        .filter(|n| n.discovered_by == corelens_discover::types::Protocol::DefaultRoute)
        .collect();
    assert_eq!(found.len(), 1, "{neighbors:#?}");
    serde_json::to_value(found[0]).unwrap()
}

/// The hosts a firewall serves are the same hosts in the same places
/// whichever engine read its lease list and its ARP table: a host both
/// tables have, a host only the lease list has, on the interface it was
/// given its lease on; a wireless client on its network's interface, with
/// the access point it is on by that access point's own name, a client
/// only the wireless controller's station list has among them. The
/// switches, access points and routers the same replies name are devices,
/// and no engine lists one as a host.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn both_engines_list_the_same_hosts_behind_a_firewall() {
    let (crawl, _) = crawled().await;
    let (collection, _) = collected();
    let wired = |mac: &str, address: &str| {
        json!({
            "mac": mac, "port": "lan", "portKind": "l3_interface",
            "address": address, "portPopulation": 0, "accessPoint": null,
        })
    };
    let wireless = |mac: &str, port: &str, address: &str, ap: Value| {
        json!({
            "mac": mac, "port": port, "portKind": "ssid",
            "address": address, "portPopulation": 0, "accessPoint": ap,
        })
    };
    let lobby = || json!("LAB-AP-LOBBY");
    let expected = vec![
        wireless("025e00000021", "guest-wifi", "198.51.100.21", lobby()),
        // In the lease list alone: no ARP entry.
        wireless("025e00000022", "guest-wifi", "198.51.100.22", lobby()),
        // In the controller's station list alone: its access point is the
        // one whose radio the BSSIDs of its AP number belong to.
        wireless(
            "025e00000023",
            "guest-wifi",
            "198.51.100.23",
            json!("LAB-AP-YARD"),
        ),
        wired("025e00000031", "192.0.2.31"),
        // In the lease list alone.
        wired("025e00000032", "192.0.2.32"),
        // On an access point the controller does not list.
        wireless("025e00000035", "staff-wifi", "203.0.113.9", Value::Null),
    ];
    assert_eq!(hosts(&crawl), expected, "the classic crawl");
    assert_eq!(hosts(&collection), expected, "the collection");
}

/// The provider's router a default route leaves by is one neighbour in one
/// shape from both engines, field for field: known by its address alone,
/// which is no management address, a router found by the default route on
/// the interface the firewall's ARP table has it on, and listed the same
/// among what was seen and not logged in to. Both give every next hop of
/// the default route, the first the one the device is known by, each with
/// its own interface.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn both_engines_hand_over_the_same_way_out() {
    let (crawl, crawl_unvisited) = crawled().await;
    let (collection, collection_unvisited) = collected();
    let by_crawl = way_out(&crawl.neighbors);
    assert_eq!(by_crawl["shortName"], "203.0.113.1");
    assert_eq!(
        by_crawl["addresses"],
        json!([{ "ip": "203.0.113.1", "interface": null, "isManagement": false }])
    );
    assert_eq!(by_crawl["localInterface"], "wan2");
    let by_collection = way_out(&collection.neighbors);
    let (a, b) = (
        by_crawl.as_object().unwrap(),
        by_collection.as_object().unwrap(),
    );
    let mut fields: Vec<&String> = a.keys().chain(b.keys()).collect();
    fields.sort();
    fields.dedup();
    for field in fields {
        assert_eq!(a.get(field), b.get(field), "the way out's {field}");
    }
    assert_eq!(
        way_out(&crawl_unvisited),
        way_out(&collection_unvisited),
        "among what was not logged in to"
    );
    let sent = |d: &CrawledDevice| serde_json::to_value(d).unwrap();
    let (crawl, collection) = (sent(&crawl), sent(&collection));
    assert_eq!(crawl["defaultNextHop"], "203.0.113.1");
    assert_eq!(
        crawl["defaultNextHops"],
        json!([
            { "address": "203.0.113.1", "interface": "wan2" },
            { "address": "198.51.100.1", "interface": "wan1" },
        ])
    );
    for field in ["defaultNextHop", "defaultNextHops"] {
        assert_eq!(crawl[field], collection[field], "{field}");
    }
}

/// Which of the firewall's ports are one interface, as the crawl hands it
/// over: the hardware switch `internal` and its five ports, and the
/// FortiLink aggregate over `b`, down, which is a bundle like any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_crawl_knows_the_firewall_s_hardware_switch_and_aggregate() {
    let (crawl, _) = crawled().await;
    let sent = serde_json::to_value(&crawl).unwrap();
    assert_eq!(
        sent["portGroups"],
        json!([
            {"name": "internal", "kind": "hardware-switch", "up": null, "lacpMode": null,
             "members": [
                {"port": "a", "up": null}, {"port": "internal1", "up": null},
                {"port": "internal2", "up": null}, {"port": "internal3", "up": null},
                {"port": "internal4", "up": null}]},
            {"name": "Fortilink", "kind": "aggregate", "up": false, "lacpMode": "static",
             "members": [{"port": "b", "up": false}]},
        ])
    );
    assert!(
        crawl
            .port_channels
            .iter()
            .any(|p| p.name == "Fortilink" && p.members == ["b"] && p.protocol == "-"),
        "{:?}",
        crawl.port_channels
    );
}
