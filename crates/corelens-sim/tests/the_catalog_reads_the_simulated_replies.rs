//! Each simulated reply read the way the collector reads it — the
//! catalog's parser for that command (TextFSM through the Rust engine, a
//! Corelens reader, JSON or XML), then the table normaliser — with no device
//! and no session. What a network says must become the facts it means.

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
        Reader {
            catalogs: load_dir(&repo().join("resources/catalog")).unwrap(),
            engine: Engine::new(&ntc),
            also: also_from_index(&ntc).unwrap_or_default(),
        }
    }

    /// The rows `parser` reads from `raw`, or why it cannot.
    fn try_rows(&self, parser: &str, raw: &str) -> Result<Vec<Value>, String> {
        if let Some(t) = parser.strip_prefix("textfsm:") {
            let also = self.also.get(t).cloned().unwrap_or_default();
            corelens_collect::run::parse_with_template(&self.engine, t, &also, raw)
        } else if let Some(r) = parser.strip_prefix("reader:") {
            corelens_collect::readers::read(r, raw).map_err(|e| e.to_string())
        } else if parser == "json" {
            if raw.trim().is_empty() {
                return Ok(Vec::new());
            }
            serde_json::from_str(raw)
                .map(|v| rows_from_json(&v))
                .map_err(|e| e.to_string())
        } else if parser == "xml" {
            rows_from_xml(raw)
        } else {
            Ok(Vec::new())
        }
    }

    /// The facts `command`'s reply on `device` becomes, under `os`'s catalog.
    fn facts(&self, os: &str, command: &str, raw: &str) -> Vec<Normalised> {
        let catalog = self
            .catalogs
            .iter()
            .find(|c| c.os == os)
            .unwrap_or_else(|| panic!("no catalog {os}"));
        let cmd = catalog
            .commands
            .iter()
            .find(|c| c.cmd == command)
            .unwrap_or_else(|| panic!("{os} has no `{command}`"));
        // Read as a collection over SSH reads it.
        let parser = cmd.ssh_parser().to_string();
        let rows: Vec<Value> = if let Some(t) = parser.strip_prefix("textfsm:") {
            let also = self.also.get(t).cloned().unwrap_or_default();
            corelens_collect::run::parse_with_template(&self.engine, t, &also, raw)
                .unwrap_or_else(|e| panic!("{os} `{command}`: {e}"))
        } else if let Some(r) = parser.strip_prefix("reader:") {
            corelens_collect::readers::read(r, raw)
                .unwrap_or_else(|e| panic!("{os} `{command}`: {e}"))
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
    net.device(device)
        .unwrap()
        .reply_to(command)
        .unwrap_or_else(|| panic!("{device} has no `{command}`"))
}

fn campus() -> Network {
    Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/campus")).unwrap()
}

fn trunk_rows(facts: &[Normalised]) -> BTreeMap<String, BTreeMap<String, String>> {
    facts
        .iter()
        .filter(|n| n.table == "trunk")
        .map(|n| {
            (
                n.columns.get("interface").cloned().unwrap_or_default(),
                n.columns.clone(),
            )
        })
        .collect()
}

#[test]
fn an_ios_trunk_s_allowed_and_native_vlans_are_facts() {
    let reader = Reader::new();
    let net = campus();
    let facts = reader.facts(
        "cisco_ios",
        "show interfaces trunk",
        reply(&net, "DIST-1", "show interfaces trunk"),
    );
    let trunks = trunk_rows(&facts);
    let po13 = trunks
        .get("Po13")
        .unwrap_or_else(|| panic!("no Po13 among {:?}", trunks.keys().collect::<Vec<_>>()));
    assert_eq!(po13.get("native_vlan").map(String::as_str), Some("1"));
    assert_eq!(
        po13.get("allowed_vlans").map(String::as_str),
        Some("10,20,30,99")
    );
    assert_eq!(po13.get("status").map(String::as_str), Some("trunking"));

    // The fault the campus scenario lays over it is in the facts.
    let faulty = net
        .with(&net.scenario("vlan-missing-on-trunk").unwrap())
        .unwrap();
    let facts = reader.facts(
        "cisco_ios",
        "show interfaces trunk",
        reply(&faulty, "DIST-1", "show interfaces trunk"),
    );
    assert_eq!(
        trunk_rows(&facts)["Po13"]
            .get("allowed_vlans")
            .map(String::as_str),
        Some("10,20,99")
    );
}

#[test]
fn an_ios_lldp_neighbour_s_port_is_its_port_id_not_its_description() {
    let reader = Reader::new();
    let net = campus();
    let facts = reader.facts(
        "cisco_ios",
        "show lldp neighbors detail",
        reply(&net, "ACC-1", "show lldp neighbors detail"),
    );
    let core1 = facts
        .iter()
        .find(|n| {
            n.table == "neighbor"
                && n.columns.get("local_if").map(String::as_str) == Some("Gi1/0/47")
        })
        .unwrap_or_else(|| {
            panic!(
                "no neighbour on Gi1/0/47: {:?}",
                facts.iter().map(|n| &n.columns).collect::<Vec<_>>()
            )
        });
    assert_eq!(
        core1.columns.get("rem_port_id").map(String::as_str),
        Some("Gi0/0"),
        "{:?}",
        core1.columns
    );
    assert_eq!(
        core1.columns.get("rem_sysname").map(String::as_str),
        Some("CORE-1")
    );
}

fn fabric() -> Network {
    Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/fabric")).unwrap()
}

#[test]
fn an_nx_os_switch_s_name_model_version_and_serial_come_from_its_json_version() {
    let reader = Reader::new();
    let net = fabric();
    let facts = reader.facts(
        "cisco_nxos",
        "show version",
        reply(&net, "LEAF-1", "show version | json"),
    );
    let device: Vec<&Normalised> = facts
        .iter()
        .filter(|n| n.table == "device" && n.columns.contains_key("hostname"))
        .collect();
    assert!(
        !device.is_empty(),
        "no device row with a name: {:?}",
        facts.iter().map(|n| &n.columns).collect::<Vec<_>>()
    );
    let d = &device[0].columns;
    assert_eq!(
        d.get("hostname").map(String::as_str),
        Some("LEAF-1"),
        "{d:?}"
    );
    assert!(
        d.get("os_version").is_some_and(|v| v.contains("10.3")),
        "{d:?}"
    );
    assert_eq!(
        d.get("serial").map(String::as_str),
        Some("FAKE93180L1"),
        "{d:?}"
    );
}

fn first<'a>(facts: &'a [Normalised], table: &str) -> &'a BTreeMap<String, String> {
    &facts
        .iter()
        .find(|n| n.table == table)
        .unwrap_or_else(|| {
            panic!(
                "no {table} row: {:?}",
                facts
                    .iter()
                    .map(|n| (&n.table, &n.columns))
                    .collect::<Vec<_>>()
            )
        })
        .columns
}

#[test]
fn nx_os_json_mac_ospf_and_cdp_rows_have_their_columns() {
    let reader = Reader::new();
    let net = fabric();
    let mac = reader.facts(
        "cisco_nxos",
        "show mac address-table",
        reply(&net, "LEAF-1", "show mac address-table | json"),
    );
    let m = first(&mac, "mac_table");
    for c in ["mac", "interface", "vlan"] {
        assert!(
            m.get(c).is_some_and(|v| !v.is_empty()),
            "mac_table lacks {c}: {m:?}"
        );
    }
    let ospf = reader.facts(
        "cisco_nxos",
        "show ip ospf neighbors vrf all",
        reply(&net, "LEAF-1", "show ip ospf neighbors vrf all | json"),
    );
    let o = first(&ospf, "routing_neighbor");
    for c in ["neighbor_id", "neighbor_ip", "local_if", "state"] {
        assert!(
            o.get(c).is_some_and(|v| !v.is_empty()),
            "routing_neighbor lacks {c}: {o:?}"
        );
    }
    let cdp = reader.facts(
        "cisco_nxos",
        "show cdp neighbors detail",
        reply(&net, "LEAF-1", "show cdp neighbors detail | json"),
    );
    let n = first(&cdp, "neighbor");
    for c in ["local_if", "rem_port_id", "rem_mgmt_ip", "rem_sysname"] {
        assert!(
            n.get(c).is_some_and(|v| !v.is_empty()),
            "neighbor lacks {c}: {n:?}"
        );
    }
    assert_ne!(
        n.get("local_if"),
        n.get("rem_port_id"),
        "the local port is not the far one: {n:?}"
    );
}

fn edge() -> Network {
    Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/edge-paloalto")).unwrap()
}

/// Every table `command` feeds on the firewall, with its rows' columns.
fn pa(reader: &Reader, net: &Network, command: &str) -> Vec<Normalised> {
    reader.facts("panos", command, reply(net, "PA-EDGE-1", command))
}

#[test]
fn a_palo_alto_read_over_ssh_gives_its_facts() {
    let reader = Reader::new();
    let net = edge();
    let d = first(&pa(&reader, &net, "show system info"), "device").clone();
    for c in ["hostname", "model", "serial", "os_version"] {
        assert!(
            d.get(c).is_some_and(|v| !v.is_empty()),
            "device lacks {c}: {d:?}"
        );
    }
    assert_eq!(
        d.get("hostname").map(String::as_str),
        Some("PA-EDGE-1"),
        "{d:?}"
    );
    // A layer-3 firewall learns no MACs: an empty table reads as no rows, not an error.
    assert!(pa(&reader, &net, "show mac all")
        .iter()
        .all(|n| n.table != "mac_table"));
    for (command, table, columns) in [
        ("show interface all", "interface", &["name"][..]),
        ("show routing route", "route", &["prefix", "next_hop"][..]),
        ("show arp all", "arp", &["ip", "mac", "interface"][..]),
        (
            "show running security-policy",
            "fw_policy",
            &["name", "action"][..],
        ),
        (
            "show running nat-policy",
            "nat_rule",
            &["seq", "orig_dst", "trans_dst"][..],
        ),
        (
            "show lldp neighbors all",
            "neighbor",
            &["local_if", "rem_sysname"][..],
        ),
    ] {
        let facts = pa(&reader, &net, command);
        let row = first(&facts, table);
        for c in columns {
            assert!(
                row.get(*c).is_some_and(|v| !v.is_empty()),
                "`{command}` {table} lacks {c}: {row:?}"
            );
        }
    }
}

fn col<'a>(n: &'a Normalised, c: &str) -> Option<&'a str> {
    n.columns.get(c).map(String::as_str)
}

#[test]
fn a_palo_alto_rule_is_named_numbered_and_its_services_are_ports() {
    let reader = Reader::new();
    let net = edge();
    let rules = pa(&reader, &net, "show running security-policy");
    let web = &rules[0];
    assert_eq!(
        col(web, "name"),
        Some("trust-to-internet-web"),
        "{:?}",
        web.columns
    );
    assert_eq!(col(web, "seq"), Some("1"));
    assert_eq!(
        col(web, "services"),
        Some("tcp/443, tcp/80"),
        "{:?}",
        web.columns
    );

    let nat = pa(&reader, &net, "show running nat-policy");
    let dnat = &nat[0];
    assert_eq!(col(dnat, "seq"), Some("1"), "{:?}", dnat.columns);
    assert_eq!(
        dnat.extra.get("name").and_then(|v| v.as_str()),
        Some("web-in-dnat")
    );
    assert_eq!(
        col(dnat, "trans_dst"),
        Some("172.20.60.10"),
        "{:?}",
        dnat.columns
    );
    assert_eq!(col(dnat, "service"), Some("tcp/443"));
    let snat = nat.iter().find(|n| col(n, "seq") == Some("3")).unwrap();
    assert_eq!(
        col(snat, "trans_src"),
        Some("203.0.113.13"),
        "{:?}",
        snat.columns
    );
    assert_eq!(col(snat, "service"), Some("any"));
}

#[test]
fn a_palo_alto_s_lldp_neighbour_has_its_port_and_port_description_and_is_no_routing_neighbour() {
    let reader = Reader::new();
    let net = edge();
    let facts = pa(&reader, &net, "show lldp neighbors all");
    assert!(
        facts.iter().all(|n| n.table != "routing_neighbor"),
        "LLDP is not a routing protocol"
    );
    let n = first(&facts, "neighbor");
    assert_eq!(
        n.get("rem_port_id").map(String::as_str),
        Some("Gi1/0/48"),
        "{n:?}"
    );
    assert_eq!(
        n.get("rem_port_descr").map(String::as_str),
        Some("TO-PA-EDGE-1-ethernet1/2"),
        "{n:?}"
    );
}

/// The firewall's route-based tunnel to HQ, read over SSH: its IKE
/// gateway and IKEv2 SA by the gateway's name, the IPsec tunnel by its
/// own, each with the peer, all up; and in the topology one overlay to
/// the peer, named after the tunnel. A VLAN table with no VLAN in it is
/// no rows and no error.
#[test]
fn a_palo_alto_s_vpn_is_its_ike_gateway_and_its_tunnel_with_the_peer() {
    let reader = Reader::new();
    let net = edge();
    let tunnels = |command: &str| {
        pa(&reader, &net, command)
            .into_iter()
            .filter(|n| n.table == "tunnel")
            .collect::<Vec<_>>()
    };
    let ike = tunnels("show vpn ike-sa");
    assert_eq!(ike.len(), 1, "{ike:#?}");
    assert_eq!(
        (
            col(&ike[0], "name"),
            col(&ike[0], "kind"),
            col(&ike[0], "remote_ip"),
            col(&ike[0], "state")
        ),
        (Some("GW-HQ"), Some("ike"), Some("192.0.2.30"), Some("up"))
    );
    assert_eq!(
        ike[0].extra.get("ike_version").and_then(|v| v.as_str()),
        Some("v2")
    );
    let gw = tunnels("show vpn gateway");
    assert_eq!(
        (
            gw.len(),
            col(&gw[0], "name"),
            col(&gw[0], "local_ip"),
            col(&gw[0], "remote_ip")
        ),
        (1, Some("GW-HQ"), Some("203.0.113.10"), Some("192.0.2.30")),
        "{gw:#?}"
    );
    let flow = tunnels("show vpn flow");
    assert_eq!(
        (
            flow.len(),
            col(&flow[0], "name"),
            col(&flow[0], "state"),
            col(&flow[0], "local_ip"),
            col(&flow[0], "remote_ip")
        ),
        (
            1,
            Some("TUN-HQ"),
            Some("active"),
            Some("203.0.113.10"),
            Some("192.0.2.30")
        ),
        "{flow:#?}"
    );
    let sa = tunnels("show vpn ipsec-sa");
    assert_eq!(
        (
            sa.len(),
            col(&sa[0], "name"),
            col(&sa[0], "state"),
            col(&sa[0], "remote_ip")
        ),
        (1, Some("TUN-HQ"), Some("up"), Some("192.0.2.30")),
        "{sa:#?}"
    );
    let config = tunnels("show vpn tunnel");
    assert_eq!(
        (
            config.len(),
            col(&config[0], "name"),
            config[0].extra.get("gateway").and_then(|v| v.as_str())
        ),
        (1, Some("TUN-HQ"), Some("GW-HQ")),
        "{config:#?}"
    );
    assert!(pa(&reader, &net, "show vlan all").is_empty());

    let g = corelens_topology::build(&collected(&reader, &net));
    let pa_node = g.nodes.iter().find(|n| n.name == "PA-EDGE-1").unwrap();
    let mine: Vec<&corelens_topology::Overlay> =
        g.overlays.iter().filter(|o| o.a == pa_node.id).collect();
    assert_eq!(mine.len(), 1, "one tunnel, one overlay: {mine:#?}");
    assert_eq!(
        (
            mine[0].name.as_deref(),
            mine[0].local_ip.as_deref(),
            mine[0].remote_ip.as_deref(),
            mine[0].kind.as_str()
        ),
        (
            Some("TUN-HQ"),
            Some("203.0.113.10"),
            Some("192.0.2.30"),
            "ipsec"
        )
    );
}

/// The catalog a simulated platform is collected with.
/// fgt-1 collected over SSH with no API token: each `show firewall …`
/// reply, read by the CLI reader, gives the rows the REST reply for the
/// same configuration gives, and so the same facts. The REST replies beside
/// this test are written as Fortinet's REST reference writes them, holding
/// what the simulated configuration holds and the defaults `show` leaves
/// out.
#[test]
fn a_fortigate_s_policy_and_objects_over_ssh_are_the_rest_reply_s_rows() {
    let reader = Reader::new();
    let net =
        Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/branch-fortigate"))
            .unwrap();
    let rest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fgt-1-rest");
    let fortios = reader.catalogs.iter().find(|c| c.os == "fortios").unwrap();
    for (command, file) in [
        ("show firewall policy", "policy.json"),
        ("show firewall address", "address.json"),
        ("show firewall addrgrp", "addrgrp.json"),
        ("show firewall vip", "vip.json"),
        ("show firewall ippool", "ippool.json"),
    ] {
        let step = fortios.commands.iter().find(|c| c.cmd == command).unwrap();
        assert_eq!(
            (step.parser.as_str(), step.ssh_parser(), step.verified),
            (
                "api",
                "reader:fortios_cli",
                corelens_catalog::Verified::Docs
            ),
            "{command}"
        );
        let raw = reply(&net, "FGT-1", command);
        let over_ssh = reader
            .try_rows(step.ssh_parser(), raw)
            .unwrap_or_else(|e| panic!("{command}: {e}"));
        let rest: Value =
            serde_json::from_str(&std::fs::read_to_string(rest_dir.join(file)).unwrap()).unwrap();
        let over_rest =
            corelens_collect::api::fortios::rows_for(step.api.as_deref().unwrap(), &rest);
        assert_eq!(over_ssh, over_rest, "{command}: the rows");
        assert_eq!(
            reader.facts("fortios", command, raw),
            normalise_all(&step.feeds, &over_rest),
            "{command}: the facts"
        );
    }
    assert!(!corelens_collect::readers::fortios_cli::verified_against_hardware());
    // What the path model reads of them.
    let policy = reader.facts(
        "fortios",
        "show firewall policy",
        reply(&net, "FGT-1", "show firewall policy"),
    );
    let rules: Vec<(&str, &str, &str, &str, &str, &str)> = policy
        .iter()
        .map(|n| {
            let c = |k: &str| n.columns.get(k).map(String::as_str).unwrap_or("");
            (
                c("seq"),
                c("src_zones"),
                c("dst_zones"),
                c("src_addr"),
                c("action"),
                c("nat"),
            )
        })
        .collect();
    assert_eq!(
        rules,
        vec![
            (
                "1",
                "VL10-USERS, VL20-VOICE",
                "virtual-wan-link",
                "LAN-USERS-NET, LAN-VOICE-NET",
                "accept",
                "enable"
            ),
            (
                "2",
                "VL10-USERS, VL20-VOICE, VL99-MGMT",
                "HQ-VPN",
                "BRANCH-LANS",
                "accept",
                "disable"
            ),
            (
                "3",
                "HQ-VPN",
                "VL10-USERS, VL20-VOICE, VL99-MGMT",
                "HQ-NET",
                "accept",
                "disable"
            ),
        ]
    );
    let objects = reader.facts(
        "fortios",
        "show firewall address",
        reply(&net, "FGT-1", "show firewall address"),
    );
    let all = objects
        .iter()
        .find(|n| n.columns.get("name").map(String::as_str) == Some("all"))
        .unwrap();
    assert_eq!(
        all.columns.get("network").map(String::as_str),
        Some("0.0.0.0 0.0.0.0"),
        "`all` is every address though `show` prints nothing of it"
    );
    let group = reader.facts(
        "fortios",
        "show firewall addrgrp",
        reply(&net, "FGT-1", "show firewall addrgrp"),
    );
    assert_eq!(
        group[0].columns.get("member").map(String::as_str),
        Some("LAN-USERS-NET, LAN-VOICE-NET, LAN-MGMT-NET")
    );
}

fn catalog_of(platform: corelens_sim::platform::Platform) -> &'static str {
    use corelens_sim::platform::Platform::*;
    match platform {
        CiscoIos => "cisco_ios",
        CiscoNxos => "cisco_nxos",
        CiscoAsa | CiscoFtd => "cisco_asa",
        Fortios => "fortios",
        Panos => "panos",
        AristaEos => "arista_eos",
        Junos => "juniper_junos",
        Aoscx => "aoscx",
        Aoss => "aoss",
        CiscoIosxr => "cisco_iosxr",
        CiscoS300 => "cisco_s300",
        CiscoViptela => "cisco_viptela",
        CiscoWlcAireos => "cisco_wlc_aireos",
        HpeComware => "hpe_comware",
        Fortiswitch => "fortiswitch",
        ArubaOs => "aruba_os",
        ExtremeExos => "extreme_exos",
        RuckusIcx => "ruckus_icx",
        HuaweiVrp => "huawei_vrp",
        MikrotikRouteros => "mikrotik_routeros",
        UbiquitiEdgeos => "ubiquiti_edgeos",
        Vyos => "vyos",
        Cumulus => "cumulus",
        CumulusNvue => "cumulus_nvue",
        Sonic => "sonic",
        Onyx => "onyx",
        DellOs10 => "dell_os10",
        Linux => "hosts",
    }
}

/// Commands whose parser still fails on a simulated reply, by device: each
/// an open fault in a template, not in the network. An FTD's `show version`
/// puts its model header above LINA's own lines, which ntc-templates' ASA
/// template refuses, and ntc-templates has no FTD template for it.
const STILL_FAILING: &[(&str, &str, &str)] = &[("FTD-1", "cisco_asa", "show version")];

#[test]
fn no_catalog_command_fails_to_read_a_simulated_reply() {
    let reader = Reader::new();
    let mut failed = Vec::new();
    let mut read = 0;
    for n in [
        "campus",
        "fabric",
        "branch-fortigate",
        "site-asa",
        "edge-paloalto",
        "wireless-9800",
        "access-junos",
        "campus-quiet",
        "chain-quiet",
        "campus-flood",
        "site-ftd-eos",
        "office-mixed",
        "multivendor-campus",
        "edge-and-rack",
        "datacenter-rack",
    ] {
        let net = Network::load(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("networks")
                .join(n),
        )
        .unwrap();
        for d in &net.devices {
            let os = catalog_of(d.spec.platform);
            let catalog = reader.catalogs.iter().find(|c| c.os == os).unwrap();
            for c in catalog.commands.iter().filter(|c| !c.cmd.contains('{')) {
                let parser = c.ssh_parser().to_string();
                let sent = corelens_catalog::plan::send_as(catalog, &parser, c.cmd.clone());
                let Some(raw) = d.reply_to(&sent) else {
                    continue;
                };
                if d.spec.platform == corelens_sim::platform::Platform::AristaEos {
                    read += 1;
                }
                if let Err(e) = reader.try_rows(&parser, raw) {
                    if !STILL_FAILING.contains(&(d.spec.name.as_str(), os, c.cmd.as_str())) {
                        failed.push(format!(
                            "{n} {} `{sent}` ({parser}): {}",
                            d.spec.name,
                            e.lines().next().unwrap_or("")
                        ));
                    }
                }
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    assert!(
        read >= 20,
        "the EOS switch answered only {read} of its catalog's commands"
    );
}

/// What a session hands back for a step: a JSON reply as one wrapped
/// document, every other parser's rows as they are.
fn outcome_of(reader: &Reader, parser: &str, raw: &str) -> corelens_collect::run::CommandOutcome {
    let rows = if parser == "json" {
        vec![serde_json::json!({"json": serde_json::from_str::<Value>(raw).unwrap()})]
    } else {
        reader.try_rows(parser, raw).unwrap()
    };
    corelens_collect::run::CommandOutcome {
        status: "ok".into(),
        rows,
        ..Default::default()
    }
}

#[test]
fn an_nx_os_switch_s_vrfs_are_found_and_its_per_vrf_commands_planned() {
    let reader = Reader::new();
    let net = fabric();
    let catalog = reader
        .catalogs
        .iter()
        .find(|c| c.os == "cisco_nxos")
        .unwrap();
    let facts = corelens_catalog::Facts::with_caps(["routing", "switching", "lldp"]);
    let p = corelens_catalog::plan(catalog, &facts);
    let results: Vec<corelens_collect::run::StepResult> = p
        .steps
        .iter()
        .filter(|s| s.feeds.iter().any(|t| t == "vrf"))
        .filter_map(|s| {
            Some(corelens_collect::run::StepResult {
                step: s.clone(),
                outcome: outcome_of(
                    &reader,
                    &s.parser,
                    net.device("LEAF-1")?.replies.get(&slug(&s.cmd))?,
                ),
            })
        })
        .collect();
    assert!(!results.is_empty(), "no step feeds the vrf table");
    let vrfs = corelens_collect::run::vrfs_found(&results);
    assert_eq!(vrfs, ["ERP", "USERS"]);
    let mut facts = facts;
    facts.contexts.insert("vrf".into(), vrfs);
    facts.caps.insert("vrf".into());
    let again = corelens_catalog::plan(catalog, &facts);
    for want in [
        "show forwarding ipv4 route vrf ERP",
        "show forwarding ipv4 route vrf USERS",
    ] {
        assert!(
            again.steps.iter().any(|s| s.cmd == want),
            "{want} not planned"
        );
    }
}
#[test]
fn an_nx_os_bgp_summary_gives_each_neighbour_with_its_as_state_and_vrf() {
    let reader = Reader::new();
    let net = fabric();
    let facts = reader.facts(
        "cisco_nxos",
        "show bgp all summary",
        reply(&net, "LEAF-1", "show bgp all summary | json"),
    );
    let peers: Vec<&BTreeMap<String, String>> = facts
        .iter()
        .filter(|n| n.table == "routing_neighbor")
        .map(|n| &n.columns)
        .collect();
    let ids: Vec<&str> = peers
        .iter()
        .filter_map(|c| c.get("neighbor_id").map(String::as_str))
        .collect();
    assert_eq!(ids, ["10.32.0.1", "10.32.0.2"], "{peers:?}");
    assert_eq!(
        peers.len(),
        2,
        "one row per neighbour and no other: {peers:?}"
    );
    for c in &peers {
        assert_eq!(
            c.get("state").map(String::as_str),
            Some("Established"),
            "{c:?}"
        );
        assert_eq!(
            c.get("area_or_as").map(String::as_str),
            Some("65001"),
            "{c:?}"
        );
        assert_eq!(c.get("vrf").map(String::as_str), Some("default"), "{c:?}");
    }
}

/// A network as a collection run would store it: every catalog command the
/// device has a reply for, read and normalised as the collector does.
fn collected(reader: &Reader, net: &Network) -> Vec<corelens_topology::DeviceIn> {
    net.devices
        .iter()
        .map(|d| {
            let os = catalog_of(d.spec.platform);
            let catalog = reader.catalogs.iter().find(|c| c.os == os).unwrap();
            let mut stored = Vec::new();
            let mut results = Vec::new();
            // Over SSH with no API: an API command with a CLI reading is
            // asked and read as the plan would.
            for c in catalog.commands.iter().filter(|c| !c.cmd.contains('{')) {
                let parser = c.ssh_parser().to_string();
                let sent = corelens_catalog::plan::send_as(catalog, &parser, c.cmd.clone());
                let Some(raw) = d.reply_to(&sent) else {
                    continue;
                };
                let Ok(rows) = reader.try_rows(&parser, raw) else {
                    continue;
                };
                let step = corelens_catalog::Step {
                    id: c.id.clone(),
                    cmd: sent,
                    gate: c.gate.clone(),
                    because: vec![],
                    parser,
                    feeds: c.feeds.clone(),
                    weight: c.weight(),
                    timeout: c.timeout(),
                    verified: c.verified,
                    context: None,
                    scope: None,
                };
                stored.extend(
                    corelens_collect::tables::rows_for_step(&step, &rows)
                        .into_iter()
                        .map(|n| (step.id.clone(), n)),
                );
                results.push(corelens_collect::run::StepResult {
                    step,
                    outcome: corelens_collect::run::CommandOutcome {
                        status: "ok".into(),
                        rows,
                        ..Default::default()
                    },
                });
            }
            // The second pass the collector makes: each AAA server the
            // configuration named, asked about by the steps for it.
            let servers = corelens_collect::run::servers_found(&results);
            for c in catalog.commands.iter() {
                let Some(kind) = c
                    .foreach
                    .as_deref()
                    .filter(|k| corelens_collect::run::is_server_kind(k))
                else {
                    continue;
                };
                for server in servers.get(kind).into_iter().flatten() {
                    let sent = c.cmd.replace(&format!("{{{kind}}}"), server);
                    let Some(raw) = d.reply_to(&sent) else {
                        continue;
                    };
                    let Ok(rows) = reader.try_rows(&c.parser, raw) else {
                        continue;
                    };
                    let step = corelens_catalog::Step {
                        id: c.id.clone(),
                        cmd: sent,
                        gate: c.gate.clone(),
                        because: vec![],
                        parser: c.parser.clone(),
                        feeds: c.feeds.clone(),
                        weight: c.weight(),
                        timeout: c.timeout(),
                        verified: c.verified,
                        context: Some((kind.to_string(), server.clone())),
                        scope: None,
                    };
                    stored.extend(
                        corelens_collect::tables::rows_for_step(&step, &rows)
                            .into_iter()
                            .map(|n| (step.id.clone(), n)),
                    );
                }
            }
            // What one command's rows complete in another's, joined as the app joins them.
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
                device_id: d.spec.name.to_ascii_lowercase(),
                host: d.spec.address.clone(),
                os: Some(os.into()),
                role: None,
                prompt: format!("{}#", d.spec.name),
                version_text: String::new(),
                tables,
            }
        })
        .collect()
}

/// The campus with a VLAN removed from a trunk, against the healthy
/// campus: the run comparison names the trunk and the VLAN, and every fact
/// it reports is on a device the fault touched.
#[test]
fn two_collections_of_the_campus_differ_in_the_trunk_the_fault_changed() {
    let reader = Reader::new();
    let healthy = campus();
    let scenario = healthy.scenario("vlan-missing-on-trunk").unwrap();
    let faulty = healthy.with(&scenario).unwrap();
    let (b, a) = (collected(&reader, &healthy), collected(&reader, &faulty));
    let (gb, ga) = (corelens_topology::build(&b), corelens_topology::build(&a));
    let d = corelens_topology::diff::diff(
        corelens_topology::diff::Side {
            graph: &gb,
            devices: &b,
        },
        corelens_topology::diff::Side {
            graph: &ga,
            devices: &a,
        },
    );
    let trunk = d
        .facts
        .iter()
        .find(|f| f.device == "DIST-1" && f.table == "trunk" && f.key == "Po13")
        .unwrap_or_else(|| panic!("{:#?}", d.facts));
    let allowed = trunk
        .columns
        .iter()
        .find(|c| c.column == "allowed_vlans")
        .unwrap();
    assert_eq!(
        (allowed.before.as_str(), allowed.after.as_str()),
        ("10,20,30,99", "10,20,99")
    );
    let touched: std::collections::BTreeSet<&str> = scenario
        .overrides
        .iter()
        .map(|o| o.device.as_str())
        .collect();
    for f in &d.facts {
        assert!(
            touched.contains(f.device.as_str()),
            "a change on a device the fault left alone: {f:#?}"
        );
    }
}

#[derive(serde::Deserialize)]
struct Truth {
    cables: Vec<[String; 4]>,
    /// The ports one unmanaged switch joins, each as device and port.
    #[serde(default)]
    segments: Vec<Vec<[String; 2]>>,
    /// Where each host is plugged in: its MAC, the switch and the port.
    #[serde(default)]
    endpoints: Vec<[String; 3]>,
    /// MACs the network's own boxes use, which no discovery may place as a host.
    #[serde(default)]
    not_hosts: Vec<String>,
    /// The boxes of each HA cluster or vPC/MLAG pair, by name.
    #[serde(default)]
    ha: Vec<Vec<String>>,
}

/// How a discovery of one network compares with its answer key.
#[derive(Debug, PartialEq)]
struct Discovery {
    /// Simulated devices that are exactly one node.
    devices_right: usize,
    devices: usize,
    /// Cables whose two devices were linked, and whose two ports were right.
    cables_linked: usize,
    ports_right: usize,
    cables: usize,
    /// Links between simulated devices no cable joins.
    false_links: usize,
    /// Segments drawn as one node not collected, linked on every port of the segment.
    segments_right: usize,
    segments: usize,
    /// Hosts placed once, on their own switch and port.
    endpoints_right: usize,
    /// Hosts placed anywhere else, on a switch on the way or twice, and a
    /// box's own MAC placed as a host.
    endpoints_wrong: usize,
    endpoints: usize,
    /// HA clusters and pairs drawn as one group of exactly their boxes.
    ha_right: usize,
    ha: usize,
    /// Cables a neighbour protocol drew, or the forwarding tables would,
    /// whose two ports' forwarding tables share a host in a VLAN.
    fdb_disagree: usize,
}

fn end_key(device: &str, port: &str) -> (String, String) {
    (device.to_string(), corelens_topology::ifname::key(port))
}

fn discovered(network: &str) -> Discovery {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join(network),
    )
    .unwrap();
    let truth: Truth =
        serde_yaml_ng::from_str(&std::fs::read_to_string(net.root.join("truth.yaml")).unwrap())
            .unwrap();
    let devices = collected(&reader, &net);
    let g = corelens_topology::build(&devices);
    let names: Vec<String> = net.devices.iter().map(|d| d.spec.name.clone()).collect();
    let collected_nodes: Vec<&corelens_topology::Node> = g
        .nodes
        .iter()
        .filter(|n| n.kind == corelens_topology::NodeKind::Collected)
        .collect();
    let devices_right = names
        .iter()
        .filter(|n| {
            collected_nodes.iter().filter(|c| &c.name == *n).count() == 1
                && collected_nodes
                    .iter()
                    .filter(|c| c.device_ids.contains(&n.to_ascii_lowercase()))
                    .count()
                    == 1
        })
        .count();
    let name_of = |id: &str| {
        g.node(id)
            .filter(|n| n.kind == corelens_topology::NodeKind::Collected)
            .map(|n| n.name.clone())
            .filter(|n| names.contains(n))
    };
    // Every found cable between simulated devices, a bundle as its members.
    let mut found: Vec<((String, String), (String, String))> = Vec::new();
    let mut found_pairs: Vec<(String, String)> = Vec::new();
    for l in &g.links {
        let (Some(a), Some(b)) = (name_of(&l.a.node), name_of(&l.b.node)) else {
            continue;
        };
        let members: Vec<(String, String)> = match &l.bundle {
            Some(bd) if !bd.members.is_empty() => bd.members.clone(),
            _ => vec![(
                l.a.port.clone().unwrap_or_default(),
                l.b.port.clone().unwrap_or_default(),
            )],
        };
        for (pa, pb) in members {
            let mut e = [end_key(&a, &pa), end_key(&b, &pb)];
            e.sort();
            found.push((e[0].clone(), e[1].clone()));
            let mut p = [a.clone(), b.clone()];
            p.sort();
            found_pairs.push((p[0].clone(), p[1].clone()));
        }
    }
    let mut truth_pairs: Vec<(String, String)> = Vec::new();
    let mut ports_right = 0;
    for [a, pa, b, pb] in &truth.cables {
        let mut e = [end_key(a, pa), end_key(b, pb)];
        e.sort();
        if found.contains(&(e[0].clone(), e[1].clone())) {
            ports_right += 1;
        }
        let mut p = [a.clone(), b.clone()];
        p.sort();
        truth_pairs.push((p[0].clone(), p[1].clone()));
    }
    // A pair cabled n times is linked as many times as the discovery found it, at most n.
    let mut cables_linked = 0;
    let mut seen: Vec<(String, String)> = Vec::new();
    for p in &truth_pairs {
        if seen.contains(p) {
            continue;
        }
        seen.push(p.clone());
        let want = truth_pairs.iter().filter(|x| *x == p).count();
        let got = found_pairs.iter().filter(|x| *x == p).count();
        cables_linked += want.min(got);
    }
    // A link no cable makes: between two devices no cable joins, or one
    // more between a pair than the cables that join it (a cable drawn twice).
    let mut false_links = found_pairs
        .iter()
        .filter(|p| !truth_pairs.contains(p))
        .count();
    for p in &seen {
        let want = truth_pairs.iter().filter(|x| *x == p).count();
        false_links += found_pairs
            .iter()
            .filter(|x| *x == p)
            .count()
            .saturating_sub(want);
    }
    // A segment is right when one node nobody collected is linked on each
    // of its ports, and on no other port of those devices.
    let segments_right = truth
        .segments
        .iter()
        .filter(|seg| {
            g.nodes
                .iter()
                .filter(|n| n.kind != corelens_topology::NodeKind::Collected)
                .any(|u| {
                    let ends: Vec<(String, String)> = g
                        .links
                        .iter()
                        .filter_map(|l| {
                            let (me, other) = if l.a.node == u.id {
                                (&l.a, &l.b)
                            } else if l.b.node == u.id {
                                (&l.b, &l.a)
                            } else {
                                return None;
                            };
                            let _ = me;
                            Some(end_key(
                                &name_of(&other.node)?,
                                other.port.as_deref().unwrap_or(""),
                            ))
                        })
                        .collect();
                    seg.iter().all(|[d, p]| ends.contains(&end_key(d, p)))
                        && ends.len() == seg.len()
                })
        })
        .count();
    let mut endpoints_right = 0;
    let mut endpoints_wrong = 0;
    for [m, dev, port] in &truth.endpoints {
        let m = corelens_topology::ifname::mac(m).unwrap_or_default();
        let at: Vec<(String, String)> = g
            .endpoints
            .iter()
            .filter(|e| e.mac == m)
            .map(|e| {
                end_key(
                    &g.node(&e.switch)
                        .map(|n| n.name.clone())
                        .unwrap_or_default(),
                    &e.port,
                )
            })
            .collect();
        if at == vec![end_key(dev, port)] {
            endpoints_right += 1;
        } else if !at.is_empty() {
            endpoints_wrong += 1;
        }
    }
    for m in &truth.not_hosts {
        let m = corelens_topology::ifname::mac(m).unwrap_or_default();
        if g.endpoints.iter().any(|e| e.mac == m) {
            endpoints_wrong += 1;
        }
    }
    let groups: Vec<Vec<String>> = g
        .groups
        .iter()
        .filter(|x| {
            matches!(
                x.kind,
                corelens_topology::GroupKind::HaCluster | corelens_topology::GroupKind::Mlag
            )
        })
        .map(|x| {
            let mut n: Vec<String> = x.nodes.iter().filter_map(|id| name_of(id)).collect();
            n.sort();
            n
        })
        .collect();
    let ha_right = truth
        .ha
        .iter()
        .filter(|want| {
            let mut w = (*want).clone();
            w.sort();
            groups.contains(&w)
        })
        .count();
    Discovery {
        devices_right,
        devices: names.len(),
        cables_linked,
        ports_right,
        cables: truth.cables.len(),
        false_links,
        segments_right,
        segments: truth.segments.len(),
        endpoints_right,
        endpoints_wrong,
        endpoints: truth.endpoints.len(),
        ha_right,
        ha: truth.ha.len(),
        fdb_disagree: g
            .findings
            .iter()
            .filter(|f| {
                matches!(
                    f.kind.as_str(),
                    "neighbor_fdb_disagree" | "fdb_shared_segment"
                )
            })
            .count(),
    }
}

/// A network's floor: its name, then devices right, cables linked, ports
/// right, false links at most, segments right, endpoints right and HA
/// groups right.
type Floor = (
    &'static str,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
);

/// Discovery scored against each network's answer key: every simulated
/// device one node, every cable linked with the right ports, no link that
/// no cable makes. Each network is held to what it scores today, so the
/// score can only rise; the line printed is the score.
#[test]
fn discovery_is_scored_against_every_network_s_answer_key() {
    // (network, devices right, cables linked, ports right, false links at most, segments right, endpoints right, HA groups right)
    // No endpoint may be placed anywhere but its own port.
    let floors: &[Floor] = &[
        ("campus", 7, 19, 19, 0, 0, 23, 0),
        ("fabric", 5, 6, 6, 0, 0, 6, 0),
        ("branch-fortigate", 4, 7, 7, 0, 0, 11, 1),
        ("site-asa", 3, 4, 4, 0, 0, 10, 0),
        ("edge-paloalto", 2, 4, 4, 0, 0, 8, 0),
        ("wireless-9800", 3, 4, 4, 0, 0, 50, 0),
        ("access-junos", 4, 4, 4, 0, 0, 0, 0),
        ("campus-quiet", 6, 4, 4, 0, 1, 5, 0),
        ("chain-quiet", 4, 3, 3, 0, 0, 4, 0),
        ("campus-flood", 5, 1, 1, 0, 2, 2, 0),
        ("office-mixed", 6, 5, 5, 0, 0, 6, 0),
        ("multivendor-campus", 7, 7, 7, 0, 0, 8, 0),
        ("datacenter-rack", 4, 4, 4, 0, 0, 2, 0),
        ("edge-and-rack", 7, 6, 6, 0, 0, 5, 1),
        ("firewall-contexts", 3, 0, 0, 0, 0, 0, 0),
        ("site-ftd-eos", 2, 1, 1, 0, 0, 2, 0),
    ];
    let mut report = Vec::new();
    let mut below = Vec::new();
    for n in [
        "campus",
        "fabric",
        "branch-fortigate",
        "site-asa",
        "edge-paloalto",
        "wireless-9800",
        "access-junos",
        "campus-quiet",
        "chain-quiet",
        "campus-flood",
        "office-mixed",
        "multivendor-campus",
        "datacenter-rack",
        "edge-and-rack",
        "firewall-contexts",
        "site-ftd-eos",
    ] {
        let d = discovered(n);
        report.push(format!(
            "{n:18} devices {}/{} · cables linked {}/{} · ports right {}/{} · false links {} · segments {}/{} · endpoints {}/{} ({} misplaced) · HA {}/{} · tables disagree {}",
            d.devices_right, d.devices, d.cables_linked, d.cables, d.ports_right, d.cables, d.false_links, d.segments_right, d.segments, d.endpoints_right, d.endpoints, d.endpoints_wrong, d.ha_right, d.ha, d.fdb_disagree
        ));
        if let Some((_, dev, linked, ports, false_max, segs, eps, ha)) =
            floors.iter().find(|f| f.0 == n)
        {
            if !(d.devices_right >= *dev
                && d.cables_linked >= *linked
                && d.ports_right >= *ports
                && d.false_links <= *false_max
                && d.segments_right >= *segs
                && d.endpoints_right >= *eps
                && d.endpoints_wrong == 0
                && d.ha_right >= *ha)
            {
                below.push(format!("{n} fell below its floor: {d:?}"));
            }
        }
    }
    eprintln!("{}", report.join("\n"));
    assert!(below.is_empty(), "{}", below.join("\n"));
}

/// LLDP's port ID is a name, a MAC or a number, and each is looked up in
/// the far device's own interfaces. Junos sends its SNMP ifIndex by default
/// and its description beside it; lldpd sends the NIC's MAC; a Catalyst
/// sends CDP and LLDP over the same cable. Each cable is one link with both
/// ports right, seen from both ends where both were collected; a neighbour
/// nobody collected keeps the port its neighbour named, never a description.
#[test]
fn each_lldp_port_id_is_looked_up_in_the_far_device_s_own_interfaces() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("access-junos"),
    )
    .unwrap();
    let devices = collected(&reader, &net);
    let g = corelens_topology::build(&devices);
    let name = |id: &str| g.node(id).map(|n| n.name.clone()).unwrap_or_default();
    let between = |a: &str, b: &str| -> Vec<&corelens_topology::Link> {
        g.links
            .iter()
            .filter(|l| {
                (name(&l.a.node) == a && name(&l.b.node) == b)
                    || (name(&l.a.node) == b && name(&l.b.node) == a)
            })
            .collect()
    };
    let port_of = |l: &corelens_topology::Link, dev: &str| {
        if name(&l.a.node) == dev {
            l.a.port.clone()
        } else {
            l.b.port.clone()
        }
    };
    for (a, pa, b, pb) in [
        ("DIST-1", "GigabitEthernet1/0/1", "ACC-J1", "ge-0/1/0"),
        ("DIST-1", "GigabitEthernet1/0/2", "ACC-J2", "ge-0/0/47"),
        ("ACC-J1", "ge-0/0/0", "ACC-J2", "ge-0/0/0"),
        (
            "DIST-1",
            "TenGigabitEthernet1/1/1",
            "ACC-C1",
            "TenGigabitEthernet1/1/1",
        ),
    ] {
        let ls = between(a, b);
        assert_eq!(ls.len(), 1, "{a}–{b} is one cable: {ls:#?}");
        assert_eq!(
            (port_of(ls[0], a).as_deref(), port_of(ls[0], b).as_deref()),
            (Some(pa), Some(pb)),
            "{a}–{b}"
        );
        assert!(
            ls[0].both_directions,
            "{a}–{b} was seen from both ends: {:#?}",
            ls[0]
        );
    }
    let cdp_and_lldp = between("DIST-1", "ACC-C1");
    let notes: Vec<&str> = cdp_and_lldp[0]
        .evidence
        .iter()
        .map(|e| e.note.as_str())
        .collect();
    assert!(
        notes.iter().any(|n| n.starts_with("CDP")) && notes.iter().any(|n| n.starts_with("LLDP")),
        "both protocols are its evidence: {notes:#?}"
    );
    let srv = between("ACC-C1", "srv-1");
    assert_eq!(srv.len(), 1, "{:#?}", g.links);
    assert_eq!(
        port_of(srv[0], "srv-1").as_deref(),
        Some("eth0"),
        "a Linux NIC keeps its own name"
    );
    let j3 = between("DIST-1", "ACC-J3");
    assert_eq!(j3.len(), 1);
    assert_ne!(
        port_of(j3[0], "ACC-J3").as_deref(),
        Some("uplink to distribution"),
        "a description is not a port"
    );
}

/// With CDP and LLDP off, spanning tree names each cable's far port: an
/// access switch's root port hears the distribution switch's designated
/// port. Two that hear the same port share a segment, which is one
/// unmanaged switch, and are not cabled to each other or to that port. On
/// a campus with LLDP on, spanning tree only adds evidence to the cables
/// LLDP drew, and draws none of its own.
#[test]
fn spanning_tree_names_the_far_port_with_cdp_and_lldp_off() {
    let reader = Reader::new();
    let load = |n: &str| {
        Network::load(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("networks")
                .join(n),
        )
        .unwrap()
    };
    let g = corelens_topology::build(&collected(&reader, &load("campus-quiet")));
    let name = |id: &str| g.node(id).map(|n| n.name.clone()).unwrap_or_default();
    let stp: Vec<&corelens_topology::Link> = g
        .links
        .iter()
        .filter(|l| l.kind == corelens_topology::LinkKind::Stp)
        .collect();
    let cable = stp
        .iter()
        .find(|l| name(&l.b.node) == "ACC-1")
        .expect("ACC-1's uplink");
    assert_eq!(
        (
            name(&cable.a.node).as_str(),
            cable.a.port.as_deref(),
            cable.b.port.as_deref()
        ),
        (
            "DIST-1",
            Some("GigabitEthernet1/0/1"),
            Some("GigabitEthernet1/0/48")
        )
    );
    assert!(
        cable.evidence[0].note.contains("128.1"),
        "{:?}",
        cable.evidence
    );
    let u = g
        .nodes
        .iter()
        .find(|n| n.kind == corelens_topology::NodeKind::UnknownSwitch)
        .expect("the unmanaged switch");
    let mut on_u: Vec<(String, Option<String>)> = g
        .links
        .iter()
        .filter(|l| l.b.node == u.id)
        .map(|l| (name(&l.a.node), l.a.port.clone()))
        .collect();
    on_u.sort();
    assert_eq!(
        on_u,
        vec![
            (
                "ACC-3".to_string(),
                Some("GigabitEthernet1/0/48".to_string())
            ),
            ("ACC-4".into(), Some("GigabitEthernet1/0/48".into())),
            ("DIST-1".into(), Some("GigabitEthernet1/0/10".into()))
        ]
    );
    let g = corelens_topology::build(&collected(&reader, &load("campus")));
    assert!(
        g.links
            .iter()
            .all(|l| l.kind != corelens_topology::LinkKind::Stp),
        "LLDP drew every campus cable"
    );
    let agreed = g
        .links
        .iter()
        .filter(|l| l.evidence.iter().any(|e| e.note.starts_with("STP")))
        .count();
    // The campus's layer-2 cables: the cores' trunk, the distribution pair's
    // bundle, three access bundles and three access uplinks to DIST-2. The
    // routed /31s run no spanning tree.
    assert_eq!(
        agreed, 8,
        "spanning tree agrees with LLDP on every layer-2 cable"
    );
}

/// Comware and Huawei VRP `display stp`: with every LLDP row taken away,
/// each access or aggregation uplink's root port, and the alternate port
/// spanning tree blocks, hears the core's designated port and names it.
#[test]
fn comware_and_vrp_spanning_tree_names_the_far_port_with_lldp_off() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("multivendor-campus"),
    )
    .unwrap();
    let mut devices = collected(&reader, &net);
    for d in &mut devices {
        d.tables.remove("neighbor");
    }
    let g = corelens_topology::build(&devices);
    let name = |id: &str| g.node(id).map(|n| n.name.clone()).unwrap_or_default();
    let mut stp: Vec<(String, String, String, String)> = g
        .links
        .iter()
        .filter(|l| l.kind == corelens_topology::LinkKind::Stp)
        .map(|l| {
            let mut e = [
                (
                    name(&l.a.node),
                    corelens_topology::ifname::key(l.a.port.as_deref().unwrap_or("")),
                ),
                (
                    name(&l.b.node),
                    corelens_topology::ifname::key(l.b.port.as_deref().unwrap_or("")),
                ),
            ];
            e.sort();
            (
                e[0].0.clone(),
                e[0].1.clone(),
                e[1].0.clone(),
                e[1].1.clone(),
            )
        })
        .collect();
    stp.sort();
    let key = corelens_topology::ifname::key;
    let mut want = vec![
        (
            "CW-ACC-1".to_string(),
            key("Ten-GigabitEthernet1/0/49"),
            "CW-CORE-1".to_string(),
            key("Ten-GigabitEthernet1/0/1"),
        ),
        (
            "CW-ACC-1".to_string(),
            key("Ten-GigabitEthernet1/0/50"),
            "CW-CORE-1".to_string(),
            key("Ten-GigabitEthernet1/0/2"),
        ),
        (
            "CW-CORE-1".to_string(),
            key("Ten-GigabitEthernet1/0/3"),
            "HW-AGG-1".to_string(),
            key("XGigabitEthernet0/0/1"),
        ),
    ];
    want.sort();
    assert_eq!(stp, want, "{:#?}", g.links);
}

/// The campus where CDP and LLDP leak: three switches behind a hub that
/// floods both hear one another on one port each, and are one shared
/// segment with spanning tree's rows as more evidence; DIST-1 and ACC-2
/// hear each other over CDP through a switch that speaks LLDP, and are
/// cabled to it, not to each other; two cameras advertising 0.0.0.0 are
/// two nodes with no address; a host named by its MAC is no node. Each is
/// reported.
#[test]
fn leaked_neighbours_are_segments_and_reports_not_cables() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("campus-flood"),
    )
    .unwrap();
    let g = corelens_topology::build(&collected(&reader, &net));
    let name = |id: &str| g.node(id).map(|n| n.name.clone()).unwrap_or_default();
    let between = |a: &str, b: &str| {
        g.links
            .iter()
            .filter(|l| {
                (name(&l.a.node) == a && name(&l.b.node) == b)
                    || (name(&l.a.node) == b && name(&l.b.node) == a)
            })
            .count()
    };
    for (a, b) in [
        ("DIST-1", "ACC-2"),
        ("DIST-1", "ACC-3"),
        ("DIST-1", "ACC-4"),
        ("ACC-3", "ACC-4"),
    ] {
        assert_eq!(between(a, b), 0, "{a}–{b} is no cable");
    }
    assert_eq!(
        (between("DIST-1", "SMB-SW"), between("ACC-2", "SMB-SW")),
        (1, 1)
    );
    let u = g
        .nodes
        .iter()
        .find(|n| n.kind == corelens_topology::NodeKind::UnknownSwitch)
        .expect("the hub");
    let on_u: Vec<&corelens_topology::Link> = g.links.iter().filter(|l| l.b.node == u.id).collect();
    assert_eq!(on_u.len(), 3, "{on_u:#?}");
    assert!(
        on_u.iter()
            .all(|l| l.evidence.iter().any(|e| e.note.starts_with("STP"))),
        "spanning tree agrees on every port of it: {on_u:#?}"
    );
    for cam in ["cam-lobby", "cam-dock"] {
        let n = g.nodes.iter().find(|n| n.name == cam).unwrap_or_else(|| {
            panic!(
                "{cam}: {:?}",
                g.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
            )
        });
        assert!(n.mgmt_ip.is_none(), "{cam}: {n:?}");
    }
    assert!(
        !g.nodes.iter().any(|n| n.name.starts_with("0200.")),
        "no node named by a MAC"
    );
    let kinds: std::collections::BTreeSet<&str> =
        g.findings.iter().map(|f| f.kind.as_str()).collect();
    for k in [
        "lldp_flooding_suspected",
        "cdp_through_switch",
        "neighbor_named_by_mac",
        "neighbors_not_collected",
    ] {
        assert!(kinds.contains(k), "{k} reported: {:#?}", g.findings);
    }
}

/// With CDP and LLDP off, each bundle member's LACP partner names the far
/// switch (its system ID) and the far member (its LACP port number). The
/// campus's ACC-5 bundle is cabled crossed, which only the port numbers
/// tell; the two members fold into one bundle, seen from both ends, and
/// spanning tree on the port-channel agrees with it.
#[test]
fn lacp_partners_name_each_member_s_far_port() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("campus-quiet"),
    )
    .unwrap();
    let g = corelens_topology::build(&collected(&reader, &net));
    let name = |id: &str| g.node(id).map(|n| n.name.clone()).unwrap_or_default();
    let ls: Vec<&corelens_topology::Link> = g
        .links
        .iter()
        .filter(|l| [name(&l.a.node), name(&l.b.node)].contains(&"ACC-5".to_string()))
        .collect();
    assert_eq!(ls.len(), 1, "{ls:#?}");
    let l = ls[0];
    assert_eq!(l.kind, corelens_topology::LinkKind::Lacp);
    assert!(l.both_directions);
    let b = l.bundle.as_ref().expect("a bundle");
    let mut members: Vec<(String, String)> = b
        .members
        .iter()
        .map(|(x, y)| {
            if name(&l.a.node) == "DIST-1" {
                (x.clone(), y.clone())
            } else {
                (y.clone(), x.clone())
            }
        })
        .collect();
    members.sort();
    assert_eq!(
        members,
        vec![
            (
                "TenGigabitEthernet1/1/1".to_string(),
                "TenGigabitEthernet1/1/2".to_string()
            ),
            (
                "TenGigabitEthernet1/1/2".into(),
                "TenGigabitEthernet1/1/1".into()
            )
        ]
    );
    assert!(
        l.evidence.iter().any(|e| e.note.starts_with("STP")),
        "spanning tree on Po1 agrees: {:#?}",
        l.evidence
    );
}

/// A port bpduguard shut is err-disabled in the interface facts, with its
/// reason, and a run against the healthy campus names that change.
#[test]
fn an_err_disabled_port_is_a_fact_and_a_change() {
    let reader = Reader::new();
    let healthy = campus();
    let faulty = healthy
        .with(&healthy.scenario("err-disabled").unwrap())
        .unwrap();
    let (b, a) = (collected(&reader, &healthy), collected(&reader, &faulty));
    let acc2 = a.iter().find(|d| d.device_id == "acc-2").unwrap();
    let down: Vec<&corelens_topology::Row> = acc2
        .rows("interface")
        .iter()
        .filter(|r| r.get("oper") == Some("err-disabled"))
        .collect();
    assert!(
        !down.is_empty()
            && down
                .iter()
                .all(|r| corelens_topology::ifname::key(r.get("name").unwrap())
                    == corelens_topology::ifname::key("Gi1/0/5")),
        "{down:#?}"
    );
    // `show interfaces status` says err-disabled too; the err-disabled list says why.
    assert!(
        down.iter()
            .any(|r| r.extra.get("port_error").and_then(|v| v.as_str()) == Some("bpduguard")),
        "{down:#?}"
    );
    let (gb, ga) = (corelens_topology::build(&b), corelens_topology::build(&a));
    let d = corelens_topology::diff::diff(
        corelens_topology::diff::Side {
            graph: &gb,
            devices: &b,
        },
        corelens_topology::diff::Side {
            graph: &ga,
            devices: &a,
        },
    );
    assert!(
        d.facts.iter().any(|f| f.device == "ACC-2"
            && f.table == "interface"
            && f.columns
                .iter()
                .any(|c| c.column == "oper" && c.after.contains("err-disabled"))),
        "{:#?}",
        d.facts
            .iter()
            .filter(|f| f.device == "ACC-2")
            .collect::<Vec<_>>()
    );
}

/// The wireless site whose RADIUS servers stopped answering: the
/// controller holds both dead, as facts, and the comparison with the
/// healthy site names the change.
#[test]
fn a_radius_server_held_dead_is_a_fact_and_a_change() {
    let reader = Reader::new();
    let healthy = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("wireless-9800"),
    )
    .unwrap();
    let faulty = healthy
        .with(&healthy.scenario("radius-unreachable").unwrap())
        .unwrap();
    let (b, a) = (collected(&reader, &healthy), collected(&reader, &faulty));
    // The rows `show aaa servers` gives; the configuration's own (its group) are beside them.
    let wlc = |devs: &[corelens_topology::DeviceIn]| {
        devs.iter()
            .find(|d| d.device_id == "wlc-1")
            .unwrap()
            .rows("aaa_server")
            .iter()
            .filter(|r| r.command == "show_aaa_servers")
            .map(|r| {
                (
                    r.get("address").unwrap_or("").to_string(),
                    r.get("state").unwrap_or("").to_string(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        wlc(&b),
        vec![
            ("10.100.0.11".to_string(), "up".to_string()),
            ("10.100.0.12".into(), "up".into())
        ]
    );
    assert_eq!(
        wlc(&a),
        vec![
            ("10.100.0.11".to_string(), "dead".to_string()),
            ("10.100.0.12".into(), "dead".into())
        ]
    );
    let (gb, ga) = (corelens_topology::build(&b), corelens_topology::build(&a));
    let d = corelens_topology::diff::diff(
        corelens_topology::diff::Side {
            graph: &gb,
            devices: &b,
        },
        corelens_topology::diff::Side {
            graph: &ga,
            devices: &a,
        },
    );
    let aaa: Vec<_> = d.facts.iter().filter(|f| f.table == "aaa_server").collect();
    assert_eq!(aaa.len(), 2, "{aaa:#?}");
    assert!(aaa.iter().all(|f| f
        .columns
        .iter()
        .any(|c| c.column == "state" && c.after.contains("dead"))));
}

/// The wireless controller's RADIUS servers as its configuration names
/// them: each named server's address and ports, in the group that uses
/// both, which `show aaa servers` does not print.
#[test]
fn an_ios_device_s_radius_servers_carry_their_group() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("wireless-9800"),
    )
    .unwrap();
    let devices = collected(&reader, &net);
    let wlc = devices.iter().find(|d| d.device_id == "wlc-1").unwrap();
    let configured: Vec<[String; 4]> = wlc
        .rows("aaa_server")
        .iter()
        .filter(|r| r.command == "show_running_config_section_aaa_servers")
        .map(|r| {
            [
                r.get("name").unwrap_or("").to_string(),
                r.get("address").unwrap_or("").to_string(),
                r.get("auth_port").unwrap_or("").to_string(),
                r.extra
                    .get("group")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            ]
        })
        .collect();
    assert_eq!(
        configured,
        [
            ["RAD-1", "10.100.0.11", "1812", "RAD-GROUP"],
            ["RAD-2", "10.100.0.12", "1812", "RAD-GROUP"]
        ]
        .map(|r| r.map(String::from))
    );
    assert!(
        wlc.rows("aaa_server")
            .iter()
            .all(|r| !format!("{:?}", r.extra).contains("0000000000000000")),
        "no key is read"
    );
}

/// A server name read from a configuration is put into a command only as
/// one plain word: an address or a host name, never anything a device
/// would read as a second command or a filter.
#[test]
fn only_a_plain_server_name_is_asked_about() {
    let step = corelens_catalog::Step {
        id: "aaa".into(),
        cmd: "show running-config | section ^radius-server".into(),
        gate: "always".into(),
        because: vec![],
        parser: "reader:config_aaa_servers".into(),
        feeds: vec!["aaa_server".into()],
        weight: corelens_catalog::schema::Weight::Light,
        timeout: 30,
        verified: corelens_catalog::schema::Verified::Docs,
        context: None,
        scope: None,
    };
    let rows = vec![
        serde_json::json!({"proto": "radius", "address": "10.255.32.245"}),
        serde_json::json!({"proto": "radius", "address": "radius-1.example.test"}),
        serde_json::json!({"proto": "radius", "address": "10.0.0.1;reload"}),
        serde_json::json!({"proto": "tacacs+", "address": "10.0.0.2 | include x"}),
        serde_json::json!({"proto": "tacacs+", "address": "2001:db8::49"}),
    ];
    let results = [corelens_collect::run::StepResult {
        step,
        outcome: corelens_collect::run::CommandOutcome {
            status: "ok".into(),
            rows,
            ..Default::default()
        },
    }];
    let found = corelens_collect::run::servers_found(&results);
    assert_eq!(
        found.get("radius_server").cloned().unwrap_or_default(),
        ["10.255.32.245", "radius-1.example.test"]
    );
    assert_eq!(
        found.get("tacacs_server").cloned().unwrap_or_default(),
        ["2001:db8::49"]
    );
}

/// The plan asks about each RADIUS server an NX-OS switch's configuration
/// names, once the configuration has been read, and not before.
#[test]
fn an_nx_os_switch_s_radius_servers_are_each_asked_about() {
    let reader = Reader::new();
    let net = fabric();
    let catalog = reader
        .catalogs
        .iter()
        .find(|c| c.os == "cisco_nxos")
        .unwrap();
    let facts = corelens_catalog::Facts::with_caps(["routing", "switching", "lldp"]);
    let p = corelens_catalog::plan(catalog, &facts);
    assert!(
        !p.steps
            .iter()
            .any(|s| s.id == "show_radius_server_statistics"),
        "nothing to ask about before the configuration is read"
    );
    let results: Vec<corelens_collect::run::StepResult> = p
        .steps
        .iter()
        .filter(|s| s.feeds.iter().any(|t| t == "aaa_server"))
        .filter_map(|s| {
            Some(corelens_collect::run::StepResult {
                step: s.clone(),
                outcome: outcome_of(
                    &reader,
                    &s.parser,
                    net.device("LEAF-1")?.replies.get(&slug(&s.cmd))?,
                ),
            })
        })
        .collect();
    let mut facts = facts;
    facts
        .contexts
        .extend(corelens_collect::run::servers_found(&results));
    let again = corelens_catalog::plan(catalog, &facts);
    let asked: Vec<&str> = again
        .steps
        .iter()
        .filter(|s| s.id.ends_with("_server_statistics"))
        .map(|s| s.cmd.as_str())
        .collect();
    assert_eq!(asked, ["show radius-server statistics 10.255.32.245"]);
}

/// A distribution switch's management access lists, rule by rule with
/// their hit counts; the counts move between runs without being a change.
#[test]
fn an_access_list_is_read_rule_by_rule_with_its_hits() {
    let reader = Reader::new();
    let devices = collected(&reader, &campus());
    let dist = devices.iter().find(|d| d.device_id == "dist-1").unwrap();
    // The IPv4 lists; the IPv6 one beside them has its own test.
    let rules: Vec<(String, String, String, String, String, String)> = dist
        .rows("acl")
        .iter()
        .filter(|r| r.get("type") != Some("ipv6"))
        .map(|r| {
            ["name", "seq", "action", "src", "dst", "hits"]
                .map(|c| r.get(c).unwrap_or("").to_string())
                .into()
        })
        .collect();
    assert_eq!(
        rules,
        vec![
            (
                "NTP-SERVERS".to_string(),
                "10".to_string(),
                "permit".to_string(),
                "10.100.0.10/32".to_string(),
                String::new(),
                "2210".to_string()
            ),
            (
                "NTP-SERVERS".into(),
                "20".into(),
                "deny".into(),
                "any".into(),
                String::new(),
                String::new()
            ),
            (
                "MGMT-SSH".into(),
                "10".into(),
                "permit".into(),
                "10.255.1.0/24".into(),
                "any".into(),
                "412".into()
            ),
            (
                "MGMT-SSH".into(),
                "20".into(),
                "permit".into(),
                "10.100.0.40/32".into(),
                "any".into(),
                "1880".into()
            ),
            (
                "MGMT-SSH".into(),
                "30".into(),
                "deny".into(),
                "any".into(),
                "any".into(),
                "37".into()
            ),
        ]
    );
    assert!(dist
        .rows("acl")
        .iter()
        .filter(|r| r.get("name") == Some("MGMT-SSH"))
        .all(|r| r.get("proto").is_some()));
}

/// The controller's own list of where each AP is plugged in places all six
/// APs on the access switch ports their cables go to; the access switches'
/// DHCP bindings are endpoints with their port and VLAN.
#[test]
fn the_controller_places_each_ap_and_bindings_are_endpoints() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("wireless-9800"),
    )
    .unwrap();
    let devices = collected(&reader, &net);
    let wlc = devices.iter().find(|d| d.device_id == "wlc-1").unwrap();
    let placed: Vec<(String, String)> = wlc
        .rows("ap")
        .iter()
        .filter(|r| r.command == "show_ap_lldp_neighbors")
        .map(|r| {
            (
                r.get("ap_name").unwrap_or("").to_string(),
                r.get("nbr_port").unwrap_or("").to_string(),
            )
        })
        .collect();
    assert_eq!(placed.len(), 6, "{placed:?}");
    let g = corelens_topology::build(&devices);
    let name = |id: &str| g.node(id).map(|n| n.name.clone()).unwrap_or_default();
    for (ap, port) in &placed {
        let l = g
            .links
            .iter()
            .find(|l| name(&l.a.node) == *ap || name(&l.b.node) == *ap)
            .unwrap_or_else(|| panic!("{ap} is linked"));
        let sw = if name(&l.a.node) == *ap { &l.b } else { &l.a };
        assert_eq!(name(&sw.node), "ACC-SW", "{ap}");
        assert_eq!(
            sw.port.as_deref().map(corelens_topology::ifname::key),
            Some(corelens_topology::ifname::key(port)),
            "{ap}"
        );
    }
    let acc = devices.iter().find(|d| d.device_id == "acc-sw").unwrap();
    assert!(acc
        .rows("endpoint")
        .iter()
        .any(|r| r.command == "show_device_tracking_database"
            && r.get("ip").is_some()
            && r.get("port").is_some()
            && r.get("vlan").is_some()));
}

/// A FortiGate's SD-WAN rule is a policy route sending out of both WAN
/// members, and its performance status a device fact.
#[test]
fn a_fortigate_s_sdwan_rule_and_load_are_facts() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("branch-fortigate"),
    )
    .unwrap();
    let devices = collected(&reader, &net);
    let fgt = devices.iter().find(|d| d.device_id == "fgt-1").unwrap();
    let pr = fgt.rows("policy_route");
    assert!(
        pr.iter().any(|r| r.get("action_if") == Some("wan1, wan2")
            && r.get("dst") == Some("any")
            && r.extra.get("name").and_then(|v| v.as_str()) == Some("Internet")),
        "{pr:#?}"
    );
    assert!(fgt
        .rows("device")
        .iter()
        .any(|r| r.get("uptime").is_some() && r.extra.get("cpu_idle").is_some()));
}

/// A Junos switch's hardware inventory gives its serial and model, and
/// never a device row of its own: the inventory's `Chassis` is the name of
/// the item, not of the switch.
#[test]
fn a_junos_chassis_inventory_is_the_switch_s_serial_and_model_not_a_device_named_chassis() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("access-junos"),
    )
    .unwrap();
    let devices = collected(&reader, &net);
    for d in net
        .devices
        .iter()
        .filter(|d| d.spec.platform == corelens_sim::platform::Platform::Junos)
    {
        let dev = devices
            .iter()
            .find(|x| x.device_id == d.spec.name.to_ascii_lowercase())
            .unwrap();
        let names: Vec<&str> = dev
            .rows("device")
            .iter()
            .filter_map(|r| r.get("hostname"))
            .collect();
        assert!(
            names.iter().all(|n| *n == d.spec.name),
            "{}: {names:?}",
            d.spec.name
        );
        let chassis: Vec<&corelens_topology::Row> = dev
            .rows("device")
            .iter()
            .filter(|r| r.command == "show_chassis_hardware")
            .collect();
        assert_eq!(chassis.len(), 1, "{}: {chassis:#?}", d.spec.name);
        assert!(
            chassis[0]
                .get("serial")
                .is_some_and(|s| s.starts_with("FAKE"))
                && chassis[0].get("model").is_some(),
            "{chassis:#?}"
        );
    }
}

/// The branch router filters what arrives from its WAN: which access list
/// is applied to which interface, and in which direction, is a fact beside
/// the list's own rules. An interface with no list applied has no binding.
#[test]
fn an_access_list_applied_to_an_interface_is_a_binding_with_its_direction() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("branch-fortigate"),
    )
    .unwrap();
    let devices = collected(&reader, &net);
    let rtr = devices.iter().find(|d| d.device_id == "br-rtr-1").unwrap();
    let bound: Vec<(String, String, String)> = rtr
        .rows("fw_binding")
        .iter()
        .map(|r| {
            ["policy", "interface", "direction"]
                .map(|c| r.get(c).unwrap_or("").to_string())
                .into()
        })
        .collect();
    assert_eq!(
        bound,
        vec![(
            "WAN-IN".to_string(),
            "GigabitEthernet0/0/0".to_string(),
            "in".to_string()
        )]
    );
    assert_eq!(
        rtr.rows("acl")
            .iter()
            .filter(|r| r.get("name") == Some("WAN-IN"))
            .count(),
        5
    );
    let sw = devices.iter().find(|d| d.device_id == "br-sw-1").unwrap();
    assert!(
        sw.rows("fw_binding").is_empty(),
        "{:#?}",
        sw.rows("fw_binding")
    );
}

/// The distribution pair's IPv6 management access list, rule by rule, a
/// host as /128, kept apart from the IPv4 lists by its type.
#[test]
fn an_ipv6_access_list_is_read_rule_by_rule() {
    let reader = Reader::new();
    let devices = collected(&reader, &campus());
    let dist = devices.iter().find(|d| d.device_id == "dist-2").unwrap();
    let rules: Vec<(String, String, String, String, String, String, String)> = dist
        .rows("acl")
        .iter()
        .filter(|r| r.get("type") == Some("ipv6"))
        .map(|r| {
            ["name", "seq", "action", "proto", "src", "dst", "dst_port"]
                .map(|c| r.get(c).unwrap_or("").to_string())
                .into()
        })
        .collect();
    assert_eq!(
        rules,
        vec![
            (
                "MGMT-SSH-V6".to_string(),
                "10".to_string(),
                "permit".to_string(),
                "tcp".to_string(),
                "2001:db8:ff::/64".to_string(),
                "any".to_string(),
                "eq 22".to_string()
            ),
            (
                "MGMT-SSH-V6".into(),
                "20".into(),
                "permit".into(),
                "tcp".into(),
                "2001:db8:64::40/128".into(),
                "any".into(),
                "eq 22".into()
            ),
            (
                "MGMT-SSH-V6".into(),
                "30".into(),
                "deny".into(),
                "ipv6".into(),
                "any".into(),
                "any".into(),
                String::new()
            ),
        ]
    );
    assert_eq!(
        dist.rows("acl")
            .iter()
            .filter(|r| r.get("type") != Some("ipv6"))
            .count(),
        5,
        "the IPv4 lists are still there"
    );
}

/// Over SSH the firewall answers its forwarding table and routed
/// interfaces in text, which is read: every forwarding entry with its
/// virtual router, the attached ones connected, the route to HQ out of the
/// tunnel interface, and each routed interface with its address and zone.
#[test]
fn a_palo_alto_s_forwarding_table_and_routed_interfaces_are_read_over_ssh() {
    let reader = Reader::new();
    let net = edge();
    let all = pa(&reader, &net, "show routing fib");
    let fib: Vec<&Normalised> = all.iter().filter(|n| n.table == "fib").collect();
    assert_eq!(fib.len(), 12, "{fib:#?}");
    assert!(fib.iter().all(|n| col(n, "vrf") == Some("default")));
    let default = fib
        .iter()
        .find(|n| col(n, "prefix") == Some("0.0.0.0/0"))
        .unwrap();
    assert_eq!(
        (col(default, "next_hop"), col(default, "interface")),
        (Some("203.0.113.9"), Some("ethernet1/1"))
    );
    let attached = fib
        .iter()
        .find(|n| col(n, "prefix") == Some("10.60.0.0/30"))
        .unwrap();
    assert_eq!(
        (
            col(attached, "next_hop"),
            col(attached, "proto"),
            col(attached, "interface")
        ),
        (None, Some("connected"), Some("ethernet1/2"))
    );
    let hq = fib
        .iter()
        .find(|n| col(n, "prefix") == Some("10.100.0.0/16"))
        .unwrap();
    assert_eq!(
        (col(hq, "next_hop"), col(hq, "interface")),
        (None, Some("tunnel.1"))
    );
    let peer = fib
        .iter()
        .find(|n| col(n, "prefix") == Some("192.0.2.30/32"))
        .unwrap();
    assert_eq!(
        (col(peer, "next_hop"), col(peer, "interface")),
        (Some("203.0.113.9"), Some("ethernet1/1"))
    );
    let facts = pa(&reader, &net, "show routing interface");
    let ips: Vec<(Option<&str>, Option<&str>)> = facts
        .iter()
        .filter(|n| n.table == "ip_address")
        .map(|n| (col(n, "interface"), col(n, "ip")))
        .collect();
    // The tunnel interface is routed and has no address of its own.
    assert_eq!(
        ips,
        vec![
            (Some("ethernet1/1"), Some("203.0.113.10/29")),
            (Some("ethernet1/2"), Some("10.60.0.1/30")),
            (Some("ethernet1/3"), Some("172.20.60.1/24")),
            (Some("tunnel.1"), None)
        ]
    );
    let zones: Vec<Option<&str>> = facts
        .iter()
        .filter(|n| n.table == "interface")
        .map(|n| n.extra.get("zone").and_then(|v| v.as_str()))
        .collect();
    assert_eq!(
        zones,
        vec![Some("untrust"), Some("trust"), Some("dmz"), Some("vpn")]
    );
    // A firewall with no HA and no forwarding rules gives none.
    for command in ["show high-availability state", "show pbf rule all"] {
        assert!(pa(&reader, &net, command).is_empty(), "{command}");
    }
}

/// With CDP, LLDP and spanning tree all out of reach, the forwarding tables
/// name each cable: a switch whose MAC another learns on a port, with no
/// third switch seen between them, is cabled to that port, its own port the
/// one facing the first switch's side. The access switches below SW-2 never
/// learn SW-2's MAC and see only the core, yet are cabled to SW-2, since SW-2
/// learns the core on one port and each of them on another. On the quiet
/// campus the forwarding tables agree with the cables spanning tree drew,
/// and draw nothing across the unmanaged switch.
#[test]
fn the_forwarding_tables_name_each_cable_when_nothing_else_can() {
    let reader = Reader::new();
    let load = |n: &str| {
        Network::load(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("networks")
                .join(n),
        )
        .unwrap()
    };
    let g = corelens_topology::build(&collected(&reader, &load("chain-quiet")));
    let name = |id: &str| g.node(id).map(|n| n.name.clone()).unwrap_or_default();
    let mut cables: Vec<(String, String, String, String)> = g
        .links
        .iter()
        .filter(|l| l.kind == corelens_topology::LinkKind::Fdb)
        .map(|l| {
            let (a, b) = if name(&l.a.node) < name(&l.b.node) {
                (&l.a, &l.b)
            } else {
                (&l.b, &l.a)
            };
            (
                name(&a.node),
                a.port.clone().unwrap_or_default(),
                name(&b.node),
                b.port.clone().unwrap_or_default(),
            )
        })
        .collect();
    cables.sort();
    assert_eq!(
        cables,
        vec![
            (
                "CORE-1".to_string(),
                "GigabitEthernet1/0/1".to_string(),
                "SW-2".to_string(),
                "GigabitEthernet1/0/48".to_string()
            ),
            (
                "SW-2".into(),
                "GigabitEthernet1/0/1".into(),
                "SW-3".into(),
                "GigabitEthernet1/0/48".into()
            ),
            (
                "SW-2".into(),
                "GigabitEthernet1/0/2".into(),
                "SW-4".into(),
                "GigabitEthernet1/0/48".into()
            ),
        ]
    );
    let core_sw3 = g.links.iter().any(|l| {
        [name(&l.a.node), name(&l.b.node)].contains(&"CORE-1".to_string())
            && [name(&l.a.node), name(&l.b.node)].contains(&"SW-3".to_string())
    });
    assert!(!core_sw3, "SW-2 is between the core and SW-3");
    let g = corelens_topology::build(&collected(&reader, &load("campus-quiet")));
    assert!(
        g.links
            .iter()
            .all(|l| l.kind != corelens_topology::LinkKind::Fdb),
        "spanning tree and LACP drew every quiet campus cable: {:#?}",
        g.links
            .iter()
            .filter(|l| l.kind == corelens_topology::LinkKind::Fdb)
            .collect::<Vec<_>>()
    );
    let agreed = g
        .links
        .iter()
        .filter(|l| {
            l.evidence
                .iter()
                .any(|e| e.note.starts_with("Forwarding tables"))
        })
        .count();
    assert_eq!(
        agreed, 3,
        "the forwarding tables agree with the two single uplinks and the LACP bundle"
    );
}

/// Each column of each row of a collected table, in order.
fn table(d: &corelens_topology::DeviceIn, table: &str, columns: &[&str]) -> Vec<Vec<String>> {
    d.rows(table)
        .iter()
        .map(|r| {
            columns
                .iter()
                .map(|c| r.get(c).unwrap_or("").to_string())
                .collect()
        })
        .collect()
}

fn strings(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|r| r.iter().map(|s| s.to_string()).collect())
        .collect()
}

/// A leaf of the NX-OS fabric: its access lists rule by rule with their
/// hits where the list keeps statistics, the users' list on their gateway,
/// the lists that guard the terminal lines and NTP, and its RADIUS server
/// with its group and VRF. A spine, with no users' gateway, applies no
/// users' list.
#[test]
fn an_nx_os_switch_s_access_lists_their_bindings_and_its_radius_server_are_facts() {
    let reader = Reader::new();
    let devices = collected(&reader, &fabric());
    let leaf = devices.iter().find(|d| d.device_id == "leaf-1").unwrap();
    assert_eq!(
        table(
            leaf,
            "acl",
            &["name", "type", "seq", "action", "proto", "src", "dst", "dst_port", "hits"]
        ),
        strings(&[
            &[
                "MGMT-SSH",
                "ipv4",
                "10",
                "permit",
                "tcp",
                "10.255.32.0/24",
                "any",
                "eq 22",
                "1520"
            ],
            &[
                "MGMT-SSH",
                "ipv4",
                "20",
                "permit",
                "udp",
                "10.255.32.0/24",
                "any",
                "eq snmp",
                "8851"
            ],
            &["MGMT-SSH", "ipv4", "30", "deny", "ip", "any", "any", "", "11"],
            &[
                "NTP-SERVERS",
                "ipv4",
                "10",
                "permit",
                "ip",
                "10.255.32.250/32",
                "any",
                "",
                ""
            ],
            &["USERS-IN", "ipv4", "10", "deny", "tcp", "any", "any", "eq 445", "3"],
            &["USERS-IN", "ipv4", "20", "permit", "ip", "any", "any", "", "412880"],
            &[
                "MGMT-SSH-V6",
                "ipv6",
                "10",
                "permit",
                "tcp",
                "2001:db8:ff::/64",
                "any",
                "eq 22",
                ""
            ],
            &[
                "MGMT-SSH-V6",
                "ipv6",
                "20",
                "deny",
                "ipv6",
                "any",
                "any",
                "",
                ""
            ],
        ])
    );
    assert_eq!(
        table(leaf, "fw_binding", &["policy", "interface", "direction"]),
        strings(&[
            &["USERS-IN", "Vlan200", "in"],
            &["MGMT-SSH", "vty", "in"],
            &["MGMT-SSH-V6", "vty", "in"],
            &["NTP-SERVERS", "ntp", "peer"]
        ])
    );
    // The configuration's row, then the server's statistics, asked once the
    // configuration named it: the switch does not monitor it.
    assert_eq!(
        table(
            leaf,
            "aaa_server",
            &["proto", "address", "auth_port", "state"]
        ),
        strings(&[
            &["radius", "10.255.32.245", "", ""],
            &["radius", "10.255.32.245", "", "not monitored"]
        ])
    );
    let radius = &leaf.rows("aaa_server")[0];
    assert_eq!(
        (
            radius.extra.get("group").and_then(|v| v.as_str()),
            radius.extra.get("vrf").and_then(|v| v.as_str())
        ),
        (Some("RADIUS-MGMT"), Some("management"))
    );
    let stats = &leaf.rows("aaa_server")[1];
    assert_eq!(
        (
            stats.command.as_str(),
            stats.extra.get("auth_timeouts").and_then(|v| v.as_str())
        ),
        ("show_radius_server_statistics", Some("0"))
    );
    let spine = devices.iter().find(|d| d.device_id == "spine-1").unwrap();
    assert!(
        spine
            .rows("fw_binding")
            .iter()
            .all(|r| r.get("policy") != Some("USERS-IN")),
        "{:#?}",
        spine.rows("fw_binding")
    );
    assert!(spine
        .rows("acl")
        .iter()
        .all(|r| r.get("name") != Some("USERS-IN")));
}

/// An EX2300 of the Junos access network: each filter's terms are rules,
/// and a term that counts into a counter has that counter's packets as its
/// hits, from `show firewall`; no counter is a rule of its own. The
/// management filter is applied to its management interface and the
/// users' filter to its user port, and its RADIUS and TACACS+ servers are
/// facts, the TACACS+ one from a group. The secret in the configuration is
/// never one of them.
#[test]
fn a_junos_switch_s_filters_counters_bindings_and_aaa_servers_are_facts() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("access-junos"),
    )
    .unwrap();
    let devices = collected(&reader, &net);
    let j1 = devices.iter().find(|d| d.device_id == "acc-j1").unwrap();
    let rules: Vec<Vec<String>> = table(
        j1,
        "acl",
        &[
            "name", "type", "seq", "action", "proto", "src", "dst", "dst_port", "hits",
        ],
    );
    assert_eq!(
        rules,
        strings(&[
            &[
                "MGMT-IN",
                "ipv4",
                "allow-mgmt-net",
                "permit",
                "tcp, udp",
                "10.255.7.0/24",
                "any",
                "eq ssh snmp",
                "22751"
            ],
            &[
                "MGMT-IN",
                "ipv4",
                "allow-servers",
                "permit",
                "",
                "10.255.7.245/32, 10.255.7.246/32, 10.255.7.250/32",
                "any",
                "",
                ""
            ],
            &[
                "MGMT-IN",
                "ipv4",
                "allow-icmp",
                "permit",
                "icmp",
                "any",
                "any",
                "",
                ""
            ],
            &[
                "MGMT-IN",
                "ipv4",
                "deny-rest",
                "deny",
                "",
                "any",
                "any",
                "",
                "212"
            ],
            &[
                "USERS-IN",
                "ethernet-switching",
                "block-mgmt",
                "deny",
                "",
                "any",
                "10.255.7.0/24",
                "",
                "63"
            ],
            &[
                "USERS-IN",
                "ethernet-switching",
                "allow-rest",
                "permit",
                "",
                "any",
                "any",
                "",
                ""
            ],
        ])
    );
    let deny = j1
        .rows("acl")
        .iter()
        .find(|r| r.get("seq") == Some("deny-rest"))
        .unwrap();
    assert_eq!(
        deny.extra.get("counter").and_then(|v| v.as_str()),
        Some("mgmt-denied"),
        "the term names the counter its hits are under"
    );
    assert_eq!(
        (
            deny.command.as_str(),
            deny.extra.get("hits_from").and_then(|v| v.as_str()),
            deny.extra.get("bytes").and_then(|v| v.as_str())
        ),
        (
            "show_configuration_firewall",
            Some("show_firewall"),
            Some("12720")
        )
    );
    assert!(
        j1.rows("policy_route").is_empty(),
        "no term steers traffic elsewhere"
    );
    assert_eq!(
        table(j1, "fw_binding", &["policy", "interface", "direction"]),
        strings(&[
            &["USERS-IN", "ge-0/0/12.0", "in"],
            &["MGMT-IN", "irb.99", "in"]
        ])
    );
    assert_eq!(
        table(
            j1,
            "aaa_server",
            &["proto", "address", "auth_port", "acct_port"]
        ),
        strings(&[
            &["radius", "10.255.7.245", "1812", "1813"],
            &["tacacs+", "10.255.7.246", "49", ""]
        ])
    );
    assert!(j1
        .rows("aaa_server")
        .iter()
        .all(|r| !format!("{:?}", r.extra).contains("FAKENOTASECRET")));
    let j2 = devices.iter().find(|d| d.device_id == "acc-j2").unwrap();
    assert_eq!(
        table(j2, "fw_binding", &["policy", "interface"]),
        strings(&[&["USERS-IN", "ge-0/0/5.0"], &["MGMT-IN", "irb.99"]])
    );
}

/// The campus distribution switch: the lists that guard its terminal
/// lines, IPv4 and IPv6, and NTP are bindings beside its interfaces'.
/// No interface has IPv6, so `show ipv6 interface` binds nothing.
#[test]
fn an_ios_switch_s_terminal_line_and_ntp_lists_are_bindings() {
    let reader = Reader::new();
    let devices = collected(&reader, &campus());
    let dist = devices.iter().find(|d| d.device_id == "dist-1").unwrap();
    let guards: Vec<Vec<String>> = dist
        .rows("fw_binding")
        .iter()
        .filter(|r| r.command == "show_running_config_section_line_vty_ntp_access_group")
        .map(|r| {
            ["policy", "interface", "direction"]
                .iter()
                .map(|c| r.get(c).unwrap_or("").to_string())
                .collect()
        })
        .collect();
    assert_eq!(
        guards,
        strings(&[
            &["MGMT-SSH", "vty 0 4", "in"],
            &["MGMT-SSH-V6", "vty 0 4", "in"],
            &["MGMT-SSH", "vty 5 15", "in"],
            &["MGMT-SSH-V6", "vty 5 15", "in"],
            &["NTP-SERVERS", "ntp", "peer"]
        ])
    );
    assert!(dist
        .rows("fw_binding")
        .iter()
        .all(|r| r.command != "show_ipv6_interface"));
}

/// The campus distribution switch as if its users' gateway ran IPv6 with
/// a traffic filter each way: `show ipv6 interface`, read through the IOS
/// catalog's own step, binds each filter to the interface and direction it
/// names, under that step. The reply is laid over the simulated one, which
/// has no IPv6, and is reconstructed from the IPv6 command reference's
/// layout with invented addresses, not captured.
#[test]
fn an_ios_switch_s_ipv6_traffic_filters_are_bindings_through_the_catalog() {
    let reader = Reader::new();
    let mut net = campus();
    let dist = net
        .devices
        .iter_mut()
        .find(|d| d.spec.name == "DIST-1")
        .unwrap();
    let ipv6 = "Vlan10 is up, line protocol is up
  IPv6 is enabled, link-local address is FE80::10
  No Virtual link-local address(es):
  Global unicast address(es):
    2001:DB8:10::2, subnet is 2001:DB8:10::/64
  Joined group address(es):
    FF02::1
    FF02::2
  MTU is 1500 bytes
  ICMP error messages limited to one every 100 milliseconds
  ICMP redirects are enabled
  Input features: Access List
  Inbound access list USERS6-IN
  Output features: Access List
  Outgoing access list USERS6-OUT
  ND DAD is enabled, number of DAD attempts: 1
Vlan20 is up, line protocol is up
  IPv6 is enabled, link-local address is FE80::20
  Global unicast address(es):
    2001:DB8:20::2, subnet is 2001:DB8:20::/64
  MTU is 1500 bytes
  Inbound access list is not set
";
    assert!(
        dist.replies
            .insert(slug("show ipv6 interface"), ipv6.into())
            .is_some(),
        "the simulated switch answers the command"
    );
    let devices = collected(&reader, &net);
    let dist = devices.iter().find(|d| d.device_id == "dist-1").unwrap();
    let bound: Vec<Vec<String>> = dist
        .rows("fw_binding")
        .iter()
        .filter(|r| r.command == "show_ipv6_interface")
        .map(|r| {
            ["policy", "interface", "direction"]
                .iter()
                .map(|c| r.get(c).unwrap_or("").to_string())
                .collect()
        })
        .collect();
    assert_eq!(
        bound,
        strings(&[
            &["USERS6-IN", "Vlan10", "in"],
            &["USERS6-OUT", "Vlan10", "out"]
        ])
    );
    let ios = reader
        .catalogs
        .iter()
        .find(|c| c.os == "cisco_ios")
        .unwrap();
    let step = ios
        .commands
        .iter()
        .find(|c| c.id == "show_ipv6_interface")
        .unwrap();
    assert_eq!(
        (step.cmd.as_str(), step.gate.as_str()),
        ("show ipv6 interface", "always"),
        "asked of every IOS device"
    );
}

/// Junos's configuration is asked with `display inheritance`: without it,
/// what a group applies (a site's RADIUS servers in `groups`, a filter set
/// on an interface range in a group) is not in the reply.
#[test]
fn the_junos_configuration_is_asked_with_what_its_groups_apply() {
    let reader = Reader::new();
    let junos = reader
        .catalogs
        .iter()
        .find(|c| c.os == "juniper_junos")
        .unwrap();
    for id in [
        "show_configuration_firewall",
        "show_configuration_interfaces",
        "show_configuration_system_radius_server",
        "show_configuration_system_tacplus_server",
    ] {
        let c = junos
            .commands
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("no {id}"));
        assert!(
            c.cmd.ends_with(" | display inheritance | display xml"),
            "{id}: {}",
            c.cmd
        );
    }
}

/// A network as a run stores it: `collected`, with each device's answer to
/// its catalog's fingerprint question and the role that answer hints.
fn as_a_run_stores(reader: &Reader, net: &Network) -> Vec<corelens_topology::DeviceIn> {
    let mut devices = collected(reader, net);
    for (stored, sim) in devices.iter_mut().zip(&net.devices) {
        let os = catalog_of(sim.spec.platform);
        let catalog = reader.catalogs.iter().find(|c| c.os == os).unwrap();
        let version = catalog
            .fingerprint
            .as_ref()
            .and_then(|f| sim.reply_to(&f.probe))
            .cloned()
            .unwrap_or_default();
        // As the run stores it: `unknown` where no hint read a role.
        stored.role = Some(corelens_collect::capabilities::role_hint(catalog, &version));
        stored.version_text = version;
    }
    devices
}

/// What the page is handed for a network a collection read.
fn view_of(reader: &Reader, network: &str) -> corelens_topology::crawl_view::CrawlView {
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join(network),
    )
    .unwrap();
    view_of_a_network(reader, &net)
}

fn view_of_a_network(reader: &Reader, net: &Network) -> corelens_topology::crawl_view::CrawlView {
    let devices = as_a_run_stores(reader, net);
    corelens_topology::crawl_view::view(&corelens_topology::build(&devices))
}

type DevicePorts = std::collections::BTreeSet<(String, String)>;

/// Every port a device's spanning tree holds back, as device and port.
fn held_back(view: &corelens_topology::crawl_view::CrawlView) -> DevicePorts {
    let mut out = DevicePorts::new();
    for d in &view.devices {
        for instance in &d.details.spanning_tree {
            for p in instance.ports.iter().filter(|p| p.is_blocked()) {
                out.insert((d.hostname.clone(), p.port.clone()));
            }
        }
    }
    out
}

fn device_ports(pairs: &[(&str, &str)]) -> DevicePorts {
    pairs
        .iter()
        .map(|(d, p)| (d.to_string(), p.to_string()))
        .collect()
}

/// A redundant uplink spanning tree blocks is in what a collection hands
/// the page, on the port the device lists its neighbour on, so the cable
/// is known as blocked and its ring is no loop: each campus access
/// switch's second uplink (IOS-XE, rapid PVST+) and the Comware access
/// switch's second uplink (MSTP, `ALTE DISCARDING`).
#[test]
fn a_collected_switch_s_blocked_uplinks_reach_the_page() {
    let reader = Reader::new();
    let campus = view_of(&reader, "campus");
    assert_eq!(
        held_back(&campus),
        device_ports(&[
            ("ACC-1", "Te1/1/3"),
            ("ACC-2", "Te1/1/3"),
            ("ACC-3", "Te1/1/3")
        ])
    );
    let multi = view_of(&reader, "multivendor-campus");
    assert_eq!(
        held_back(&multi),
        device_ports(&[("CW-ACC-1", "Ten-GigabitEthernet1/0/50")])
    );
    for (view, far) in [(&campus, "DIST-2"), (&multi, "CW-CORE-1")] {
        for (device, port) in held_back(view) {
            let d = view.devices.iter().find(|d| d.hostname == device).unwrap();
            assert!(
                d.neighbors
                    .iter()
                    .any(|n| n.short_name == far
                        && n.local_interface.as_deref() == Some(port.as_str())),
                "{device} {port} is no port it lists {far} on: {:?}",
                d.neighbors
            );
        }
    }
}

/// What a crawl of the same switch reads off its own lines, a collection
/// hands the page too: each port's link, its mode and VLAN, the VLANs and
/// how long the switch has been up. The page's inventory, its rules about
/// ports and its roles read these.
/// An ArubaOS-Switch lists each port's VLANs with how it carries them: a
/// desk port with a phone's VLAN tagged beside the computer's is an access
/// port, and an uplink is a trunk that names what it carries.
#[test]
fn an_arubaos_switch_s_desk_port_is_no_trunk_and_its_uplink_names_its_vlans() {
    let reader = Reader::new();
    let mut net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("office-mixed"),
    )
    .unwrap();
    let block = |port: &str, users: &str, management: &str| {
        let mut out = format!(" Status and Counters - VLAN Information - for ports {port}\n\n  VLAN ID Name                 | Status     Voice Jumbo Mode\n  ------- -------------------- + ---------- ----- ----- --------\n  10      USERS                | Port-based No    No    {users}\n  20      VOICE                | Port-based Yes   No    Tagged\n");
        if !management.is_empty() {
            out.push_str(&format!(
                "  99      MGMT                 | Port-based No    No    {management}\n"
            ));
        }
        out + "\n"
    };
    let sw = net
        .devices
        .iter_mut()
        .find(|d| d.spec.name == "SW-ACC-1")
        .unwrap();
    sw.replies.insert(
        "show-vlans-ports-all-detail".into(),
        block("3", "Untagged", "") + &block("49", "Tagged", "Untagged"),
    );
    let stored = as_a_run_stores(&reader, &net);
    let view = corelens_topology::crawl_view::view(&corelens_topology::build(&stored));
    let sw = view
        .devices
        .iter()
        .find(|d| d.hostname == "SW-ACC-1")
        .unwrap();
    let port = |name: &str| {
        let p = sw
            .details
            .port_vlans
            .iter()
            .find(|p| p.port == name)
            .unwrap_or_else(|| panic!("no {name} in {:?}", sw.details.port_vlans));
        (p.mode.as_str(), p.vlan, p.trunk_vlans.clone())
    };
    assert_eq!(port("3"), ("access", Some(10), vec![]));
    assert_eq!(port("49"), ("trunk", Some(99), vec![10, 20, 99]));
}

#[test]
fn a_collected_switch_s_ports_vlans_and_uptime_reach_the_page() {
    let reader = Reader::new();
    let campus = view_of(&reader, "campus");
    let acc = campus
        .devices
        .iter()
        .find(|d| d.hostname == "ACC-1")
        .unwrap();
    let count = |status: &str| {
        acc.details
            .ports
            .iter()
            .filter(|p| p.status == status)
            .count()
    };
    assert_eq!(
        (count("connected"), count("notconnect"), count("disabled")),
        (10, 20, 23),
        "{:?}",
        acc.details.ports
    );
    let port = |name: &str| {
        let p = acc
            .details
            .ports
            .iter()
            .find(|p| p.port == name)
            .unwrap_or_else(|| panic!("no {name}"));
        (p.status.as_str(), p.vlan.as_str())
    };
    assert_eq!(port("Gi1/0/1"), ("connected", "10"));
    assert_eq!(port("Te1/1/3"), ("connected", "trunk"));
    assert_eq!(port("Po1"), ("connected", "trunk"));
    let mode = |name: &str| {
        let p = acc
            .details
            .port_vlans
            .iter()
            .find(|p| p.port == name)
            .unwrap_or_else(|| panic!("no {name}"));
        (p.mode.as_str(), p.vlan)
    };
    assert_eq!(mode("Gi1/0/1"), ("access", Some(10)));
    assert_eq!(mode("Te1/1/3").0, "trunk");
    let ids: Vec<u16> = acc.details.vlans.iter().map(|v| v.id).collect();
    for id in [10, 20, 30, 99] {
        assert!(ids.contains(&id), "{ids:?}");
    }
    // `26 weeks, 1 day, 6 hours, 4 minutes`.
    assert_eq!(acc.details.uptime_seconds, Some(15_833_040));
    // `Total output drops: 38` on the first user port.
    let counted = acc
        .details
        .counters
        .iter()
        .find(|c| c.port == "GigabitEthernet1/0/1")
        .expect("the port's counters");
    assert_eq!(
        (
            counted.input_errors,
            counted.output_drops,
            counted.duplex_speed.as_deref()
        ),
        (0, 38, Some("Full-duplex, 1000Mb/s"))
    );
    // The switch's own trees: the root of the access VLANs is the first
    // distribution switch, reached through the bundle.
    let tree = acc
        .details
        .spanning_tree
        .iter()
        .find(|i| i.vlan == Some(10))
        .unwrap();
    assert!(!tree.is_root);
    assert_eq!(tree.root_port.as_deref(), Some("Port-channel1"));
    let dist = campus
        .devices
        .iter()
        .find(|d| d.hostname == "DIST-1")
        .unwrap();
    assert!(dist.details.spanning_tree.iter().all(|i| i.is_root));

    // Another vendor's words for the same: a port that holds the switch's
    // own address is routed, however its VLAN listing reads.
    let multi = view_of(&reader, "multivendor-campus");
    let fsw = multi
        .devices
        .iter()
        .find(|d| d.hostname == "FSW-1")
        .unwrap();
    let trunks: Vec<&str> = fsw
        .details
        .port_vlans
        .iter()
        .filter(|p| p.mode == "trunk")
        .map(|p| p.port.as_str())
        .collect();
    assert_eq!(trunks, ["port49"]);
    for name in ["CW-CORE-1", "CW-ACC-1"] {
        let d = multi.devices.iter().find(|d| d.hostname == name).unwrap();
        assert_eq!(
            d.class,
            corelens_discover::types::DeviceClass::Switch,
            "{name}"
        );
        assert!(!d.details.ports.is_empty(), "{name}");
    }
}

/// The campus with one bridging loop: ACC-1's second uplink filters
/// spanning tree's frames, so nothing holds it back and it forwards in
/// every VLAN beside the first. Kept here and not among the network's
/// scenarios, which are faults a diagnosis is scored on finding.
fn campus_with_a_loop() -> Network {
    let healthy = campus();
    let scenario = corelens_sim::network::Scenario {
        name: "uplink-filters-spanning-tree".into(),
        fault: "ACC-1's Te1/1/3 filters spanning tree's frames and forwards".into(),
        symptom: "The network slows to a stop".into(),
        expect: Default::default(),
        overrides: vec![corelens_sim::network::Override {
            device: "ACC-1".into(),
            command: Some("show spanning-tree".into()),
            replace: vec![corelens_sim::network::Replace {
                from: "Te1/1/3             Altn BLK".into(),
                to: "Te1/1/3             Desg FWD".into(),
            }],
            ..Default::default()
        }],
        dir: PathBuf::new(),
    };
    healthy.with(&scenario).unwrap()
}

/// The name the campus with a loop has in the page's fixture.
const LOOPED: &str = "campus-with-a-loop";

/// The simulated networks whose collected view the page's own tests read:
/// every one there is, and the campus with a loop.
const PAGE_NETWORKS: &[&str] = &[
    "access-junos",
    "branch-fortigate",
    "campus",
    "campus-flood",
    "campus-quiet",
    LOOPED,
    "chain-quiet",
    "datacenter-rack",
    "edge-and-rack",
    "edge-paloalto",
    "fabric",
    "firewall-contexts",
    "multivendor-campus",
    "office-mixed",
    "site-asa",
    "site-ftd-eos",
    "wireless-9800",
];

/// One device of a view as the page's fixture keeps it: whole, but for
/// its bulk. A routing table is kept as one route of each protocol, a
/// port list as the ports that are up, and the VLAN list and the error
/// counters are left out.
fn for_the_page(device: &corelens_discover::crawl::CrawledDevice) -> Value {
    let mut v = serde_json::to_value(device).unwrap();
    let o = v.as_object_mut().unwrap();
    if let Some(Value::Array(routes)) = o.get_mut("routes") {
        let mut seen = std::collections::BTreeSet::new();
        routes.retain(|r| seen.insert(r["protocol"].as_str().unwrap_or_default().to_string()));
    }
    if let Some(Value::Array(ports)) = o.get_mut("ports") {
        ports.retain(|p| p["status"] == "connected");
    }
    o.remove("vrfRoutes");
    o.remove("vlans");
    o.remove("counters");
    v
}

/// No device of a simulated network has an address nothing can have: the
/// first of its own subnet, which names the subnet, or the last, which is
/// its broadcast address, by the prefix length its own replies give.
#[test]
fn no_simulated_device_has_its_subnet_s_own_or_broadcast_address() {
    let reader = Reader::new();
    let mut wrong = Vec::new();
    let mut read = 0;
    let folders = std::fs::read_dir(repo().join("crates/corelens-sim/networks")).unwrap();
    for folder in folders.filter_map(|e| e.ok()).map(|e| e.path()) {
        if !folder.join("network.yaml").is_file() {
            continue;
        }
        let net = Network::load(&folder).unwrap();
        for d in collected(&reader, &net) {
            for r in d.rows("ip_address") {
                let Some(ip) = r.get("ip") else { continue };
                let (ip, len) = corelens_topology::identity::split_prefix(ip, r.get("prefixlen"));
                let (Ok(ip), Some(len)) = (ip.parse::<std::net::Ipv4Addr>(), len) else {
                    continue;
                };
                // A point-to-point pair uses both, and a host is one address.
                if ip.is_unspecified() || !(1..=30).contains(&len) {
                    continue;
                }
                read += 1;
                let host = u32::from(ip) & (u32::MAX >> len);
                if host == 0 || host == u32::MAX >> len {
                    wrong.push(format!("{} {}: {ip}/{len}", net.spec.name, d.device_id));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(read > 100, "only {read} addresses were read");
}

/// The page reads this file in `src/lib/collectedNetworks.test.ts`: the
/// findings and the roles it gives whole networks are tested on what
/// a collection of each really hands it. One device a line. Rewritten with
/// `UPDATE_PAGE_FIXTURE=1`; otherwise a drift fails here.
#[test]
fn the_page_s_fixture_of_collected_networks_is_what_a_collection_hands_it() {
    let there_are: std::collections::BTreeSet<String> =
        std::fs::read_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().join("network.yaml").is_file())
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
    let kept: std::collections::BTreeSet<String> = PAGE_NETWORKS
        .iter()
        .filter(|n| **n != LOOPED)
        .map(|n| n.to_string())
        .collect();
    assert_eq!(kept, there_are, "a network the page's tests do not read");

    let reader = Reader::new();
    let mut json = String::from("{\n");
    for (i, name) in PAGE_NETWORKS.iter().enumerate() {
        let view = if *name == LOOPED {
            view_of_a_network(&reader, &campus_with_a_loop())
        } else {
            view_of(&reader, name)
        };
        json.push_str(&format!("{}: [\n", serde_json::to_string(name).unwrap()));
        let lines: Vec<String> = view
            .devices
            .iter()
            .map(|d| serde_json::to_string(&for_the_page(d)).unwrap())
            .collect();
        json.push_str(&lines.join(",\n"));
        json.push_str(if i + 1 == PAGE_NETWORKS.len() {
            "\n]\n"
        } else {
            "\n],\n"
        });
    }
    json.push_str("}\n");
    let path = repo().join("src/lib/fixtures/collected-networks.json");
    if std::env::var("UPDATE_PAGE_FIXTURE").is_ok() {
        std::fs::write(&path, &json).unwrap();
    }
    // Not `assert_eq!`: a drift would print both files whole.
    assert!(
        std::fs::read_to_string(&path).unwrap_or_default() == json,
        "{} is not what a collection hands the page now: rerun with UPDATE_PAGE_FIXTURE=1 and check the page's tests",
        path.display()
    );
}

/// The page reads this file in `src/lib/ipamDiscovered.test.ts`: what the
/// address register makes of three networks is tested on what a collection of
/// each hands it. Each device's addresses, its connected routes whole and
/// what it answers for that is nobody's own, one device a line. Rewritten
/// with `UPDATE_PAGE_FIXTURE=1`; otherwise a drift fails here.
#[test]
fn the_page_s_fixture_of_discovered_addresses_is_what_a_collection_hands_it() {
    let reader = Reader::new();
    let networks: Vec<String> = ["campus", "edge-paloalto", "fabric"]
        .iter()
        .map(|name| {
            let lines: Vec<String> = view_of(&reader, name)
                .devices
                .iter()
                .map(|d| {
                    let mut v = serde_json::to_value(d).unwrap();
                    let o = v.as_object_mut().unwrap();
                    if let Some(Value::Array(routes)) = o.get_mut("routes") {
                        routes.retain(|r| r["protocol"] == "connected");
                    }
                    for list in ["attached", "neighbors", "portChannels"] {
                        o.insert(list.into(), serde_json::json!([]));
                    }
                    for left_out in [
                        "ports",
                        "portVlans",
                        "spanningTree",
                        "vlans",
                        "vrfRoutes",
                        "counters",
                        "tunnels",
                        "evidence",
                    ] {
                        o.remove(left_out);
                    }
                    serde_json::to_string(&v).unwrap()
                })
                .collect();
            format!("\"{name}\": [\n{}\n]", lines.join(",\n"))
        })
        .collect();
    let json = format!("{{\n{}\n}}\n", networks.join(",\n"));
    let path = repo().join("src/lib/fixtures/discovered-addresses.json");
    if std::env::var("UPDATE_PAGE_FIXTURE").is_ok() {
        std::fs::write(&path, &json).unwrap();
    }
    assert!(
        std::fs::read_to_string(&path).unwrap_or_default() == json,
        "{} is not what a collection hands the page now: rerun with UPDATE_PAGE_FIXTURE=1 and check the page's tests",
        path.display()
    );
}

/// What a run of the campus has read when it is stopped, or when it was
/// pointed at part of it: the devices it got to, and the tables it had of
/// each by then (`None`: all of them).
type Read<'a> = &'a [(&'a [&'a str], Option<&'a [&'a str]>)];

/// The campus as a run that read only that much of it hands it to the
/// page. A device with tables missing is marked as the run marks it.
fn campus_read_so_far(
    stored: &[corelens_topology::DeviceIn],
    read: Read<'_>,
) -> corelens_topology::crawl_view::CrawlView {
    let mut devices = Vec::new();
    let mut cut: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (names, tables) in read {
        for name in *names {
            let mut d = stored
                .iter()
                .find(|d| d.prompt.starts_with(name))
                .unwrap_or_else(|| panic!("no {name}"))
                .clone();
            if let Some(tables) = tables {
                let (kept, missing): (BTreeMap<_, _>, BTreeMap<_, _>) =
                    std::mem::take(&mut d.tables)
                        .into_iter()
                        .partition(|(t, _)| tables.contains(&t.as_str()));
                d.tables = kept;
                cut.insert(name.to_string(), missing.into_keys().collect());
            }
            devices.push(d);
        }
    }
    let mut view = corelens_topology::crawl_view::view(&corelens_topology::build(&devices));
    for d in &mut view.devices {
        if let Some(not_read) = cut.get(&d.hostname) {
            d.details.incomplete = Some(corelens_discover::crawl::Incomplete {
                reason: corelens_discover::crawl::IncompleteReason::Stopped,
                not_read: not_read.clone(),
            });
        }
    }
    view
}

/// The page reads this file in `src/lib/partialReads.test.ts`: the campus of
/// `collected-networks.json` again, by runs that did not read all of it.
/// Three were stopped (once one device alone had been recognised; before
/// the port-channels had been read; and before the last switch's routes)
/// and one was pointed at two access switches. One device a line, less the
/// hosts and the ports. Rewritten with `UPDATE_PAGE_FIXTURE=1`; otherwise a
/// drift fails here.
#[test]
fn the_page_s_fixture_of_a_campus_read_in_part_is_what_a_run_hands_it() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("campus"),
    )
    .unwrap();
    let stored = as_a_run_stores(&reader, &net);
    let light: &[&str] = &["device", "neighbor", "vlan"];
    let unrouted: &[&str] = &[
        "device",
        "neighbor",
        "interface",
        "ip_address",
        "vlan",
        "trunk",
        "lag",
    ];
    let runs: [(&str, bool, Read<'_>); 4] = [
        ("stopped-at-once", true, &[(&["CORE-1"], Some(&[]))]),
        (
            "stopped-before-its-bundles",
            true,
            &[(&["CORE-1", "CORE-2", "DIST-1", "DIST-2"], Some(light))],
        ),
        (
            "stopped-near-its-end",
            true,
            &[
                (
                    &["CORE-1", "DIST-1", "DIST-2", "ACC-1", "ACC-2", "ACC-3"],
                    None,
                ),
                (&["CORE-2"], Some(unrouted)),
            ],
        ),
        ("two-access-switches", false, &[(&["ACC-1", "ACC-2"], None)]),
    ];
    let mut json = String::from("{\n");
    for (i, (name, cancelled, read)) in runs.iter().enumerate() {
        let view = campus_read_so_far(&stored, read);
        let line = |v: Value| serde_json::to_string(&v).unwrap();
        let devices: Vec<String> = view
            .devices
            .iter()
            .map(|d| {
                let mut v = for_the_page(d);
                let o = v.as_object_mut().unwrap();
                for table in ["attached", "ports", "portVlans", "spanningTree"] {
                    o.remove(table);
                }
                // The page reads it as always there.
                o.insert("attached".into(), Value::Array(Vec::new()));
                line(v)
            })
            .collect();
        let not_visited: Vec<String> = view
            .not_visited
            .iter()
            .map(|n| line(serde_json::to_value(n).unwrap()))
            .collect();
        json.push_str(&format!(
            "{}: {{\"cancelled\": {cancelled}, \"devices\": [\n{}\n], \"notVisited\": [\n{}\n]}}{}\n",
            serde_json::to_string(name).unwrap(),
            devices.join(",\n"),
            not_visited.join(",\n"),
            if i + 1 == runs.len() { "" } else { "," }
        ));
    }
    json.push_str("}\n");
    let path = repo().join("src/lib/fixtures/campus-read-in-part.json");
    if std::env::var("UPDATE_PAGE_FIXTURE").is_ok() {
        std::fs::write(&path, &json).unwrap();
    }
    assert!(
        std::fs::read_to_string(&path).unwrap_or_default() == json,
        "{} is not what a run hands the page now: rerun with UPDATE_PAGE_FIXTURE=1 and check the page's tests",
        path.display()
    );
}

/// The page reads this file in `src/lib/secondRun.test.ts`: the campus of
/// `collected-networks.json` once more, after VLAN 30 was taken off the
/// trunk from DIST-1 to ACC-3. One device a line. Rewritten with
/// `UPDATE_PAGE_FIXTURE=1`; otherwise a drift fails here.
#[test]
fn the_page_s_fixture_of_a_trunk_that_lost_a_vlan_is_what_a_run_hands_it() {
    let reader = Reader::new();
    let net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join("campus"),
    )
    .unwrap();
    let after = net
        .with(&net.scenario("vlan-missing-on-trunk").unwrap())
        .unwrap();
    let view = corelens_topology::crawl_view::view(&corelens_topology::build(&as_a_run_stores(
        &reader, &after,
    )));
    let lines: Vec<String> = view
        .devices
        .iter()
        .map(|d| serde_json::to_string(&for_the_page(d)).unwrap())
        .collect();
    let json = format!("[\n{}\n]\n", lines.join(",\n"));
    let path = repo().join("src/lib/fixtures/campus-trunk-lost-a-vlan.json");
    if std::env::var("UPDATE_PAGE_FIXTURE").is_ok() {
        std::fs::write(&path, &json).unwrap();
    }
    assert!(
        std::fs::read_to_string(&path).unwrap_or_default() == json,
        "{} is not what a run hands the page now: rerun with UPDATE_PAGE_FIXTURE=1 and check the page's tests",
        path.display()
    );
}
