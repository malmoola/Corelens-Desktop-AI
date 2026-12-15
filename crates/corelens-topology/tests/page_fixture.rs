//! The collection's view the page's own tests read
//! (`src/lib/fixtures/collection-view.json`) is what the builder really
//! writes for one small network: a firewall cabled to a switch over LLDP,
//! with a default route to a public next hop its ARP table has on `wan1`,
//! a switch it manages over FortiLink and an access point only its
//! controller lists. Rows as a collection stores them; invented names,
//! documentation addresses and locally administered MACs only.

use std::collections::BTreeMap;

use corelens_topology::*;

fn row(command: &str, cols: &[(&str, &str)]) -> Row {
    Row {
        command: command.into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: Default::default(),
        at: None,
    }
}

fn device(id: &str, host: &str, os: &str, role: &str, tables: Vec<(&str, Vec<Row>)>) -> DeviceIn {
    let mut t: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (name, rows) in tables {
        t.entry(name.to_string()).or_default().extend(rows);
    }
    DeviceIn {
        device_id: id.into(),
        host: host.into(),
        os: Some(os.into()),
        role: Some(role.into()),
        prompt: String::new(),
        version_text: String::new(),
        tables: t,
    }
}

/// The page reads this file in `src/lib/collectionView.test.ts` and
/// `src/lib/collectionGraph.test.ts`, so what the page is tested on is
/// what the builder and its view really write. Rewritten with
/// `UPDATE_VIEW_FIXTURE=1`; otherwise a drift fails here.
#[test]
fn the_pages_fixture_is_what_the_builder_writes() {
    let fw = device(
        "fw",
        "192.0.2.1",
        "fortios",
        "firewall",
        vec![
            (
                "device",
                vec![row(
                    "get_system_status",
                    &[
                        ("hostname", "FW-A"),
                        ("model", "FortiGate-40F"),
                        ("serial", "FAKEFW000001"),
                    ],
                )],
            ),
            (
                "interface",
                ["lan", "lan2", "wan1"]
                    .iter()
                    .map(|n| row("get_system_interface", &[("name", n)]))
                    .collect(),
            ),
            (
                "ip_address",
                vec![
                    row(
                        "get_system_interface",
                        &[
                            ("interface", "lan"),
                            ("ip", "192.0.2.1"),
                            ("prefixlen", "24"),
                        ],
                    ),
                    row(
                        "get_system_interface",
                        &[
                            ("interface", "wan1"),
                            ("ip", "203.0.113.2"),
                            ("prefixlen", "30"),
                        ],
                    ),
                ],
            ),
            (
                "arp",
                vec![row(
                    "get_system_arp",
                    &[
                        ("ip", "203.0.113.1"),
                        ("mac", "02:5e:00:00:99:01"),
                        ("interface", "wan1"),
                    ],
                )],
            ),
            (
                "route",
                vec![row(
                    "get_router_info_routing_table_all",
                    &[
                        ("prefix", "0.0.0.0/0"),
                        ("next_hop", "203.0.113.1"),
                        ("interface", "wan1"),
                        ("proto", "S"),
                    ],
                )],
            ),
            (
                "neighbor",
                vec![row(
                    "execute_switch_controller_get_conn_status",
                    &[
                        ("proto", "fortilink"),
                        ("rem_sysname", "FSWFAKE0000001"),
                        ("rem_mgmt_ip", "192.0.2.203"),
                        ("local_if", "fortilink"),
                    ],
                )],
            ),
            (
                "ap",
                vec![row(
                    "get_wireless_controller_wtp_status",
                    &[
                        ("ap_name", "AP-EAST"),
                        ("ap_ip", "192.0.2.51"),
                        ("ap_mac", "02:5e:00:00:c5:10"),
                    ],
                )],
            ),
        ],
    );
    let sw = device(
        "c1",
        "192.0.2.7",
        "cisco_ios",
        "switch",
        vec![
            (
                "device",
                vec![row(
                    "show_version",
                    &[
                        ("hostname", "SW-C"),
                        ("serial", "FAKE0000C01"),
                        ("base_mac", "025e.0000.c780"),
                    ],
                )],
            ),
            (
                "interface",
                (1..=4)
                    .map(|i| {
                        row(
                            "show_interfaces",
                            &[("name", &format!("GigabitEthernet0/{i}"))],
                        )
                    })
                    .collect(),
            ),
            (
                "neighbor",
                vec![row(
                    "show_lldp_neighbors_detail",
                    &[
                        ("local_if", "GigabitEthernet0/1"),
                        ("proto", "lldp"),
                        ("rem_sysname", "FW-A"),
                        ("rem_port_id", "lan2"),
                    ],
                )],
            ),
        ],
    );
    let g = build(&[fw, sw]);
    let v = crawl_view::view_with(
        &g,
        &crawl_view::ViewOptions {
            seeds: vec!["192.0.2.1".into()],
            ..Default::default()
        },
    );
    let out = serde_json::json!({
        "crawlRunId": "topo-col-view",
        "devices": v.devices,
        "notVisited": v.not_visited,
        "graph": g,
    });
    let json = format!("{}\n", serde_json::to_string_pretty(&out).unwrap());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../src/lib/fixtures/collection-view.json");
    if std::env::var("UPDATE_VIEW_FIXTURE").is_ok() {
        std::fs::write(&path, &json).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        json,
        "rerun with UPDATE_VIEW_FIXTURE=1 and check the page's types"
    );
}
