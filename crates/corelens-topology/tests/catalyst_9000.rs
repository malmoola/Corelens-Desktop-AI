//! A Catalyst 9000 on IOS-XE 17 through both engines.
//!
//! The replies are reconstructed from public IOS-XE 16/17 output and
//! Cisco's documentation, not captured from a 9000: their sources are in
//! `crates/corelens-discover/reconstructed/catalyst9000/README.md`. One stacked
//! access switch hears a 9500 on two uplinks (`1/1/1`, `2/1/1`), a 9800 on
//! a ten-gigabit port and a 9300 on a multigigabit one, over CDP (long
//! interface names) and LLDP (short ones). The collector reads them through
//! the catalog's templates and the builder; the classic crawler through its
//! own parsers. Both have to find the same four cables with the same far
//! ports and call each far device the same kind of thing.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::textfsm::Engine;
use corelens_discover::types::DeviceClass;
use corelens_topology::ifname::key;
use corelens_topology::*;

const CDP: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../corelens-discover/reconstructed/catalyst9000/show_cdp_neighbors_detail.txt"
));
const LLDP: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../corelens-discover/reconstructed/catalyst9000/show_lldp_neighbors_detail.txt"
));

/// Each cable: the access switch's port, the far device, its port, and
/// what the far device is.
const CABLES: [(&str, &str, &str, DeviceClass); 4] = [
    (
        "TwentyFiveGigE1/1/1",
        "C9K-CORE-B",
        "TwentyFiveGigE1/0/1",
        DeviceClass::Switch,
    ),
    (
        "TwentyFiveGigE2/1/1",
        "C9K-CORE-B",
        "TwentyFiveGigE1/0/2",
        DeviceClass::Switch,
    ),
    (
        "TenGigabitEthernet1/0/48",
        "C9K-WLC-1",
        "TenGigabitEthernet0/1/0",
        DeviceClass::WirelessController,
    ),
    (
        "TwoGigabitEthernet1/0/13",
        "C9K-ACC-C",
        "TenGigabitEthernet1/0/1",
        DeviceClass::Switch,
    ),
];

fn engine() -> Engine {
    Engine::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/templates/ntc"))
}

/// A reply to one of the IOS catalog's commands, read and stored as a
/// collection does it.
fn ios_reply(id: &str, raw: &str) -> Vec<(String, Row)> {
    let catalog = corelens_catalog::load::load_file(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog/cisco_ios.yaml"),
    )
    .unwrap();
    let command = catalog.commands.iter().find(|c| c.id == id).unwrap();
    let options = corelens_collect::RunOptions {
        engine: Some(std::sync::Arc::new(engine())),
        ..Default::default()
    };
    let reply = corelens_collect::reply::rows_from_reply(
        &corelens_collect::reply::step_of(command),
        raw,
        &catalog,
        &options,
    );
    assert_eq!(reply.outcome.status, "ok", "{:?}", reply.outcome.error);
    reply
        .rows
        .into_iter()
        .map(|n| {
            (
                n.table.clone(),
                Row {
                    command: id.into(),
                    columns: n.columns,
                    extra: n.extra,
                    at: None,
                },
            )
        })
        .collect()
}

fn access_switch() -> DeviceIn {
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    tables.entry("device".into()).or_default().push(Row {
        command: "show_version".into(),
        columns: [("hostname".to_string(), "C9K-ACC-A".to_string())]
            .into_iter()
            .collect(),
        extra: Default::default(),
        at: None,
    });
    for (t, r) in ios_reply("show_cdp_neighbors_detail", CDP)
        .into_iter()
        .chain(ios_reply("show_lldp_neighbors_detail", LLDP))
    {
        tables.entry(t).or_default().push(r);
    }
    DeviceIn {
        device_id: "a".into(),
        host: "192.0.2.11".into(),
        os: Some("cisco_ios".into()),
        role: Some("switch".into()),
        prompt: "C9K-ACC-A#".into(),
        version_text: String::new(),
        tables,
    }
}

#[test]
fn the_collector_reads_every_neighbour_row() {
    let d = access_switch();
    let rows = d.rows("neighbor");
    let seen: Vec<(Option<&str>, Option<&str>)> = rows
        .iter()
        .map(|r| (r.get("proto"), r.get("local_if")))
        .collect();
    assert_eq!(rows.len(), 8, "four over CDP, four over LLDP: {seen:?}");
    // LLDP's port id is the port; its description is whatever the far
    // port was described as.
    let first_lldp = rows
        .iter()
        .find(|r| r.get("proto") == Some("lldp"))
        .unwrap();
    assert_eq!(first_lldp.get("local_if"), Some("Twe1/1/1"));
    assert_eq!(first_lldp.get("rem_port_id"), Some("Twe1/0/1"));
    assert_eq!(first_lldp.get("rem_port_descr"), Some("TO-C9K-ACC-A-1"));
}

#[test]
fn the_collector_draws_one_cable_per_port_whichever_protocol_named_it() {
    let g = build(&[access_switch()]);
    let cables: Vec<&Link> = g.links.iter().filter(|l| l.bundle.is_none()).collect();
    assert_eq!(cables.len(), 4, "{cables:#?}");
    for (port, far, far_port, _) in CABLES {
        let l = cables
            .iter()
            .find(|l| {
                [(&l.a, &l.b), (&l.b, &l.a)].iter().any(|(near, _)| {
                    near.node == "n-a" && near.port.as_deref().map(key) == Some(key(port))
                })
            })
            .unwrap_or_else(|| panic!("no cable on {port}: {cables:#?}"));
        let far_end = if l.a.node == "n-a" { &l.b } else { &l.a };
        let node = g.nodes.iter().find(|n| n.id == far_end.node).unwrap();
        assert!(
            node.name.starts_with(far),
            "{port}: {} is not {far}",
            node.name
        );
        assert_eq!(
            far_end.port.as_deref().map(key),
            Some(key(far_port)),
            "{port}: the far port is the one the neighbour named, not its description"
        );
    }
}

#[test]
fn both_engines_agree_on_every_cable_and_what_is_at_its_far_end() {
    let classic = corelens_discover::crawl::merge_neighbors(
        corelens_discover::cdp::parse_cdp_detail(CDP),
        corelens_discover::lldp::parse_lldp_detail(LLDP),
    );
    assert_eq!(classic.len(), 4, "{classic:#?}");
    let d = access_switch();
    for (port, far, far_port, class) in CABLES {
        let c = classic
            .iter()
            .find(|n| {
                n.local_interface
                    .as_deref()
                    .is_some_and(|p| corelens_discover::crawl::same_interface(p, port))
            })
            .unwrap_or_else(|| panic!("the classic crawler has no neighbour on {port}"));
        assert_eq!(c.short_name, far, "{port}");
        assert_eq!(
            c.remote_interface.as_deref().map(key),
            Some(key(far_port)),
            "{port}"
        );
        assert_eq!(c.class, class, "classic, {port}");
        // The collector classes a neighbour from each row's platform and
        // capabilities, as `follow` does; every row about this port, CDP's
        // and LLDP's, has to say the same.
        let about: Vec<&Row> = d
            .rows("neighbor")
            .iter()
            .filter(|r| r.get("local_if").map(key) == Some(key(port)))
            .collect();
        assert_eq!(about.len(), 2, "a CDP row and an LLDP row on {port}");
        for r in about {
            let caps = r.list("rem_caps");
            let collector =
                corelens_discover::classify::classify(r.get("rem_platform"), &caps, None);
            assert_eq!(
                collector,
                class,
                "collector, {port} over {:?}",
                r.get("proto")
            );
        }
        // And the LLDP side of the classic crawler, alone, says the same:
        // an LLDP-only neighbour has nothing else to go on.
        let lldp_only = corelens_discover::lldp::parse_lldp_detail(LLDP)
            .into_iter()
            .find(|n| {
                n.local_interface
                    .as_deref()
                    .is_some_and(|p| corelens_discover::crawl::same_interface(p, port))
            })
            .unwrap();
        assert_eq!(lldp_only.class, class, "classic over LLDP, {port}");
    }
}

/// The collector reads a CDP reply one entry at a time, because the
/// template writes an entry out only at its `Version :` block. On the
/// captures vendored beside the template, where every entry has one, that
/// gives exactly the template's own rows.
#[test]
fn reading_cdp_one_entry_at_a_time_changes_nothing_where_the_template_was_right() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../resources/templates/tests/cisco_ios/show_cdp_neighbors_detail");
    let mut read = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("raw") {
            continue;
        }
        let raw = std::fs::read_to_string(&path).unwrap();
        let whole = engine()
            .parse("cisco_ios_show_cdp_neighbors_detail", &[], &raw)
            .unwrap();
        let stored = ios_reply("show_cdp_neighbors_detail", &raw);
        assert_eq!(stored.len(), whole.len(), "{}", path.display());
        for ((_, row), template) in stored.iter().zip(&whole) {
            assert_eq!(
                row.get("rem_sysname").or(row.get("rem_chassis_id")),
                template["neighbor_name"].as_str(),
                "{}",
                path.display()
            );
            assert_eq!(
                row.get("local_if"),
                template["local_interface"].as_str(),
                "{}",
                path.display()
            );
        }
        read += 1;
    }
    assert!(read >= 2, "the vendored captures were read");
}
