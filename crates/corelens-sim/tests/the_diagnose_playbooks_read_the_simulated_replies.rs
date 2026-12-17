//! Every Diagnose step read from the simulated replies with its playbook's
//! own parser: a step that reads a reply into nothing never lets its checks
//! fire, whatever the network is doing.

use std::path::PathBuf;

use corelens_diagnose::parse::{rows, Templates};
use corelens_diagnose::playbook::{Named, Parser};
use corelens_diagnose::Library;
use corelens_sim::network::slug;
use corelens_sim::platform::Platform;
use corelens_sim::Network;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn net(name: &str) -> Network {
    Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("networks")
            .join(name),
    )
    .unwrap()
}

/// The playbook a simulated platform is diagnosed with.
fn playbook_of(platform: Platform) -> Option<&'static str> {
    Some(match platform {
        Platform::CiscoIos => "cisco_ios",
        Platform::CiscoNxos => "cisco_nxos",
        Platform::Fortios => "fortinet",
        Platform::Panos => "paloalto_panos",
        Platform::Junos => "juniper_junos",
        Platform::Aoscx => "aruba_aoscx",
        _ => return None,
    })
}

/// `(device, step id, rows or error)` for every non-path step whose reply
/// the network has.
fn read_all(net: &Network, t: &Templates) -> Vec<(String, String, Result<usize, String>)> {
    let lib = Library::load().unwrap();
    let mut out = Vec::new();
    for d in &net.devices {
        let Some(pb) = playbook_of(d.spec.platform).and_then(|p| lib.playbook(p)) else {
            continue;
        };
        for c in &pb.commands {
            if c.command.contains('{') || matches!(c.parser, Parser::Named(Named::Text)) {
                continue;
            }
            let Some(reply) = d.replies.get(&slug(&c.command)) else {
                continue;
            };
            let got = rows(&c.parser, Some(t), &pb.platform, &c.command, reply).map(|r| r.len());
            out.push((d.spec.name.clone(), c.id.clone(), got));
        }
    }
    out
}

fn templates() -> Templates {
    Templates::load(&repo().join("resources/templates/ntc")).unwrap()
}

/// Steps whose parser still fails on a simulated reply, each an open fault
/// in the parser rather than in the network.
const STILL_FAILING: &[(&str, &str, &str)] = &[
    // NX-OS prints "No spanning tree instance exists." on a switch running none.
    ("fabric", "SPINE-1", "stp_root"),
    ("fabric", "SPINE-2", "stp_root"),
];

#[test]
fn no_diagnose_step_fails_to_read_a_simulated_reply() {
    let t = templates();
    let mut failed = Vec::new();
    for n in [
        "campus",
        "wireless-9800",
        "fabric",
        "branch-fortigate",
        "edge-paloalto",
        "site-asa",
        "access-junos",
        "office-mixed",
    ] {
        for (d, id, got) in read_all(&net(n), &t) {
            if let Err(e) = got {
                if !STILL_FAILING.contains(&(n, d.as_str(), id.as_str())) {
                    failed.push(format!("{n} {d} {id}: {e}"));
                }
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn an_aaa_server_is_named_by_its_address_alone() {
    let lib = Library::load().unwrap();
    let pb = lib.playbook("cisco_ios").unwrap();
    let c = pb.command("aaa").unwrap();
    let net = net("wireless-9800");
    let reply = net
        .device("WLC-1")
        .unwrap()
        .replies
        .get(&slug(&c.command))
        .unwrap();
    let got = rows(
        &c.parser,
        Some(&templates()),
        "cisco_ios",
        &c.command,
        reply,
    )
    .unwrap();
    let hosts: Vec<String> = got
        .iter()
        .map(|r| corelens_diagnose::parse::text(r, "host"))
        .collect();
    assert_eq!(hosts, ["10.100.0.11", "10.100.0.12"]);
}

/// FortiOS 7.4's HA status, in the out-of-sync scenario: the playbook's
/// reader names the member whose configuration fell behind.
#[test]
fn a_fortigate_s_7_4_ha_status_names_the_member_out_of_sync() {
    let lib = Library::load().unwrap();
    let pb = lib.playbook("fortinet").unwrap();
    let c = pb.command("ha").unwrap();
    let base = net("branch-fortigate");
    let net = base
        .with(&base.scenario("ha-out-of-sync").unwrap())
        .unwrap();
    for device in ["FGT-1", "FGT-2"] {
        let reply = net
            .device(device)
            .unwrap()
            .replies
            .get(&slug(&c.command))
            .unwrap();
        let got = rows(&c.parser, Some(&templates()), "fortinet", &c.command, reply).unwrap();
        let text = corelens_diagnose::parse::text;
        let out: Vec<(String, String)> = got
            .iter()
            .filter(|r| text(r, "kind") == "member" && text(r, "sync") == "out-of-sync")
            .map(|r| (text(r, "member"), text(r, "serial")))
            .collect();
        assert_eq!(
            out,
            [("FGT-2".to_string(), "FAKEFGT100F002".to_string())],
            "{device}"
        );
        let cluster = got.iter().find(|r| text(r, "kind") == "cluster").unwrap();
        assert_eq!(text(cluster, "group_name"), "BR-HA");
        assert_eq!(text(cluster, "members"), "2");
    }
}

#[test]
fn a_palo_alto_s_session_count_is_its_allocated_sessions() {
    let lib = Library::load().unwrap();
    let pb = lib.playbook("paloalto_panos").unwrap();
    let c = pb.command("sessions").unwrap();
    let net = net("edge-paloalto");
    let reply = net
        .device("PA-EDGE-1")
        .unwrap()
        .replies
        .get(&slug(&c.command))
        .unwrap();
    let got = rows(
        &c.parser,
        Some(&templates()),
        "paloalto_panos",
        &c.command,
        reply,
    )
    .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(corelens_diagnose::parse::text(&got[0], "active"), "907");
    assert_eq!(corelens_diagnose::parse::text(&got[0], "max"), "1048574");
}
