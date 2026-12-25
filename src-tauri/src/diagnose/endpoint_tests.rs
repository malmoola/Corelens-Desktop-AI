//! Which device an address given as the end of a path means, by what the
//! last diagnosis of the project read.

use corelens_diagnose::model::Report;
use serde_json::json;

use super::*;

/// The tables a device's playbook filled: `(table, its rows)`.
type Tables = Value;

fn read(tables: Tables) -> Report {
    Report {
        tables: serde_json::from_value(tables).unwrap(),
        ..super::plan_order_tests::report_as("earlier", Vec::new())
    }
}

fn drawn(names: &[(&str, &str)]) -> Vec<project::Device> {
    let nodes: Vec<Value> = names
        .iter()
        .map(|(name, address)| {
            json!({ "id": name, "type": "device", "position": { "x": 0, "y": 0 }, "data": {
                "label": name,
                "addresses": [{ "label": "mgmt", "address": address, "isPrimary": true }]
            } })
        })
        .collect();
    project::devices(&json!({ "pages": [{ "name": "Page 1", "nodes": nodes, "edges": [] }] }))
}

/// A router drawn with the one address it is managed on, cabled to an
/// access port: its ARP table lists its own address, and the switch learns
/// its MAC address as it would a host's.
fn a_router_on_an_access_port(hears_it: bool) -> Report {
    let heard = if hears_it {
        json!([{ "local_port": "GigabitEthernet1/0/1", "remote": "R1.example.net", "remote_port": "GigabitEthernet0/1", "capabilities": "Router Switch IGMP" }])
    } else {
        json!([])
    };
    read(json!({
        "R1": {
            "ip_interfaces": [
                { "interface": "GigabitEthernet0/0", "ip": "198.51.100.1", "prefix_length": "24" },
                { "interface": "GigabitEthernet0/1", "ip": "192.0.2.1", "prefix_length": "24" }
            ],
            "arp": [{ "ip": "192.0.2.1", "mac": "0200.5e00.0001", "interface": "GigabitEthernet0/1" }]
        },
        "SW1": {
            "interfaces": [{ "port": "Gi1/0/1", "status": "up" }],
            "switchport": [{ "port": "Gi1/0/1", "mode": "static access", "access_vlan": "10" }],
            "mac_table": [{ "mac": "0200.5e00.0001", "vlan": "10", "port": "Gi1/0/1" }],
            "neighbors": heard
        }
    }))
}

#[test]
fn a_router_s_other_address_is_the_router_and_not_a_host_beside_it() {
    let all = drawn(&[("R1", "198.51.100.1"), ("SW1", "198.51.100.2")]);
    for hears_it in [false, true] {
        let r = a_router_on_an_access_port(hears_it);
        let end = endpoint(&all, &[], Some(&r), "192.0.2.1", false).unwrap();
        assert_eq!(end.device.label(), "R1", "CDP: {hears_it}");
        assert!(end.at.is_none() && end.host.is_none(), "CDP: {hears_it}");
    }
}

/// A host behind a small switch nobody read, on an access port: the path
/// begins at that port, which is not said to be the host's.
#[test]
fn a_host_behind_an_unread_switch_begins_at_the_port_that_leads_to_it() {
    let all = drawn(&[("ACC-1", "198.51.100.3"), ("GW-1", "198.51.100.1")]);
    let r = read(json!({
        "GW-1": { "arp": [{ "ip": "10.30.0.40", "mac": "0200.5e00.0040", "interface": "Vlan30" }] },
        "ACC-1": {
            "interfaces": [{ "port": "Gi1/0/24", "status": "up" }],
            "switchport": [{ "port": "Gi1/0/24", "mode": "static access", "access_vlan": "30" }],
            "mac_table": [{ "mac": "0200.5e00.0040", "vlan": "30", "port": "Gi1/0/24" }],
            "neighbors": [{ "local_port": "GigabitEthernet1/0/24", "remote": "SW-MINI", "remote_port": "GigabitEthernet0/1", "platform": "cisco WS-C2960C-8TC-L", "capabilities": "Switch IGMP" }]
        }
    }));
    let end = endpoint(&all, &[], Some(&r), "10.30.0.40", true).unwrap();
    assert_eq!(
        (end.device.label(), end.at.map(|a| a.port)),
        ("ACC-1", Some("Gi1/0/24".to_string()))
    );
    let mut plan = PathPlan {
        hosts: end.host.into_iter().collect(),
        ..Default::default()
    };
    let none = Default::default();
    let said = corelens_diagnose::host::settle(
        &mut plan,
        &corelens_diagnose::host::Read {
            tables: &none,
            sources: &BTreeMap::new(),
            links: &[],
        },
    );
    assert!(said.is_empty(), "{said:?}");
    assert!(
        plan.open_ends[0].contains("leads to SW-MINI. That switch was not checked."),
        "{:?}",
        plan.open_ends
    );
}
