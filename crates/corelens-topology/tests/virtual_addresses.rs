//! What each device of the simulated networks answers for that is nobody's
//! own, as the review screen is handed it: the gateway of each user subnet
//! is a redundancy group's virtual address, and a register that is not told
//! so offers it as the subnet's first free one.

use std::collections::BTreeMap;

use corelens_topology::crawl_view::view;
use corelens_topology::{build, Row};
use serde_json::json;

#[path = "../../corelens-path/tests/common/mod.rs"]
mod common;

/// Each device's virtual addresses, a line each: `address[-last] kind group
/// interface name`, one only heard in an ARP table marked `heard`.
fn listed(devices: &[corelens_topology::DeviceIn]) -> BTreeMap<String, Vec<String>> {
    view(&build(devices))
        .devices
        .into_iter()
        .map(|d| {
            let lines = d.details.virtual_addresses.iter().map(|v| {
                let mut line = v.address.clone();
                if let Some(to) = &v.to {
                    line.push_str(&format!("-{to}"));
                }
                line.push_str(&format!(" {}", v.kind));
                for word in [&v.group, &v.interface, &v.name].into_iter().flatten() {
                    line.push_str(&format!(" {word}"));
                }
                if !v.own {
                    line.push_str(" heard");
                }
                line
            });
            (d.hostname.clone(), lines.collect())
        })
        .collect()
}

fn network(name: &str) -> BTreeMap<String, Vec<String>> {
    listed(&common::collected(&common::network(name)))
}

#[test]
fn both_members_of_a_gateway_group_say_its_virtual_address() {
    let campus = network("campus");
    let groups = [
        "10.10.0.1 hsrp 10 Vlan10",
        "10.20.0.1 hsrp 20 Vlan20",
        "10.255.1.254 hsrp 99 Vlan99",
        "10.30.0.1 hsrp 30 Vlan30",
    ];
    for dist in ["DIST-1", "DIST-2"] {
        for g in groups {
            assert!(
                campus[dist].iter().any(|l| l == g),
                "{dist} has no {g}: {:?}",
                campus[dist]
            );
        }
        assert!(campus[dist].iter().all(|l| !l.ends_with("heard")));
    }
}

#[test]
fn the_gateway_every_leaf_answers_as_is_an_anycast_one() {
    let fabric = network("fabric");
    for leaf in ["LEAF-1", "LEAF-2"] {
        assert!(
            fabric[leaf].contains(&"10.100.0.1 anycast-gateway Vlan100".to_string()),
            "{leaf}: {:?}",
            fabric[leaf]
        );
    }
    // The spines tunnel nothing and share nothing.
    assert_eq!(fabric["SPINE-1"], Vec::<String>::new());
}

#[test]
fn a_firewall_s_translated_addresses_are_its_own_and_its_interface_s_is_not_one() {
    let palo = network("edge-paloalto");
    let all: Vec<&String> = palo.values().flatten().collect();
    let nat: Vec<&&String> = all.iter().filter(|l| l.contains(" nat")).collect();
    assert!(
        nat.iter().any(|l| **l == "203.0.113.12 nat web-in-dnat")
            && nat.iter().any(|l| **l == "203.0.113.13 nat mail-in-dnat"),
        "{all:?}"
    );
    // The hosts behind the rules, and the outside interface's address.
    for other in ["172.20.60.10", "172.20.60.25", "203.0.113.10 "] {
        assert!(
            !all.iter().any(|l| l.starts_with(other)),
            "{other}: {all:?}"
        );
    }
    let asa = network("site-asa");
    let all: Vec<&String> = asa.values().flatten().collect();
    assert!(
        all.iter().any(|l| l.starts_with("198.51.100.12 nat")),
        "{all:?}"
    );
    // The interface dynamic rules translate to, and an identity rule's networks.
    for other in ["198.51.100.10 ", "10.50.", "10.100.", "10.255."] {
        assert!(
            !all.iter().any(|l| l.starts_with(other)),
            "{other}: {all:?}"
        );
    }
}

#[test]
fn a_virtual_ip_a_pool_and_ios_translations_are_read_from_their_rows() {
    let mut d = common::collected(&common::network("campus"))
        .into_iter()
        .find(|d| d.device_id == "ACC-1")
        .unwrap();
    let row = |columns: &[(&str, &str)], extra: serde_json::Value| Row {
        command: "nat".into(),
        columns: columns
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: extra.as_object().cloned().unwrap(),
        at: None,
    };
    d.tables.insert(
        "nat_rule".into(),
        vec![
            row(
                &[("seq", "WEB-IN"), ("type", "vip static-nat"), ("orig_dst", "203.0.113.10"), ("trans_dst", "192.0.2.10")],
                json!({}),
            ),
            row(
                &[("seq", "LB"), ("type", "vip server-load-balance"), ("orig_dst", "203.0.113.30")],
                json!({}),
            ),
            row(
                &[("seq", "OFF"), ("type", "vip static-nat"), ("orig_dst", "203.0.113.31"), ("trans_dst", "192.0.2.31")],
                json!({"status": "disable"}),
            ),
            row(
                &[("seq", "POOL-1"), ("type", "overload"), ("trans_src", "203.0.113.20")],
                json!({"endip": "203.0.113.21"}),
            ),
            row(
                &[],
                json!({"inside_global_ip": "203.0.113.40", "inside_local_ip": "192.0.2.40", "outside_local_ip": "198.51.100.9", "outside_global_ip": "198.51.100.9"}),
            ),
        ],
    );
    d.tables.insert(
        "arp".into(),
        vec![Row {
            command: "arp".into(),
            columns: [
                ("ip", "192.0.2.1"),
                ("mac", "0000.5e00.0107"),
                ("interface", "Vl99"),
            ]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
            extra: Default::default(),
            at: None,
        }],
    );
    assert_eq!(
        listed(&[d])["ACC-1"],
        [
            "192.0.2.1 vrrp 7 Vlan99 heard",
            "203.0.113.10 vip WEB-IN",
            "203.0.113.20-203.0.113.21 nat POOL-1",
            "203.0.113.30 vip LB",
            "203.0.113.40 nat",
        ]
    );
}

/// The fabric with an address given to an interface of a leaf.
fn fabric_with(extra: &[(&str, &str, &str)]) -> Vec<corelens_topology::DeviceIn> {
    let mut devices = common::collected(&common::network("fabric"));
    for (leaf, interface, ip) in extra {
        let d = devices.iter_mut().find(|d| d.device_id == *leaf).unwrap();
        let mut row = d.rows("ip_address")[0].clone();
        row.extra.clear();
        row.columns = [("interface", *interface), ("ip", *ip), ("prefixlen", "24")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        d.tables.get_mut("ip_address").unwrap().push(row);
    }
    devices
}

/// Two leaves that tunnel VXLAN and were given one address by mistake, on a
/// VLAN that is in no VXLAN segment or on a loopback nothing tunnels to, are
/// at fault: only what the fabric's tables say is shared is called so.
#[test]
fn one_address_on_two_leaves_is_no_gateway_of_the_fabric_unless_it_is_in_a_segment() {
    let devices = fabric_with(&[
        ("LEAF-1", "Vlan99", "192.0.2.21"),
        ("LEAF-2", "Vlan99", "192.0.2.21"),
        ("LEAF-1", "loopback9", "192.0.2.41"),
        ("LEAF-2", "loopback9", "192.0.2.41"),
        // A leaf's own VLAN of another segment, with the gateway's address.
        ("LEAF-3", "Vlan110", "10.100.0.1"),
    ]);
    let graph = build(&devices);
    let holders = |ip: &str| {
        let has = |n: &&corelens_topology::Node| n.addresses.iter().any(|(a, ..)| a == ip);
        graph.nodes.iter().filter(has).count()
    };
    assert_eq!(
        [
            holders("192.0.2.21"),
            holders("192.0.2.41"),
            holders("10.100.0.1")
        ],
        [2, 2, 3]
    );
    let found = listed(&devices);
    for leaf in ["LEAF-1", "LEAF-2"] {
        let lines = &found[leaf];
        assert!(
            !lines.iter().any(|l| l.starts_with("192.0.2.")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l == "10.100.0.1 anycast-gateway Vlan100"),
            "{lines:?}"
        );
    }
    assert!(
        !found["LEAF-3"].iter().any(|l| l.starts_with("10.100.0.1 ")),
        "{found:?}"
    );
}

/// The address the two switches of a pair tunnel from is theirs by design:
/// another leaf tunnels to it, and they are a pair.
#[test]
fn a_pair_s_tunnel_address_is_shared_and_two_leaves_that_are_no_pair_have_a_fault() {
    let both = [
        ("LEAF-1", "loopback1", "192.0.2.12"),
        ("LEAF-2", "loopback1", "192.0.2.12"),
    ];
    let mut devices = fabric_with(&both);
    let far = devices
        .iter_mut()
        .find(|d| d.device_id == "LEAF-3")
        .unwrap();
    let mut peer = far
        .rows("tunnel")
        .iter()
        .find(|r| r.get("remote_ip").is_some())
        .unwrap()
        .clone();
    peer.columns.insert("remote_ip".into(), "192.0.2.12".into());
    far.tables.get_mut("tunnel").unwrap().push(peer);
    let anycast = "192.0.2.12 anycast Loopback1".to_string();
    assert!(!listed(&devices)["LEAF-1"].contains(&anycast));

    let d = devices
        .iter_mut()
        .find(|d| d.device_id == "LEAF-1")
        .unwrap();
    d.tables.entry("ha_pair".into()).or_default().push(Row {
        command: "show_vpc".into(),
        columns: Default::default(),
        extra: json!({ "peer": "10.32.0.12" })
            .as_object()
            .cloned()
            .unwrap(),
        at: None,
    });
    let found = listed(&devices);
    for leaf in ["LEAF-1", "LEAF-2"] {
        assert!(found[leaf].contains(&anycast), "{leaf}: {:?}", found[leaf]);
    }
}

/// A firewall on 198.51.100.0/24 outside and 203.0.113.64/28 in a DMZ, with
/// these rules: the original source, what it becomes, and the rule's type.
fn translating(rules: &[(&str, &str, &str)]) -> Vec<String> {
    let mut asa = common::collected(&common::network("site-asa"));
    let d = &mut asa[0];
    let name = d.device_id.clone();
    let mut on = d.rows("ip_address")[0].clone();
    on.extra.clear();
    on.columns = [
        ("interface", "dmz9"),
        ("ip", "203.0.113.66"),
        ("prefixlen", "28"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    d.tables.get_mut("ip_address").unwrap().push(on);
    let rows = rules
        .iter()
        .map(|(from, to, kind)| Row {
            command: "show_nat_detail".into(),
            columns: [("orig_src", *from), ("trans_src", *to), ("type", *kind)]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
            at: None,
        })
        .collect();
    d.tables.insert("nat_rule".into(), rows);
    let found = listed(&asa);
    let lines = found
        .iter()
        .find(|(n, _)| **n == name)
        .map(|(_, l)| l.clone());
    lines.unwrap_or_else(|| panic!("no {name}: {found:?}"))
}

#[test]
fn a_network_mapped_to_another_is_no_addresses_held_and_a_pool_is_at_any_size() {
    // Overlapping networks across a tunnel, each host as its counterpart.
    assert_eq!(
        translating(&[("10.50.10.0/24", "172.16.1.0/24", "static")]),
        Vec::<String>::new()
    );
    // A host among them is an address held.
    assert_eq!(
        translating(&[(
            "10.50.10.0/24, 10.50.20.9/32",
            "172.16.1.0/24, 192.0.2.9/32",
            "static"
        )]),
        ["192.0.2.9 nat"]
    );
    // The same onto the network the firewall itself is on: it answers there
    // for each of its hosts, and the network and broadcast addresses are no
    // host's.
    assert_eq!(
        translating(&[("10.50.10.64/28", "203.0.113.64/28", "static")]),
        ["203.0.113.65-203.0.113.78 nat"]
    );
    // Hosts that take their address from a pool, as large as the network
    // they are on, smaller, or larger than a /24.
    assert_eq!(
        translating(&[
            ("10.50.10.0/24", "192.0.2.0/24", "dynamic"),
            ("10.50.0.0/16", "198.18.0.0/22", "dynamic"),
            ("10.50.20.0/24", "198.18.8.10-198.18.9.250", "dynamic"),
        ]),
        [
            "192.0.2.0-192.0.2.255 nat",
            "198.18.0.0-198.18.3.255 nat",
            "198.18.8.10-198.18.9.250 nat",
        ]
    );
    // A pool that starts at an address another rule has is still a pool.
    assert_eq!(
        translating(&[
            ("10.50.10.9", "192.0.2.20", "static"),
            ("10.50.10.0/24", "192.0.2.20-192.0.2.30", "dynamic"),
        ]),
        ["192.0.2.20 nat", "192.0.2.20-192.0.2.30 nat"]
    );
}
