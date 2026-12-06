//! The simulated edge firewall's rules that name objects, decided once its
//! objects are read from `show config running`. Its replies are read the
//! way a collection reads them, with no device and no sidecar; every
//! decision names the steps it rests on, and each of those is a reply of
//! the run with the device and the time it came.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::textfsm::Engine;
use corelens_catalog::{load_dir, Catalog};
use corelens_collect::reply::device_run_from_replies;
use corelens_collect::run::{DeviceRun, RunOptions};
use corelens_collect::tables::{across_commands, rows_for_step, rows_of};
use corelens_path::firewall::{FwVerdict, Verdict};
use corelens_path::walk::Request;
use corelens_sim::network::slug;
use corelens_sim::Network;
use corelens_topology::{DeviceIn, Row};

/// When the first device's replies came; the next one's a second later.
const RAN_AT: u64 = 1_767_225_600_000;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Each device's run, and the devices as the path builder takes them.
fn edge() -> (Vec<(String, DeviceRun)>, Vec<DeviceIn>) {
    edge_with(|_| {})
}

/// `edge`, with the firewall's `show config running` reply edited first.
fn edge_with(edit: impl Fn(&mut String)) -> (Vec<(String, DeviceRun)>, Vec<DeviceIn>) {
    let mut net = Network::load(repo().join("crates/corelens-sim/networks/edge-paloalto")).unwrap();
    for d in net
        .devices
        .iter_mut()
        .filter(|d| d.spec.name == "PA-EDGE-1")
    {
        edit(
            d.replies
                .get_mut(&slug("show config running"))
                .expect("the firewall's configuration"),
        );
    }
    let catalogs: Vec<Catalog> = load_dir(&repo().join("resources/catalog")).unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..RunOptions::default()
    };
    let mut runs = Vec::new();
    let mut inputs = Vec::new();
    for (i, d) in net.devices.iter().enumerate() {
        let os = if d.spec.name == "PA-EDGE-1" {
            "panos"
        } else {
            "cisco_ios"
        };
        let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
        let reply = |cmd: &str| d.replies.get(&slug(cmd)).cloned();
        let run = device_run_from_replies(
            catalog,
            &d.spec.address,
            &format!("{}#", d.spec.name),
            reply,
            &options,
            RAN_AT + i as u64 * 1000,
        );
        let mut stored = Vec::new();
        for r in run.results.iter().filter(|r| r.outcome.status == "ok") {
            stored.extend(
                rows_for_step(&r.step, &rows_of(&r.step.parser, &r.outcome))
                    .into_iter()
                    .map(|n| (r.step.id.clone(), n)),
            );
        }
        across_commands(&mut stored, |s| s.as_str());
        let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for (step, n) in stored {
            tables.entry(n.table).or_default().push(Row {
                command: step,
                columns: n.columns,
                extra: n.extra,
                at: None,
            });
        }
        inputs.push(DeviceIn {
            device_id: d.spec.name.clone(),
            host: d.spec.address.clone(),
            os: run.os.clone(),
            role: run.role.clone(),
            prompt: run.prompt.clone(),
            version_text: run.version_text.clone(),
            tables,
        });
        runs.push((d.spec.name.clone(), run));
    }
    (runs, inputs)
}

/// The firewall's decision on a TCP flow from a host on the IT network.
fn decision(devices: &[DeviceIn], to: &str, port: u16) -> FwVerdict {
    let r = Request {
        from: "10.60.20.21".into(),
        to: to.into(),
        protocol: Some("tcp".into()),
        port: Some(port),
        ..Default::default()
    };
    let out = corelens_path::trace_run(devices, &r);
    let path = out
        .forward
        .paths
        .first()
        .unwrap_or_else(|| panic!("no path: {:?}", out.forward));
    let hop = path
        .hops
        .iter()
        .find(|h| h.device == "PA-EDGE-1")
        .unwrap_or_else(|| panic!("the flow does not cross the firewall: {path:#?}"));
    hop.firewall
        .clone()
        .unwrap_or_else(|| panic!("no firewall decision: {hop:#?}"))
}

#[test]
fn the_firewall_s_objects_and_zones_are_read_from_its_configuration() {
    let (_, devices) = edge();
    let pa = devices.iter().find(|d| d.device_id == "PA-EDGE-1").unwrap();
    let object = |name: &str| {
        pa.rows("fw_object")
            .iter()
            .filter(|r| r.get("name") == Some(name))
            .map(|r| (r.get("kind").unwrap_or(""), r.command.as_str()))
            .collect::<Vec<_>>()
    };
    assert_eq!(object("IT-NET"), vec![("address", "show_config_running")]);
    assert_eq!(
        object("DMZ-SERVERS"),
        vec![("address-group", "show_config_running")]
    );
    assert_eq!(
        object("SVC-WEB-ADMIN"),
        vec![("service", "show_config_running")]
    );
    assert_eq!(
        object("SVC-DMZ-MGMT"),
        vec![("service-group", "show_config_running")]
    );
    let zone = |name: &str| {
        pa.rows("fw_zone")
            .iter()
            .find(|r| r.get("name") == Some(name))
            .and_then(|r| r.get("interfaces"))
            .map(str::to_string)
    };
    assert_eq!(zone("trust").as_deref(), Some("ethernet1/2"));
    assert_eq!(zone("dmz").as_deref(), Some("ethernet1/3"));
    assert_eq!(zone("vpn").as_deref(), Some("tunnel.1"));
    // The rule names its objects; its service is no application.
    let rule = pa
        .rows("fw_policy")
        .iter()
        .find(|r| r.get("name") == Some("it-to-dmz-mgmt"))
        .unwrap();
    assert_eq!(
        (
            rule.get("src_addr"),
            rule.get("dst_addr"),
            rule.get("services")
        ),
        (Some("IT-NET"), Some("DMZ-SERVERS"), Some("SVC-DMZ-MGMT"))
    );
    assert!(!rule.extra.contains_key("applications"), "{rule:?}");
}

#[test]
fn a_rule_that_names_objects_decides_once_they_are_read_and_says_from_what() {
    let (runs, devices) = edge();
    // The same run without the objects: the rule cannot be matched.
    let mut without = devices.clone();
    for d in &mut without {
        d.tables.remove("fw_object");
    }
    for (to, port) in [
        ("172.20.60.10", 8443),
        ("172.20.60.25", 2222),
        ("172.20.60.50", 8443),
    ] {
        let v = decision(&without, to, port);
        assert_eq!(
            (v.verdict, v.policy.as_deref()),
            (Verdict::Undetermined, Some("it-to-dmz-mgmt (10)")),
            "{to}:{port} {}",
            v.reason
        );
    }

    let pa = &runs.iter().find(|(n, _)| n == "PA-EDGE-1").unwrap().1;
    let cited = |v: &FwVerdict| -> Vec<(String, u64)> {
        v.commands
            .iter()
            .map(|step| {
                let r = pa
                    .results
                    .iter()
                    .find(|r| &r.step.id == step && r.outcome.status == "ok")
                    .unwrap_or_else(|| panic!("{step} is no reply of PA-EDGE-1's run"));
                (r.step.cmd.clone(), r.outcome.finished_ms)
            })
            .collect()
    };
    let at = RAN_AT + runs.iter().position(|(n, _)| n == "PA-EDGE-1").unwrap() as u64 * 1000;

    // The web server's admin port and the relay's: both in the groups.
    for (to, port) in [("172.20.60.10", 8443), ("172.20.60.25", 2222)] {
        let v = decision(&devices, to, port);
        assert_eq!(
            (
                v.verdict,
                v.policy.as_deref(),
                v.zone_in.as_deref(),
                v.zone_out.as_deref()
            ),
            (
                Verdict::Allow,
                Some("it-to-dmz-mgmt (10)"),
                Some("trust"),
                Some("dmz")
            ),
            "{to}:{port} {}",
            v.reason
        );
        assert_eq!(
            cited(&v),
            vec![
                ("show running security-policy".to_string(), at),
                ("show config running".to_string(), at)
            ]
        );
    }
    // A DMZ address in no group: the rule does not match, and deny-all does.
    let v = decision(&devices, "172.20.60.50", 8443);
    assert_eq!(
        (v.verdict, v.policy.as_deref()),
        (Verdict::Deny, Some("deny-all (11)")),
        "{}",
        v.reason
    );
    assert_eq!(
        cited(&v),
        vec![("show running security-policy".to_string(), at)]
    );
    // A port in neither service: the same.
    let v = decision(&devices, "172.20.60.10", 8080);
    assert_eq!(
        (v.verdict, v.policy.as_deref()),
        (Verdict::Deny, Some("deny-all (11)")),
        "{}",
        v.reason
    );
    // A rule written with literals decides as it did.
    let v = decision(&devices, "172.20.60.10", 22);
    assert_eq!(
        (v.verdict, v.policy.as_deref()),
        (Verdict::Allow, Some("trust-to-dmz-admin (6)")),
        "{}",
        v.reason
    );
    assert!(!corelens_collect::readers::panos_objects::verified_against_hardware());
}

/// An address and a service of one name are two objects: PAN-OS keeps
/// them in two namespaces. A service named like the rule's destination
/// group and an address named like a service in its service group change
/// none of its decisions.
#[test]
fn an_address_and_a_service_of_one_name_change_no_decision() {
    let (_, mut devices) = edge();
    let pa = devices
        .iter_mut()
        .find(|d| d.device_id == "PA-EDGE-1")
        .unwrap();
    let row = |cols: &[(&str, &str)]| Row {
        command: "show_config_running".into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: Default::default(),
        at: None,
    };
    let objects = pa.tables.get_mut("fw_object").unwrap();
    objects.push(row(&[
        ("name", "DMZ-SERVERS"),
        ("kind", "service"),
        ("type", "tcp"),
        ("protocol", "tcp"),
        ("port_op", "eq"),
        ("port_start", "8080"),
    ]));
    objects.push(row(&[
        ("name", "SVC-WEB-ADMIN"),
        ("kind", "address"),
        ("type", "ip-netmask"),
        ("host", "172.20.60.50"),
    ]));
    for (to, port) in [("172.20.60.10", 8443), ("172.20.60.25", 2222)] {
        let v = decision(&devices, to, port);
        assert_eq!(
            (v.verdict, v.policy.as_deref()),
            (Verdict::Allow, Some("it-to-dmz-mgmt (10)")),
            "{to}:{port} {}",
            v.reason
        );
    }
    for (to, port) in [("172.20.60.50", 8443), ("172.20.60.10", 8080)] {
        let v = decision(&devices, to, port);
        assert_eq!(
            (v.verdict, v.policy.as_deref()),
            (Verdict::Deny, Some("deny-all (11)")),
            "{to}:{port} {}",
            v.reason
        );
    }
}

/// A service whose reply gives no port, or no protocol, is not every port
/// or every service: the rule that names it cannot be decided, and never
/// allows what it does not say it allows.
#[test]
fn a_service_with_no_port_or_no_protocol_leaves_its_rule_undetermined() {
    let ssh_alt = "<entry name=\"SVC-SSH-ALT\">\n              <protocol>\n                <tcp>\n                  <port>2222</port>\n                </tcp>\n              </protocol>";
    let no_port = |c: &mut String| {
        assert!(c.contains(ssh_alt));
        *c = c.replace(ssh_alt, "<entry name=\"SVC-SSH-ALT\">\n              <protocol>\n                <tcp>\n                </tcp>\n              </protocol>");
    };
    let no_protocol = |c: &mut String| {
        assert!(c.contains(ssh_alt));
        *c = c.replace(
            ssh_alt,
            "<entry name=\"SVC-SSH-ALT\">\n              <protocol/>",
        );
    };
    for (what, devices) in [
        ("no port", edge_with(no_port).1),
        ("no protocol", edge_with(no_protocol).1),
    ] {
        let v = decision(&devices, "172.20.60.10", 8080);
        assert_ne!(v.verdict, Verdict::Allow, "{what}: {}", v.reason);
        assert_eq!(
            (v.verdict, v.policy.as_deref()),
            (Verdict::Undetermined, Some("it-to-dmz-mgmt (10)")),
            "{what}: {}",
            v.reason
        );
        // A port the other service names still matches.
        let v = decision(&devices, "172.20.60.10", 8443);
        assert_eq!(
            (v.verdict, v.policy.as_deref()),
            (Verdict::Allow, Some("it-to-dmz-mgmt (10)")),
            "{what}: {}",
            v.reason
        );
    }
}
