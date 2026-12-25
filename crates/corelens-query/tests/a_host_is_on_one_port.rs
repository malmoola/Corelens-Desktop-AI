//! Where is, held to every simulated network's answer key: each host is on
//! the switch and port its plan plugs it into, that port is the one called
//! likeliest, and a port that leads on to another device never is. The
//! networks' replies are read as a collection reads them, and the links are
//! those the topology builder finds in them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::load_dir;
use corelens_catalog::textfsm::Engine;
use corelens_collect::reply::device_run_from_replies;
use corelens_collect::run::RunOptions;
use corelens_collect::tables::{across_commands, rows_for_step, rows_of};
use corelens_diagnose::model::TopoLink;
use corelens_query::cite::Coverage;
use corelens_query::{ask, Answer, Fact, Query, Run};
use corelens_sim::platform::Platform;
use corelens_sim::Network;
use corelens_topology::links::PortNames;
use corelens_topology::{DeviceIn, Row};
use serde_json::json;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The catalog a simulated device of this platform is collected with.
fn catalog_os(platform: Platform) -> String {
    let mut word = String::new();
    for c in format!("{platform:?}").chars() {
        if c.is_uppercase() && !word.is_empty() {
            word.push('_');
        }
        word.push(c.to_ascii_lowercase());
    }
    match word.as_str() {
        "cisco_ftd" => "cisco_asa".into(),
        "junos" => "juniper_junos".into(),
        "linux" => "hosts".into(),
        _ => word,
    }
}

struct Collected {
    devices: Vec<DeviceIn>,
    links: Vec<TopoLink>,
}

fn collected(net: &Network) -> Collected {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..RunOptions::default()
    };
    let mut devices = Vec::new();
    for d in &net.devices {
        let os = catalog_os(d.spec.platform);
        let catalog = catalogs
            .iter()
            .find(|c| c.os == os)
            .unwrap_or_else(|| panic!("no catalog for {os}"));
        let run = device_run_from_replies(
            catalog,
            &d.spec.address,
            &format!("{}#", d.spec.name),
            |cmd: &str| d.reply_to(cmd).cloned(),
            &options,
            1_767_225_600_000,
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
        devices.push(DeviceIn {
            device_id: d.spec.name.clone(),
            host: d.spec.address.clone(),
            os: run.os.clone(),
            role: run.role.clone(),
            prompt: run.prompt.clone(),
            version_text: run.version_text.clone(),
            tables,
        });
    }
    let graph = corelens_topology::build(&devices);
    let name = |id: &str| graph.node(id).map(|n| n.name.clone()).unwrap_or_default();
    // As a run's kept links are read: every one but the way out.
    let links = graph
        .links
        .iter()
        .filter(|l| l.kind.is_cable())
        .map(|l| TopoLink {
            a: name(&l.a.node),
            a_port: l.a.port.clone().unwrap_or_default(),
            b: name(&l.b.node),
            b_port: l.b.port.clone().unwrap_or_default(),
        })
        .collect();
    Collected { devices, links }
}

fn locate(c: &Collected, what: &str) -> Answer {
    let coverage = |_: &str, _: &str| Coverage::NotPlanned;
    let run = Run {
        id: "col-sim",
        source: "live",
        started_ms: 1_767_225_600_000,
        devices: &c.devices,
        links: &c.links,
        coverage: &coverage,
    };
    ask(
        &run,
        &Query::parse("locate", &json!({ "what": what })).unwrap(),
    )
    .unwrap()
}

#[derive(serde::Deserialize)]
struct Truth {
    #[serde(default)]
    endpoints: Vec<[String; 3]>,
}

fn networks() -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(repo().join("crates/corelens-sim/networks"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().join("truth.yaml").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    all.sort();
    all
}

fn likeliest(a: &Answer) -> Vec<&Fact> {
    a.facts.iter().filter(|f| f.likeliest).collect()
}

#[test]
fn every_simulated_host_is_on_the_port_its_plan_plugs_it_into() {
    let mut wrong = Vec::new();
    let mut asked = 0;
    for n in networks() {
        let net = Network::load(repo().join("crates/corelens-sim/networks").join(&n)).unwrap();
        let truth: Truth =
            serde_yaml_ng::from_str(&std::fs::read_to_string(net.root.join("truth.yaml")).unwrap())
                .unwrap();
        let c = collected(&net);
        for [m, switch, port] in &truth.endpoints {
            asked += 1;
            let a = locate(&c, m);
            // A wireless client is on no port: what the controller lists it
            // under is no likeliest port of a switch.
            if port.starts_with("WLAN") {
                if !likeliest(&a).is_empty() {
                    wrong.push(format!("{n}: {m} is on a wireless network: {:?}", a.facts));
                }
                continue;
            }
            // One port has one name, in whichever spelling the table has it.
            let names = c
                .devices
                .iter()
                .find(|d| &d.device_id == switch)
                .map(PortNames::of);
            let one = |p: &str| {
                names
                    .as_ref()
                    .and_then(|n| n.named(p))
                    .unwrap_or_else(|| p.to_string())
            };
            let at: Vec<(String, String)> = likeliest(&a)
                .iter()
                .map(|f| (f.device.clone(), f.fields["port"].clone()))
                .collect();
            let right =
                matches!(&at[..], [(d, p)] if d == switch && (p == port || one(p) == one(port)));
            if !right {
                wrong.push(format!(
                    "{n}: {m} is on {switch} {port}, said to be on {at:?}"
                ));
            } else if !a.facts[0].likeliest || !a.notes[0].contains("is the likeliest port") {
                wrong.push(format!("{n}: {m} is not said first: {:?}", a.notes));
            }
        }
    }
    assert!(asked >= 90, "only {asked} hosts were asked for");
    assert!(wrong.is_empty(), "{} of {asked}: {wrong:#?}", wrong.len());
}

/// A table's name and its rows, each its columns.
type Table<'a> = (&'a str, &'a [&'a [(&'a str, &'a str)]]);

/// A device of these tables.
fn device(name: &str, tables: &[Table]) -> DeviceIn {
    DeviceIn {
        device_id: name.into(),
        host: String::new(),
        os: Some("cisco_ios".into()),
        role: Some("switch".into()),
        prompt: format!("{name}#"),
        version_text: String::new(),
        tables: tables
            .iter()
            .map(|(table, rows)| {
                let rows = rows
                    .iter()
                    .map(|columns| Row {
                        command: String::new(),
                        columns: columns
                            .iter()
                            .map(|(k, v)| (k.to_string(), v.to_string()))
                            .collect(),
                        extra: Default::default(),
                        at: None,
                    })
                    .collect();
                (table.to_string(), rows)
            })
            .collect(),
    }
}

/// A phone's address is in the data VLAN and in the voice one, on the one
/// port it is plugged into.
#[test]
fn a_thing_learned_in_two_vlans_of_one_port_is_on_one_port() {
    let phone = "0000.5e00.5302";
    let c = Collected {
        devices: vec![device(
            "ACC-1",
            &[(
                "mac_table",
                &[
                    &[("vlan", "10"), ("mac", phone), ("interface", "Gi1/0/1")],
                    &[("vlan", "20"), ("mac", phone), ("interface", "Gi1/0/1")],
                ],
            )],
        )],
        links: Vec::new(),
    };
    let a = locate(&c, phone);
    assert_eq!(likeliest(&a).len(), 2, "{a:#?}");
    assert!(
        a.notes[0].starts_with("ACC-1 Gi1/0/1 is the likeliest port: it leads to no other device"),
        "{:?}",
        a.notes
    );
}

/// The port of a collected device that says nothing over LLDP or CDP: the run
/// draws the link to it from that very address.
#[test]
fn a_collected_device_that_names_no_neighbour_is_on_the_port_the_run_draws_it_on() {
    let own = "0200.5516.0109";
    let c = Collected {
        devices: vec![
            device(
                "ACC-SW",
                &[(
                    "mac_table",
                    &[&[("vlan", "50"), ("mac", own), ("interface", "Gi1/0/48")]],
                )],
            ),
            device(
                "FW-1",
                &[(
                    "interface",
                    &[&[("name", "Management1/1"), ("mac", "02:00:55:16:01:09")]],
                )],
            ),
        ],
        links: vec![TopoLink {
            a: "ACC-SW".into(),
            a_port: "Gi1/0/48".into(),
            b: "FW-1".into(),
            b_port: "Management1/1".into(),
        }],
    };
    let on = |mac: &str| {
        likeliest(&locate(&c, mac))
            .iter()
            .map(|f| f.fields["port"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(on(own), ["Gi1/0/48"]);
    // Anything else learned there is behind it.
    let mut other = c;
    other.devices[0].tables.get_mut("mac_table").unwrap()[0]
        .columns
        .insert("mac".into(), "0000.5e00.5399".into());
    assert!(likeliest(&locate(&other, "0000.5e00.5399")).is_empty());
}

/// A computer plugged into a phone, as phones say what they are over CDP and
/// over LLDP; an access point's codes over CDP are no phone's.
#[test]
fn a_computer_behind_a_phone_is_on_the_phones_port() {
    for (caps, port) in [
        ("Host Phone Two-port Mac Relay", true),
        ("B,T", true),
        ("Bridge, Telephone", true),
        ("Router Switch IGMP", false),
        ("T B I", false),
    ] {
        let c = Collected {
            devices: vec![device(
                "ACC-1",
                &[
                    (
                        "mac_table",
                        &[&[
                            ("vlan", "10"),
                            ("mac", "0000.5e00.5301"),
                            ("interface", "Gi1/0/1"),
                        ]],
                    ),
                    (
                        "neighbor",
                        &[&[
                            ("local_if", "Gi1/0/1"),
                            ("rem_sysname", "SEP00005E005302"),
                            ("rem_caps", caps),
                        ]],
                    ),
                ],
            )],
            links: Vec::new(),
        };
        let a = locate(&c, "0000.5e00.5301");
        assert_eq!(!likeliest(&a).is_empty(), port, "{caps}: {:?}", a.notes);
    }
}
