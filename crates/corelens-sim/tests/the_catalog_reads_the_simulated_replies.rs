//! Each simulated reply read the way the collector reads it — the
//! catalog's parser for that command (TextFSM through the Rust engine, a
//! Corelens reader, JSON or XML), then the table normaliser — with no device
//! and no sidecar. What a network says must become the facts it means.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::textfsm::{also_from_index, Engine};
use corelens_catalog::{load_dir, Catalog};
use corelens_collect::tables::{normalise_all, rows_from_json, rows_from_xml, Normalised};
use corelens_sim::network::slug;
use corelens_sim::Network;
use serde_json::Value;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Reader {
    catalogs: Vec<Catalog>,
    engine: Engine,
    also: BTreeMap<String, Vec<String>>,
}

impl Reader {
    fn new() -> Reader {
        let ntc = repo().join("resources/templates/ntc");
        Reader { catalogs: load_dir(&repo().join("resources/catalog")).unwrap(), engine: Engine::new(&ntc), also: also_from_index(&ntc).unwrap_or_default() }
    }

    /// The facts `command`'s reply on `device` becomes, under `os`'s catalog.
    fn facts(&self, os: &str, command: &str, raw: &str) -> Vec<Normalised> {
        let catalog = self.catalogs.iter().find(|c| c.os == os).unwrap_or_else(|| panic!("no catalog {os}"));
        let cmd = catalog.commands.iter().find(|c| c.cmd == command).unwrap_or_else(|| panic!("{os} has no `{command}`"));
        let parser = cmd.parser.to_string();
        let rows: Vec<Value> = if let Some(t) = parser.strip_prefix("textfsm:") {
            let also = self.also.get(t).cloned().unwrap_or_default();
            self.engine.parse(t, &also, raw).unwrap_or_else(|e| panic!("{os} `{command}`: {e}")).into_iter().map(Value::Object).collect()
        } else if let Some(r) = parser.strip_prefix("reader:") {
            corelens_collect::readers::read(r, raw).unwrap_or_else(|e| panic!("{os} `{command}`: {e}"))
        } else if parser == "json" {
            rows_from_json(&serde_json::from_str(raw).unwrap())
        } else if parser == "xml" {
            rows_from_xml(raw).unwrap_or_default()
        } else {
            Vec::new()
        };
        normalise_all(&cmd.feeds, &rows)
    }
}

fn reply<'a>(net: &'a Network, device: &str, command: &str) -> &'a str {
    net.device(device).unwrap().replies.get(&slug(command)).unwrap_or_else(|| panic!("{device} has no `{command}`"))
}

fn campus() -> Network {
    Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/campus")).unwrap()
}

fn trunk_rows(facts: &[Normalised]) -> BTreeMap<String, BTreeMap<String, String>> {
    facts.iter().filter(|n| n.table == "trunk").map(|n| (n.columns.get("interface").cloned().unwrap_or_default(), n.columns.clone())).collect()
}

#[test]
fn an_ios_trunk_s_allowed_and_native_vlans_are_facts() {
    let reader = Reader::new();
    let net = campus();
    let facts = reader.facts("cisco_ios", "show interfaces trunk", reply(&net, "DIST-1", "show interfaces trunk"));
    let trunks = trunk_rows(&facts);
    let po13 = trunks.get("Po13").unwrap_or_else(|| panic!("no Po13 among {:?}", trunks.keys().collect::<Vec<_>>()));
    assert_eq!(po13.get("native_vlan").map(String::as_str), Some("1"));
    assert_eq!(po13.get("allowed_vlans").map(String::as_str), Some("10,20,30,99"));
    assert_eq!(po13.get("status").map(String::as_str), Some("trunking"));

    // The fault the campus scenario lays over it is in the facts.
    let faulty = net.with(&net.scenario("vlan-missing-on-trunk").unwrap()).unwrap();
    let facts = reader.facts("cisco_ios", "show interfaces trunk", reply(&faulty, "DIST-1", "show interfaces trunk"));
    assert_eq!(trunk_rows(&facts)["Po13"].get("allowed_vlans").map(String::as_str), Some("10,20,99"));
}

#[test]
fn an_ios_lldp_neighbour_s_port_is_its_port_id_not_its_description() {
    let reader = Reader::new();
    let net = campus();
    let facts = reader.facts("cisco_ios", "show lldp neighbors detail", reply(&net, "ACC-1", "show lldp neighbors detail"));
    let core1 = facts
        .iter()
        .find(|n| n.table == "neighbor" && n.columns.get("local_if").map(String::as_str) == Some("Gi1/0/47"))
        .unwrap_or_else(|| panic!("no neighbour on Gi1/0/47: {:?}", facts.iter().map(|n| &n.columns).collect::<Vec<_>>()));
    assert_eq!(core1.columns.get("rem_port_id").map(String::as_str), Some("Gi0/0"), "{:?}", core1.columns);
    assert_eq!(core1.columns.get("rem_sysname").map(String::as_str), Some("CORE-1"));
}

fn fabric() -> Network {
    Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/fabric")).unwrap()
}

#[test]
fn an_nx_os_switch_s_name_model_version_and_serial_come_from_its_json_version() {
    let reader = Reader::new();
    let net = fabric();
    let facts = reader.facts("cisco_nxos", "show version", reply(&net, "LEAF-1", "show version | json"));
    let device: Vec<&Normalised> = facts.iter().filter(|n| n.table == "device" && n.columns.contains_key("hostname")).collect();
    assert!(!device.is_empty(), "no device row with a name: {:?}", facts.iter().map(|n| &n.columns).collect::<Vec<_>>());
    let d = &device[0].columns;
    assert_eq!(d.get("hostname").map(String::as_str), Some("LEAF-1"), "{d:?}");
    assert!(d.get("os_version").is_some_and(|v| v.contains("10.3")), "{d:?}");
    assert_eq!(d.get("serial").map(String::as_str), Some("FAKE93180L1"), "{d:?}");
}

fn first<'a>(facts: &'a [Normalised], table: &str) -> &'a BTreeMap<String, String> {
    &facts.iter().find(|n| n.table == table).unwrap_or_else(|| panic!("no {table} row: {:?}", facts.iter().map(|n| (&n.table, &n.columns)).collect::<Vec<_>>())).columns
}

#[test]
fn nx_os_json_mac_ospf_and_cdp_rows_have_their_columns() {
    let reader = Reader::new();
    let net = fabric();
    let mac = reader.facts("cisco_nxos", "show mac address-table", reply(&net, "LEAF-1", "show mac address-table | json"));
    let m = first(&mac, "mac_table");
    for c in ["mac", "interface", "vlan"] {
        assert!(m.get(c).is_some_and(|v| !v.is_empty()), "mac_table lacks {c}: {m:?}");
    }
    let ospf = reader.facts("cisco_nxos", "show ip ospf neighbors vrf all", reply(&net, "LEAF-1", "show ip ospf neighbors vrf all | json"));
    let o = first(&ospf, "routing_neighbor");
    for c in ["neighbor_id", "neighbor_ip", "local_if", "state"] {
        assert!(o.get(c).is_some_and(|v| !v.is_empty()), "routing_neighbor lacks {c}: {o:?}");
    }
    let cdp = reader.facts("cisco_nxos", "show cdp neighbors detail", reply(&net, "LEAF-1", "show cdp neighbors detail | json"));
    let n = first(&cdp, "neighbor");
    for c in ["local_if", "rem_port_id", "rem_mgmt_ip", "rem_sysname"] {
        assert!(n.get(c).is_some_and(|v| !v.is_empty()), "neighbor lacks {c}: {n:?}");
    }
    assert_ne!(n.get("local_if"), n.get("rem_port_id"), "the local port is not the far one: {n:?}");
}
