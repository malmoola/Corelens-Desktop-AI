//! The named questions over a collection run of the simulated campus, read
//! from its replies with no session and no device: each fact cites its
//! device, command, command log line, time and evidence handle.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::load_dir;
use corelens_catalog::textfsm::Engine;
use corelens_collect::reply::device_run_from_replies;
use corelens_collect::run::RunOptions;
use corelens_collect::tables::{across_commands, rows_for_step, rows_of};
use corelens_diagnose::analyses::canon_port;
use corelens_diagnose::model::TopoLink;
use corelens_query::cite::{row_hash, AtKind, Coverage, HASH};
use corelens_query::{ask, Answer, Fact, Query, Run};
use corelens_sim::network::slug;
use corelens_sim::Network;
use corelens_topology::{DeviceIn, Row};
use serde_json::{json, Value};

/// When the campus's first device answered; each next one a second later.
const RAN_AT: i64 = 1_767_225_600_000;
const RUN: &str = "col-sim";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn campus(scenario: Option<&str>) -> Network {
    let net = Network::load(repo().join("crates/corelens-sim/networks/campus")).unwrap();
    match scenario {
        Some(s) => net.with(&net.scenario(s).unwrap()).unwrap(),
        None => net,
    }
}

/// The network as a collection stores it: each row with the command as
/// sent, its command log line, the time its reply arrived and the hash its
/// handle names it by, as the run's tables return them; and the links the
/// topology builder finds.
fn collected(net: &Network) -> (Vec<DeviceIn>, Vec<TopoLink>) {
    let catalog = load_dir(&repo().join("resources/catalog"))
        .unwrap()
        .into_iter()
        .find(|c| c.os == "cisco_ios")
        .unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..RunOptions::default()
    };
    let mut inputs = Vec::new();
    for (i, d) in net.devices.iter().enumerate() {
        let at = RAN_AT + i as i64 * 1000;
        let run = device_run_from_replies(
            &catalog,
            &d.spec.address,
            &format!("{}#", d.spec.name),
            |cmd: &str| d.replies.get(&slug(cmd)).cloned(),
            &options,
            at as u64,
        );
        let mut stored = Vec::new();
        for (seq, r) in run
            .results
            .iter()
            .enumerate()
            .filter(|(_, r)| r.outcome.status == "ok")
        {
            stored.extend(
                rows_for_step(&r.step, &rows_of(&r.step.parser, &r.outcome))
                    .into_iter()
                    .map(|n| ((r.step.id.clone(), r.step.cmd.clone(), seq as i64 + 1), n)),
            );
        }
        across_commands(&mut stored, |s| s.0.as_str());
        let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for ((step, cmd, seq), n) in stored {
            let cols: Vec<(&str, Option<String>)> = n
                .columns
                .iter()
                .map(|(k, v)| (k.as_str(), Some(v.clone())))
                .collect();
            let hash = row_hash(&cols, &Value::Object(n.extra.clone()));
            let mut columns = n.columns;
            columns.insert("_cmd".into(), cmd);
            let mut extra = n.extra;
            extra.insert("_seq".into(), seq.into());
            extra.insert(HASH.into(), hash.into());
            tables.entry(n.table).or_default().push(Row {
                command: step,
                columns,
                extra,
                at: Some(at),
            });
        }
        inputs.push(DeviceIn {
            device_id: format!("dev-{i}"),
            host: d.spec.address.clone(),
            os: run.os.clone(),
            role: run.role.clone(),
            prompt: run.prompt.clone(),
            version_text: run.version_text.clone(),
            tables,
        });
    }
    let graph = corelens_topology::build(&inputs);
    let name = |id: &str| {
        graph
            .node(id)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let links = graph
        .links
        .iter()
        .map(|l| TopoLink {
            a: name(&l.a.node),
            a_port: l.a.port.clone().unwrap_or_default(),
            b: name(&l.b.node),
            b_port: l.b.port.clone().unwrap_or_default(),
        })
        .collect();
    (inputs, links)
}

fn asked(
    devices: &[DeviceIn],
    links: &[TopoLink],
    query: &str,
    args: Value,
) -> Result<Answer, String> {
    let coverage = |_: &str, _: &str| Coverage::NotPlanned;
    let run = Run {
        id: RUN,
        source: "live",
        started_ms: RAN_AT,
        devices,
        links,
        coverage: &coverage,
    };
    ask(&run, &Query::parse(query, &args)?)
}

fn answer(net: &Network, query: &str, args: Value) -> Answer {
    let (devices, links) = collected(net);
    asked(&devices, &links, query, args).unwrap_or_else(|e| panic!("{query}: {e}"))
}

/// Each fact cites at least one row, by its device, the command as sent,
/// its command log line, a time from the run and a handle of this run.
fn cited(a: &Answer) {
    let ids: Vec<String> = (0..7).map(|i| format!("dev-{i}")).collect();
    for f in &a.facts {
        assert!(!f.cites.is_empty(), "uncited: {f:?}");
        for c in &f.cites {
            assert!(ids.contains(&c.device), "{c:?}");
            assert!(
                c.command
                    .as_deref()
                    .is_some_and(|cmd| cmd.starts_with("show ")),
                "{c:?}"
            );
            assert!(c.seq.is_some_and(|s| s > 0), "{c:?}");
            assert!(
                c.at.is_some_and(|t| (RAN_AT..RAN_AT + 7000).contains(&t)),
                "{c:?}"
            );
            assert_eq!(c.at_kind, AtKind::Reply);
            assert!(
                c.handle.starts_with(&format!(
                    "ev:{RUN}/{}/{}/{}/",
                    c.device,
                    c.seq.unwrap(),
                    c.table
                )) && c.handle.len()
                    == format!("ev:{RUN}/{}/{}/{}/", c.device, c.seq.unwrap(), c.table).len() + 12,
                "{c:?}"
            );
        }
        assert!(
            f.says
                .contains("in the run of 2026-01-01 00:00:00 UTC, read at 2026-01-01 00:00:0")
                && !f.says.contains(RUN),
            "{}",
            f.says
        );
    }
}

fn port_of(f: &Fact) -> String {
    canon_port(f.fields.get("port").map(String::as_str).unwrap_or(""))
}

/// A host on the first floor (VLAN 10), as the campus's MAC tables
/// learned it: ACC-1 Gi1/0/1 is its port; everywhere else it was learned
/// on a port-channel towards it.
#[test]
fn a_host_mac_lands_at_its_access_switch_and_port() {
    let a = answer(
        &campus(None),
        "locate",
        json!({ "what": "02:10:01:01:00:01" }),
    );
    cited(&a);
    let first = &a.facts[0];
    assert!(first.likeliest, "{first:?}");
    assert_eq!(
        (first.device.as_str(), port_of(first).as_str()),
        ("ACC-1", "gi1/0/1"),
        "{:?}",
        a.facts
    );
    assert_eq!(first.fields["vlan"], "10");
    assert!(
        first.says.starts_with(
            "02:10:01:01:00:01 was seen on ACC-1 Gi1/0/1 in VLAN 10 in the run of 2026-01-01 00:00:00 UTC, read at "
        ),
        "{}",
        first.says
    );
    assert!(!first.says.contains(" is at "), "{}", first.says);
    assert_eq!(
        first.cites[0].command.as_deref(),
        Some("show mac address-table")
    );
    assert_eq!(
        a.facts.iter().filter(|f| f.likeliest).count(),
        1,
        "{:?}",
        a.facts
    );
    // DIST-1 learned it on the bundle to ACC-1, and says where that leads.
    let dist = a
        .facts
        .iter()
        .find(|f| f.device == "DIST-1" && port_of(f) == "po11")
        .unwrap_or_else(|| panic!("{:?}", a.facts));
    assert!(
        !dist.likeliest && dist.fields["leads"].contains("ACC-1"),
        "{dist:?}"
    );
    // One fact per port, however many commands listed it.
    let mut ports: Vec<(String, String)> = a
        .facts
        .iter()
        .filter(|f| f.cites.iter().any(|c| c.table == "mac_table"))
        .map(|f| (f.device.clone(), port_of(f)))
        .collect();
    let n = ports.len();
    ports.dedup();
    assert_eq!(ports.len(), n, "{ports:?}");
    assert!(
        a.notes[0].starts_with("ACC-1 Gi1/0/1 is the likeliest port"),
        "{:?}",
        a.notes
    );

    // Asked by its address: the distribution switches' ARP tables, then
    // the same port.
    let by_ip = answer(&campus(None), "locate", json!({ "what": "10.10.0.101" }));
    cited(&by_ip);
    assert!(
        by_ip.facts.iter().any(|f| f.device == "DIST-1"
            && f.cites[0].table == "arp"
            && f.fields["mac"].contains("0210.0101.0001")),
        "{:?}",
        by_ip.facts
    );
    let likeliest: Vec<&Fact> = by_ip.facts.iter().filter(|f| f.likeliest).collect();
    assert_eq!(likeliest.len(), 1, "{:?}", by_ip.facts);
    assert_eq!(
        (likeliest[0].device.as_str(), port_of(likeliest[0]).as_str()),
        ("ACC-1", "gi1/0/1")
    );
}

/// A run is named by when it began in every sentence of an answer: its id
/// is in the answer's own field and in the handles, and is not a name. Asked
/// for what the run holds and for what it does not, which is a note.
#[test]
fn no_sentence_names_the_run_by_its_id() {
    let (devices, links) = collected(&campus(None));
    for (query, args) in [
        ("locate", json!({ "what": "02:10:01:01:00:01" })),
        ("locate", json!({ "what": "00:00:5e:00:53:99" })),
        ("locate", json!({ "what": "10.10.0.101" })),
        ("locate", json!({ "what": "203.0.113.77" })),
        ("locate", json!({ "what": "10.10.0.1" })),
        ("locate", json!({ "what": "ACC-1" })),
        ("locate", json!({ "what": "nobody-here" })),
        ("ports_in_vlan", json!({ "vlan": 10 })),
        ("trunk_vlan_not_on_far_side", json!({})),
        ("who_routes", json!({ "prefix": "10.10.0.0/24" })),
        ("devices", json!({})),
        ("devices", json!({ "filter": "nobody-here" })),
        ("neighbors_of", json!({ "name": "ACC-1" })),
        ("interfaces", json!({})),
    ] {
        let a = asked(&devices, &links, query, args.clone()).unwrap();
        assert!(
            !a.facts.is_empty() || !a.notes.is_empty(),
            "{query} {args}: {a:?}"
        );
        for said in a
            .facts
            .iter()
            .map(|f| &f.says)
            .chain(&a.notes)
            .chain(a.coverage.iter().map(|g| &g.says))
        {
            assert!(!said.contains(RUN), "{query} {args}: {said}");
        }
        if a.facts.is_empty() && query != "trunk_vlan_not_on_far_side" {
            assert!(
                a.notes
                    .iter()
                    .any(|n| n.contains("the run of 2026-01-01 00:00:00 UTC")),
                "{query} {args}: {:?}",
                a.notes
            );
        }
    }
}

#[test]
fn a_vlan_missing_on_the_far_side_of_a_trunk_is_named() {
    let a = answer(
        &campus(Some("vlan-missing-on-trunk")),
        "trunk_vlan_not_on_far_side",
        json!({}),
    );
    cited(&a);
    assert!(!a.facts.is_empty(), "{a:?}");
    assert!(
        a.facts.iter().all(|f| f.device == "DIST-1"
            && f.fields["vlan"] == "30"
            && f.fields["peer"] == "ACC-3"),
        "{:?}",
        a.facts
    );
    let po13 = a
        .facts
        .iter()
        .find(|f| port_of(f) == "po13")
        .unwrap_or_else(|| panic!("{:?}", a.facts));
    // Both ends are cited: DIST-1's port-channel and ACC-3's.
    let devices: Vec<&str> = po13.cites.iter().map(|c| c.device.as_str()).collect();
    assert!(
        devices.contains(&"dev-2") && devices.contains(&"dev-6"),
        "{:?}",
        po13.cites
    );
    assert!(
        po13.says.contains("does not carry VLAN 30"),
        "{}",
        po13.says
    );
    // Narrowed to the VLAN, the same; to another VLAN, nothing.
    assert_eq!(
        answer(
            &campus(Some("vlan-missing-on-trunk")),
            "trunk_vlan_not_on_far_side",
            json!({ "vlan": 30 })
        )
        .facts
        .len(),
        a.facts.len()
    );
    assert!(answer(
        &campus(Some("vlan-missing-on-trunk")),
        "trunk_vlan_not_on_far_side",
        json!({ "vlan": 20 })
    )
    .facts
    .is_empty());
}

#[test]
fn the_campus_as_built_has_no_trunk_missing_a_vlan() {
    let a = answer(&campus(None), "trunk_vlan_not_on_far_side", json!({}));
    assert!(a.facts.is_empty(), "{:?}", a.facts);
    assert!(
        a.notes.iter().any(|n| n.contains("were compared")),
        "{:?}",
        a.notes
    );
}

#[test]
fn a_vlan_or_device_the_run_does_not_hold_is_refused_with_what_it_could_be() {
    let (devices, links) = collected(&campus(None));
    let e = asked(&devices, &links, "ports_in_vlan", json!({ "vlan": 31 })).unwrap_err();
    assert!(e.starts_with("ports_in_vlan: VLAN 31 is in no VLAN table, trunk or port of run col-sim. The run holds VLANs ") && e.contains("30"), "{e}");
    let e = asked(
        &devices,
        &links,
        "neighbors_of",
        json!({ "name": "DIST-9" }),
    )
    .unwrap_err();
    assert!(
        e.starts_with(
            "neighbors_of: \"DIST-9\" is not a device of run col-sim. It could be: DIST-1, DIST-2"
        ),
        "{e}"
    );
    let e = asked(&devices, &links, "interfaces", json!({ "on": "EDGE-1" })).unwrap_err();
    assert!(e.contains("It could be: ") && e.contains("ACC-1"), "{e}");
    let e = asked(
        &devices,
        &links,
        "who_routes",
        json!({ "prefix": "10.1.1.1", "vrf": "BLUE" }),
    )
    .unwrap_err();
    assert!(e.contains("Mgmt-vrf") || e.contains("default"), "{e}");
}

#[test]
fn the_ports_in_a_vlan_are_its_access_ports_and_the_trunks_that_carry_it() {
    let a = answer(&campus(None), "ports_in_vlan", json!({ "vlan": 10 }));
    cited(&a);
    assert!(
        a.facts.iter().any(|f| f.device == "ACC-1"
            && port_of(f) == "gi1/0/1"
            && f.fields.get("mode").is_some_and(|m| m == "access")),
        "{:?}",
        a.facts
    );
    assert!(
        a.facts
            .iter()
            .any(|f| f.device == "DIST-1" && port_of(f) == "po11" && f.fields["mode"] == "trunk"),
        "{:?}",
        a.facts
    );
}

#[test]
fn who_routes_takes_the_longest_match_on_each_device() {
    let a = answer(
        &campus(None),
        "who_routes",
        json!({ "prefix": "10.100.0.20" }),
    );
    cited(&a);
    let dist: Vec<&Fact> = a.facts.iter().filter(|f| f.device == "DIST-1").collect();
    assert!(!dist.is_empty(), "{:?}", a.facts);
    assert!(
        dist.iter().all(|f| f.fields["route"] == "10.100.0.0/24"),
        "the /24 over the default route: {dist:?}"
    );
    assert!(
        dist.iter().any(|f| f
            .fields
            .get("nextHop")
            .is_some_and(|n| n.contains("10.0.1.2"))),
        "{dist:?}"
    );
    assert!(dist.iter().all(|f| f.cites[0]
        .command
        .as_deref()
        .is_some_and(|c| c.starts_with("show ip route"))));
}

#[test]
fn devices_neighbours_and_interfaces_are_cited() {
    let a = answer(&campus(None), "devices", json!({ "filter": "dist" }));
    cited(&a);
    assert_eq!(
        a.facts
            .iter()
            .map(|f| f.device.as_str())
            .collect::<Vec<_>>(),
        ["DIST-1", "DIST-2"]
    );
    let a = answer(&campus(None), "neighbors_of", json!({ "name": "dist-1" }));
    cited(&a);
    assert!(
        a.facts.iter().any(|f| f
            .fields
            .get("remote")
            .is_some_and(|r| r.starts_with("ACC-3"))),
        "{:?}",
        a.facts
    );
    let a = answer(
        &campus(None),
        "interfaces",
        json!({ "on": "ACC-1", "state": "up" }),
    );
    cited(&a);
    assert!(
        !a.facts.is_empty() && a.facts.iter().all(|f| f.fields["status"] == "up"),
        "{:?}",
        a.facts
    );
}

/// A table a device holds nothing of says why, in its own words: asked and
/// empty, or not collected on its platform. Never a pass.
#[test]
fn an_empty_table_says_why() {
    let (mut devices, links) = collected(&campus(None));
    // CORE-1 answered its MAC table with nothing; CORE-2's platform has no
    // command that fills one.
    for d in devices
        .iter_mut()
        .filter(|d| d.device_id == "dev-0" || d.device_id == "dev-1")
    {
        d.tables.remove("mac_table");
    }
    let coverage = |device: &str, table: &str| match (device, table) {
        ("dev-0", "mac_table") => Coverage::RanEmpty {
            command: "show mac address-table".into(),
            at: Some(RAN_AT),
            at_kind: AtKind::Reply,
        },
        _ => Coverage::NotPlanned,
    };
    let run = Run {
        id: RUN,
        source: "live",
        started_ms: RAN_AT,
        devices: &devices,
        links: &links,
        coverage: &coverage,
    };
    let a = ask(
        &run,
        &Query::parse("locate", &json!({ "what": "0210.0101.0001" })).unwrap(),
    )
    .unwrap();
    let gap = |d: &str| {
        a.coverage
            .iter()
            .find(|g| g.device == d && g.table == "mac_table")
            .unwrap_or_else(|| panic!("{:?}", a.coverage))
    };
    assert_eq!(
        gap("CORE-1").says,
        "none found by `show mac address-table` at 2026-01-01 00:00:00 UTC"
    );
    assert_eq!(
        gap("CORE-2").says,
        "not collected: no command collects it on this platform"
    );
    assert!(
        a.coverage
            .iter()
            .all(|g| g.device == "CORE-1" || g.device == "CORE-2"),
        "{:?}",
        a.coverage
    );
    // An import's times are when its files were imported.
    let run = Run {
        id: RUN,
        source: "import",
        started_ms: RAN_AT + 99_000,
        devices: &devices,
        links: &links,
        coverage: &coverage,
    };
    let a = ask(&run, &Query::parse("devices", &json!({})).unwrap()).unwrap();
    assert!(
        a.facts.iter().all(|f| f
            .cites
            .iter()
            .all(|c| c.at == Some(RAN_AT + 99_000) && c.at_kind == AtKind::Import)),
        "{:?}",
        a.facts
    );
    assert!(
        a.facts[0]
            .says
            .contains("from files imported 2026-01-01 00:01:39 UTC"),
        "{}",
        a.facts[0].says
    );
    assert_eq!(
        a.times,
        "when the files were imported, not when the device answered"
    );
}
