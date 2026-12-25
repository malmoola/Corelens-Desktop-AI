//! The simulated campus's replies read as a collection reads them, with
//! no session and no device, and compared fact by fact: the network as it
//! is against itself, and against the scenarios that change it. A fault
//! moves facts only where its replies changed, and only in the tables those
//! replies feed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::textfsm::Engine;
use corelens_catalog::{load_dir, Catalog};
use corelens_collect::reply::{rows_from_reply, step_of};
use corelens_collect::run::RunOptions;
use corelens_collect::tables::across_commands;
use corelens_topology::diff::{fact_diff, FactChange};
use corelens_topology::Row;

const DEVICES: &[&str] = &[
    "CORE-1", "CORE-2", "DIST-1", "DIST-2", "ACC-1", "ACC-2", "ACC-3",
];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn campus() -> PathBuf {
    repo().join("crates/corelens-sim/networks/campus")
}

/// A command's reply file name, as the simulator names it.
fn slug(command: &str) -> String {
    let mut out = String::new();
    let mut dash = true;
    for c in command.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// One reply the scenario lays over a device.
struct Override {
    device: String,
    command: String,
    file: String,
}

/// A scenario's `overrides:`, each a one-line `{device: …, command: "…", file: …}`.
fn overrides(scenario: &str) -> Vec<Override> {
    let text =
        std::fs::read_to_string(campus().join(format!("scenarios/{scenario}.yaml"))).unwrap();
    let field = |line: &str, name: &str| -> String {
        let from = line
            .find(&format!("{name}: "))
            .unwrap_or_else(|| panic!("no {name} in {line}"))
            + name.len()
            + 2;
        let rest = &line[from..];
        let value = if let Some(quoted) = rest.strip_prefix('"') {
            &quoted[..quoted.find('"').unwrap()]
        } else {
            &rest[..rest.find([',', '}']).unwrap()]
        };
        value.trim().to_string()
    };
    let out: Vec<Override> = text
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("- {device:"))
        .map(|l| Override {
            device: field(l, "device"),
            command: field(l, "command"),
            file: field(l, "file"),
        })
        .collect();
    assert!(!out.is_empty(), "{scenario} lays nothing over the campus");
    out
}

struct Campus {
    catalog: Catalog,
    options: RunOptions,
}

impl Campus {
    fn new() -> Campus {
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
        Campus { catalog, options }
    }

    /// Every catalog command the device answers, by command: its own
    /// reply, or the scenario's in its place.
    fn replies(&self, device: &str, over: &[Override]) -> BTreeMap<String, String> {
        let dir = campus().join(device.to_lowercase());
        let mut out = BTreeMap::new();
        for c in self
            .catalog
            .commands
            .iter()
            .filter(|c| !c.cmd.contains('{') && c.parser != "api")
        {
            if let Ok(raw) = std::fs::read_to_string(dir.join(format!("{}.txt", slug(&c.cmd)))) {
                out.insert(c.cmd.clone(), raw);
            }
        }
        for o in over.iter().filter(|o| o.device == device) {
            out.insert(
                o.command.clone(),
                std::fs::read_to_string(campus().join("scenarios").join(&o.file)).unwrap(),
            );
        }
        out
    }

    /// One device's tables from its replies, joined across commands as a
    /// collection keeps them.
    fn tables(&self, replies: &BTreeMap<String, String>) -> Tables {
        let mut stored = Vec::new();
        for c in &self.catalog.commands {
            let Some(raw) = replies.get(&c.cmd) else {
                continue;
            };
            let reply = rows_from_reply(&step_of(c), raw, &self.catalog, &self.options);
            assert_eq!(
                reply.outcome.status, "ok",
                "`{}`: {:?}",
                c.cmd, reply.outcome.error
            );
            stored.extend(reply.rows.into_iter().map(|n| (c.id.clone(), n)));
        }
        across_commands(&mut stored, |s| s);
        let mut out = Tables::new();
        for (command, n) in stored {
            out.entry(n.table).or_default().push(Row {
                command,
                columns: n.columns,
                extra: n.extra,
                at: None,
            });
        }
        out
    }

    /// The tables each feeds, for every command the scenario lays over a device.
    fn fed(&self, over: &[Override]) -> BTreeMap<String, BTreeSet<String>> {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for o in over {
            let feeds = self
                .catalog
                .commands
                .iter()
                .find(|c| c.cmd == o.command)
                .map(|c| c.feeds.clone())
                .unwrap_or_default();
            out.entry(o.device.clone()).or_default().extend(feeds);
        }
        out
    }
}

/// One device's tables by name.
type Tables = BTreeMap<String, Vec<Row>>;

/// Every fact that moved between the campus as it is and under `over`,
/// and each device's tables before and after.
fn moved(
    campus: &Campus,
    over: &[Override],
) -> (Vec<FactChange>, BTreeMap<String, (Tables, Tables)>) {
    let mut facts = Vec::new();
    let mut sides = BTreeMap::new();
    for device in DEVICES {
        let before = campus.tables(&campus.replies(device, &[]));
        let after = campus.tables(&campus.replies(device, over));
        let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
        let empty = Vec::new();
        for table in names {
            facts.extend(fact_diff(
                device,
                table,
                before.get(table).unwrap_or(&empty),
                after.get(table).unwrap_or(&empty),
            ));
        }
        sides.insert(device.to_string(), (before, after));
    }
    (facts, sides)
}

/// Per device, the tables in which a fact moved.
fn tables_moved(facts: &[FactChange]) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in facts {
        out.entry(f.device.clone())
            .or_default()
            .insert(f.table.clone());
    }
    out
}

fn expect(pairs: &[(&str, &[&str])]) -> BTreeMap<String, BTreeSet<String>> {
    pairs
        .iter()
        .map(|(d, t)| (d.to_string(), t.iter().map(|t| t.to_string()).collect()))
        .collect()
}

/// What a scenario must move: exactly `want` per device, every one of
/// those tables among the ones its replies feed and none of them empty on
/// either side, and no volatile column counted.
fn holds(scenario: &str, want: BTreeMap<String, BTreeSet<String>>) {
    let campus = Campus::new();
    let over = overrides(scenario);
    let (facts, sides) = moved(&campus, &over);
    let got = tables_moved(&facts);
    assert_eq!(got, want, "{scenario}: the tables that moved, per device");
    let fed = campus.fed(&over);
    for (device, tables) in &got {
        for table in tables {
            assert!(
                fed.get(device).is_some_and(|f| f.contains(table)),
                "{scenario}: {device}'s {table} moved, but no reply laid over it feeds that table"
            );
            let (before, after) = &sides[device];
            assert!(
                before.get(table).is_some_and(|r| !r.is_empty())
                    && after.get(table).is_some_and(|r| !r.is_empty()),
                "{scenario}: {device}'s {table} is empty on one side"
            );
        }
    }
    for f in &facts {
        for c in &f.columns {
            assert!(
                !["age", "uptime", "hits"].contains(&c.column.as_str()),
                "{scenario}: {f:?} counts a volatile column"
            );
        }
    }
}

#[test]
fn the_campus_against_itself_moves_no_fact() {
    let campus = Campus::new();
    let (facts, sides) = moved(&campus, &[]);
    assert!(facts.is_empty(), "{facts:#?}");
    // And it is not empty: every device has its interfaces, neighbours and
    // spanning tree, and every routed one its routes.
    for (device, (before, _)) in &sides {
        let mut tables = vec!["device", "interface", "neighbor", "stp"];
        if !device.starts_with("ACC") {
            tables.push("route");
        }
        for table in tables {
            assert!(
                before.get(table).is_some_and(|r| !r.is_empty()),
                "{device} has no {table}"
            );
        }
    }
}

#[test]
fn a_suspended_port_channel_member_moves_facts_only_on_its_two_ends() {
    holds(
        "port-channel-member-suspended",
        expect(&[
            ("DIST-1", &["interface", "lag", "stp", "trunk"]),
            ("ACC-3", &["interface", "lag", "stp"]),
        ]),
    );
}

/// DIST-2, ACC-1 and ACC-2 see the change only in their spanning tree's
/// topology-change count and when it last changed: a counter and an age,
/// which are not facts. Their port roles and states are unchanged.
#[test]
fn a_vlan_missing_on_a_trunk_moves_the_trunk_spanning_tree_and_mac_tables() {
    holds(
        "vlan-missing-on-trunk",
        expect(&[
            ("DIST-1", &["mac_table", "stp", "trunk"]),
            ("DIST-2", &["mac_table"]),
            ("ACC-3", &["mac_table", "stp", "trunk"]),
        ]),
    );
    let campus = Campus::new();
    let over = overrides("vlan-missing-on-trunk");
    let (facts, _) = moved(&campus, &over);
    let po13 = facts
        .iter()
        .find(|f| f.device == "DIST-1" && f.table == "trunk" && f.key == "Po13")
        .expect("DIST-1's Po13 trunk changed");
    assert!(
        po13.columns.iter().any(|c| c.column == "allowed_vlans"
            && c.before == "10,20,30,99"
            && c.after == "10,20,99"),
        "{po13:?}"
    );
    for device in ["DIST-2", "ACC-1", "ACC-2"] {
        assert!(
            over.iter()
                .any(|o| o.device == device && o.command == "show spanning-tree detail"),
            "{device}'s spanning tree reply is laid over"
        );
    }
}

#[test]
fn a_suspended_bundle_member_is_a_fact_that_moves() {
    let campus = Campus::new();
    let (facts, _) = moved(&campus, &overrides("port-channel-member-suspended"));
    let po1 = facts
        .iter()
        .find(|f| f.device == "ACC-3" && f.table == "lag")
        .expect("ACC-3's bundle changed");
    assert_eq!(po1.change, "changed");
    assert_eq!(
        po1.columns
            .iter()
            .map(|c| (c.column.as_str(), c.before.as_str(), c.after.as_str()))
            .collect::<Vec<_>>(),
        [("member_interface_status", "P, P", "P, s")],
        "{po1:?}"
    );
}

fn row(cols: &[(&str, &str)]) -> Row {
    Row {
        command: "show_test".into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: Default::default(),
        at: None,
    }
}

#[test]
fn hits_ages_and_uptimes_never_count() {
    let acl = |hits| {
        row(&[
            ("name", "EDGE-IN"),
            ("seq", "10"),
            ("action", "permit"),
            ("hits", hits),
        ])
    };
    assert!(fact_diff("R1", "acl", &[acl("4")], &[acl("4096")]).is_empty());
    let route = |age| {
        row(&[
            ("vrf", ""),
            ("prefix", "192.0.2.0"),
            ("mask", "24"),
            ("next_hop", "198.51.100.1"),
            ("age", age),
        ])
    };
    assert!(fact_diff("R1", "route", &[route("00:01:00")], &[route("3d02h")]).is_empty());
    let device = |uptime| {
        row(&[
            ("hostname", "R1"),
            ("serial", "FAKE0001"),
            ("uptime", uptime),
        ])
    };
    assert!(fact_diff("R1", "device", &[device("1 hour")], &[device("9 weeks")]).is_empty());
    let neighbour = |uptime| {
        row(&[
            ("proto", "ospf"),
            ("neighbor_id", "192.0.2.2"),
            ("neighbor_ip", "198.51.100.2"),
            ("state", "FULL"),
            ("uptime", uptime),
        ])
    };
    assert!(fact_diff(
        "R1",
        "routing_neighbor",
        &[neighbour("00:00:10")],
        &[neighbour("5w2d")]
    )
    .is_empty());
    // A table keyed by all its columns leaves them out of its key too.
    let other = |age| {
        row(&[
            ("mac", "0000.0000.0001"),
            ("interface", "Gi1/0/1"),
            ("age", age),
        ])
    };
    assert!(fact_diff("R1", "unlisted", &[other("1")], &[other("200")]).is_empty());
    // Nor does the command as it was sent, which a reader of a kept run
    // puts beside the columns: the same rows read with a command written
    // another way are the same facts.
    let sent = |cmd| row(&[("interface", "Po13"), ("native_vlan", "99"), ("_cmd", cmd)]);
    for table in ["trunk", "unlisted"] {
        let (was, is) = (
            [sent("show interfaces trunk")],
            [sent("show interface trunk")],
        );
        assert!(fact_diff("SW-A", table, &was, &is).is_empty(), "{table}");
    }
    // What does count still counts.
    let changed = fact_diff(
        "R1",
        "route",
        &[route("00:01:00")],
        &[row(&[
            ("vrf", ""),
            ("prefix", "192.0.2.0"),
            ("mask", "24"),
            ("next_hop", "198.51.100.9"),
            ("age", "00:00:01"),
        ])],
    );
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].change, "changed");
    assert_eq!(
        changed[0]
            .columns
            .iter()
            .map(|c| c.column.as_str())
            .collect::<Vec<_>>(),
        ["next_hop"]
    );
}

/// A device tells one fact in the replies of several commands, each with
/// its own words for it: `show spanning-tree` has VLAN 30's port as
/// `VLAN0030`, `Po1`, `Root`, and `show spanning-tree detail` as `30`,
/// `Port-channel1`, `root`. What changed in it is told once.
#[test]
fn a_fact_two_commands_tell_in_their_own_words_moves_once() {
    let campus = Campus::new();
    let (facts, _) = moved(&campus, &overrides("vlan-missing-on-trunk"));
    let told: Vec<_> = facts
        .iter()
        .filter(|f| f.device == "ACC-3" && f.table == "stp")
        .map(|f| {
            let columns: Vec<_> = f
                .columns
                .iter()
                .filter(|c| ["role", "state", "root_port"].contains(&c.column.as_str()))
                .map(|c| (c.column.as_str(), c.before.as_str(), c.after.as_str()))
                .collect();
            (f.key.as_str(), columns)
        })
        .collect();
    assert_eq!(
        told,
        [
            ("30", vec![("root_port", "Po1", "Te1/1/3")]),
            ("30 Po1", vec![("role", "Root", "Desg")]),
            (
                "30 Te1/1/3",
                vec![("role", "Altn", "Root"), ("state", "BLK", "FWD")]
            ),
        ],
        "{facts:#?}"
    );

    // Nor is any port of any table named two ways among what moved.
    for scenario in ["vlan-missing-on-trunk", "port-channel-member-suspended"] {
        let (facts, _) = moved(&campus, &overrides(scenario));
        let mut met: BTreeMap<(String, String, String), String> = BTreeMap::new();
        for f in &facts {
            let as_one = f
                .key
                .split(' ')
                .map(corelens_topology::ifname::key)
                .collect::<Vec<_>>()
                .join(" ");
            let at = (f.device.clone(), f.table.clone(), as_one);
            if let Some(before) = met.insert(at, f.key.clone()) {
                panic!(
                    "{scenario}: {} {} is told as `{before}` and as `{}`",
                    f.device, f.table, f.key
                );
            }
        }
    }
}
