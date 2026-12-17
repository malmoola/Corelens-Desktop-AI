//! Two Nexus 9300v switches on NX-OS 10.4(8) as a vPC pair, and two IOL
//! layer-2 switches on IOS-XE 17.18 below them: the first one's
//! Port-channel1 has one member to each Nexus (their vPC 10, Po10), and the
//! two IOL switches share Port-channel2. The replies were captured from
//! virtual devices in a lab and anonymised
//! (`crates/corelens-discover/fixtures/nx9300v104_*` and `iol1718_l2_*`);
//! each is read the way a collection reads it, through the catalog step
//! for its command, and the four devices are built into one graph.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use corelens_catalog::schema::Catalog;
use corelens_catalog::textfsm::Engine;
use corelens_topology::ifname::key;
use corelens_topology::*;

/// The Nexus switches by the names they give themselves.
const NXA: &str = "nxa.example.net";
const NXB: &str = "nxb.example.net";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn slug(cmd: &str) -> String {
    cmd.to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// One device's captures, each read through its catalog step.
fn device(id: &str, os: &str, dir: &str, host: &str) -> DeviceIn {
    let catalog: Catalog =
        corelens_catalog::load::load_file(&repo().join(format!("resources/catalog/{os}.yaml")))
            .unwrap();
    let options = corelens_collect::RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..Default::default()
    };
    let folder = repo().join("crates/corelens-discover/fixtures").join(dir);
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    files.sort();
    for f in files {
        let stem = f.file_stem().unwrap().to_string_lossy().into_owned();
        let command = catalog
            .commands
            .iter()
            .find(|c| slug(&c.cmd) == stem)
            .unwrap_or_else(|| panic!("{dir}/{stem}: no {os} catalog step sends it"));
        let reply = corelens_collect::reply::rows_from_reply(
            &corelens_collect::reply::step_of(command),
            &read(&f),
            &catalog,
            &options,
        );
        assert_eq!(
            reply.outcome.status, "ok",
            "{dir}/{stem}: {:?}",
            reply.outcome.error
        );
        for n in reply.rows {
            tables.entry(n.table.clone()).or_default().push(Row {
                command: command.id.clone(),
                columns: n.columns,
                extra: n.extra,
                at: None,
            });
        }
    }
    DeviceIn {
        device_id: id.into(),
        host: host.into(),
        os: Some(os.into()),
        role: Some("switch".into()),
        prompt: String::new(),
        version_text: String::new(),
        tables,
    }
}

fn read(f: &Path) -> String {
    std::fs::read_to_string(f).unwrap()
}

fn lab() -> Vec<DeviceIn> {
    vec![
        device("nxa", "cisco_nxos", "nx9300v104_a", "192.0.2.21"),
        device("nxb", "cisco_nxos", "nx9300v104_b", "192.0.2.22"),
        device("swa", "cisco_ios", "iol1718_l2_a", "192.0.2.31"),
        device("swb", "cisco_ios", "iol1718_l2_b", "192.0.2.32"),
    ]
}

fn node<'a>(g: &'a Graph, name: &str) -> &'a Node {
    g.nodes
        .iter()
        .find(|n| n.name == name)
        .unwrap_or_else(|| panic!("no node {name}: {:#?}", g.nodes))
}

/// The bundle link between two nodes, the first's end first.
fn bundle<'a>(g: &'a Graph, a: &str, b: &str) -> Vec<(&'a End, &'a End, &'a Bundle)> {
    let (a, b) = (&node(g, a).id, &node(g, b).id);
    g.links
        .iter()
        .filter_map(|l| {
            let bu = l.bundle.as_ref()?;
            if &l.a.node == a && &l.b.node == b {
                Some((&l.a, &l.b, bu))
            } else if &l.b.node == a && &l.a.node == b {
                Some((&l.b, &l.a, bu))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn a_nexus_port_channel_in_json_is_its_bundle_with_its_members() {
    let d = device("nxa", "cisco_nxos", "nx9300v104_a", "192.0.2.21");
    let lags: Vec<(Option<&str>, Vec<String>)> = d
        .rows("lag")
        .iter()
        .map(|r| (r.get("name"), r.list("members")))
        .collect();
    assert_eq!(
        lags.iter()
            .map(|(n, m)| (n.map(key), m.iter().map(|m| key(m)).collect::<Vec<_>>()))
            .collect::<Vec<_>>(),
        vec![
            (Some(key("Po10")), vec![key("Ethernet1/3")]),
            (
                Some(key("Po100")),
                vec![key("Ethernet1/1"), key("Ethernet1/2")]
            ),
        ],
        "{lags:?}"
    );
}

#[test]
fn the_two_nexus_switches_are_one_vpc_pair() {
    let g = build(&lab());
    let (a, b) = (node(&g, NXA).id.clone(), node(&g, NXB).id.clone());
    let pairs: Vec<&Group> = g
        .groups
        .iter()
        .filter(|x| x.kind == GroupKind::Mlag)
        .collect();
    assert_eq!(pairs.len(), 1, "{:#?}", g.groups);
    assert_eq!(pairs[0].nodes, {
        let mut v = vec![a.clone(), b.clone()];
        v.sort();
        v
    });
    assert_eq!(node(&g, NXA).pair.as_ref().map(|p| &p.1), Some(&b));
    assert_eq!(node(&g, NXB).pair.as_ref().map(|p| &p.1), Some(&a));
}

#[test]
fn a_bundle_into_the_vpc_pair_is_no_finding_and_each_end_is_its_port_channel() {
    let g = build(&lab());
    assert!(
        !g.findings.iter().any(|f| f.kind == "bundle_spans_devices"),
        "swa's Port-channel1 goes to the vPC pair, which is one switch to it: {:#?}",
        g.findings
    );
    for nx in [NXA, NXB] {
        let b = bundle(&g, "swa", nx);
        assert_eq!(b.len(), 1, "swa to {nx}: {b:#?}");
        let (near, far, _) = b[0];
        assert_eq!(near.port.as_deref().map(key), Some(key("Po1")));
        assert_eq!(far.port.as_deref().map(key), Some(key("Po10")), "{nx}");
    }
    // The peer link: Po100 of two members on each side.
    let peer = bundle(&g, NXA, NXB);
    assert_eq!(peer.len(), 1, "{peer:#?}");
    assert_eq!(peer[0].0.port.as_deref().map(key), Some(key("Po100")));
    assert_eq!(peer[0].1.port.as_deref().map(key), Some(key("Po100")));
    assert_eq!(peer[0].2.members.len(), 2);
    // And the two IOL switches' Port-channel2.
    let sw = bundle(&g, "swa", "swb");
    assert_eq!(sw.len(), 1, "{sw:#?}");
    assert_eq!(sw[0].0.port.as_deref().map(key), Some(key("Po2")));
    assert_eq!(sw[0].1.port.as_deref().map(key), Some(key("Po2")));
}
