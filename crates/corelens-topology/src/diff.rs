//! Two collection runs compared: what appeared, what went, what
//! changed — devices, links, CDP/LLDP neighbours, routing neighbours, routes
//! and overlays. A device is the same device across runs when a serial or a
//! MAC is shared, else when its name is, never because a run reached it on
//! the same address; one renamed box is "renamed", not one lost and one new.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use corelens_discover::stp::{role_as_printed, state_as_printed};

use crate::details::instance_key;
use crate::identity::name_key;
use crate::ifname::{key, short};
use crate::model::*;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// `device`, `link`, `neighbor`, `routing_neighbor`, `route`, `overlay`.
    pub kind: String,
    /// `new`, `lost`, `changed`.
    pub change: String,
    /// What it is about, in words: `SW1 Gi1/0/1 — SW2 Gi1/0/2`.
    pub subject: String,
    pub before: String,
    pub after: String,
    /// The devices it is about, by the names the comparison gives them:
    /// the device itself, the device that reported a neighbour, a routing
    /// neighbour or a route, both ends of a link or an overlay.
    #[serde(skip)]
    pub devices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Count {
    pub kind: String,
    pub new: usize,
    pub lost: usize,
    pub changed: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RunDiff {
    pub changes: Vec<Change>,
    pub counts: Vec<Count>,
    /// Every table compared fact by fact, per device.
    pub facts: Vec<FactChange>,
}

/// One fact of one device's table that appeared, went, or changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactChange {
    pub device: String,
    pub table: String,
    /// What names the fact in its table: `Po13`, `192.0.2.50`, `10.0.0.0/8 (VRF A)`.
    pub key: String,
    /// `new`, `lost`, `changed`.
    pub change: String,
    /// For `changed`, each column that differs; for `new` and `lost`, every
    /// column the fact has, on its one side.
    pub columns: Vec<ColumnChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnChange {
    pub column: String,
    pub before: String,
    pub after: String,
}

/// The columns that name one fact in each table. A table not listed is
/// keyed by all its columns (any change is one fact lost and one new).
const FACT_KEYS: &[(&str, &[&str])] = &[
    ("device", &[]),
    ("interface", &["name"]),
    ("ip_address", &["vrf", "ip"]),
    (
        "neighbor",
        &["proto", "local_if", "rem_sysname", "rem_chassis_id"],
    ),
    ("mac_table", &["vlan", "mac"]),
    ("arp", &["vrf", "ip"]),
    ("vlan", &["vlan_id"]),
    ("lag", &["name"]),
    ("stp", &["instance", "interface"]),
    ("vrf", &["name"]),
    ("route", &["vrf", "prefix", "mask"]),
    ("fib", &["vrf", "prefix", "mask"]),
    ("poe", &["interface"]),
    ("port_auth", &["interface", "mac"]),
    ("endpoint_profile", &["mac"]),
    (
        "routing_neighbor",
        &["vrf", "proto", "neighbor_id", "neighbor_ip"],
    ),
    ("fhrp", &["proto", "group", "interface"]),
    ("policy_route", &["vrf", "seq", "in_if"]),
    // A rule that moved is the same rule renumbered: by what it matches.
    (
        "nat_rule",
        &[
            "type",
            "in_zone_if",
            "out_zone_if",
            "orig_src",
            "orig_dst",
            "service",
        ],
    ),
    ("fw_policy", &["name"]),
    ("fw_zone", &["name"]),
    ("fw_binding", &["policy", "interface", "direction"]),
    ("fw_object", &["name"]),
    ("tunnel", &["name"]),
    ("trunk", &["interface"]),
    ("aaa_server", &["proto", "address"]),
    // An IPv4 and an IPv6 list may share a name: the family is part of a rule.
    ("acl", &["name", "type", "seq"]),
    ("ha_pair", &["kind", "member"]),
    ("ap", &["ap_name"]),
    ("endpoint", &["mac"]),
];

/// Columns that move while nothing has changed: ages and uptimes.
// An access-list rule's hit count grows with every packet it matches.
const VOLATILE: &[&str] = &["age", "uptime", "hits"];

/// Whether a row's column is part of the fact: not an age or an uptime,
/// and not what the reader of a kept run put beside the columns (`_cmd`,
/// the command as it was sent). The same table read with a command written
/// another way is the same table.
fn counts(column: &str) -> bool {
    !column.starts_with('_') && !VOLATILE.contains(&column)
}

/// What a parser returns beyond a table's columns that is still part of
/// the fact: a bundle's members are its columns, but whether each is
/// bundled or suspended is only in the template's own field.
const FACT_EXTRA: &[(&str, &[&str])] = &[("lag", &["member_interface_status"])];

/// A value of `table`'s `column` in one spelling, whichever command said it.
/// The commands that tell a spanning tree each have their own: a tree is
/// `VLAN0030` in one and `30` in another, its port `Port-channel1` and
/// `Po1`, a role `root` and `Root`. Compared as written, one port's change
/// was as many facts as there are commands that show the port.
fn in_one_spelling(table: &str, column: &str, value: &str) -> String {
    let v = value.trim();
    match (table, column) {
        ("stp", "instance") => instance_key(v),
        // A bridge that is the root says so in place of a port.
        ("stp", "interface" | "root_port") if !v.contains(' ') => short(v),
        ("stp", "role") => role_as_printed(v),
        ("stp", "state") => state_as_printed(v),
        _ => v.to_string(),
    }
}

/// What names `row` as a fact of `table`, as `fact_diff` reports it in
/// `FactChange::key`: its table's key columns that have a value, joined
/// by a space (`Po13`, `10.0.1.2 31`, `A 10.0.0.0 8`).
pub fn fact_key(table: &str, r: &Row) -> String {
    let keys: Vec<&str> = FACT_KEYS
        .iter()
        .find(|(t, _)| *t == table)
        .map(|(_, k)| k.to_vec())
        .unwrap_or_default();
    let mut parts: Vec<String> = keys
        .iter()
        .filter_map(|k| r.get(k).map(|v| in_one_spelling(table, k, v)))
        .collect();
    // A rule without a name is known by its position.
    if table == "fw_policy" && parts.is_empty() {
        parts.extend(r.get("seq").map(str::to_string));
    }
    // An IPv4 and an IPv6 list of one name bound in one place are two
    // bindings; the family is kept beside the columns where the reader
    // names it.
    if table == "fw_binding" {
        parts.extend(
            r.extra
                .get("family")
                .and_then(serde_json::Value::as_str)
                .filter(|f| !f.trim().is_empty())
                .map(str::to_string),
        );
    }
    if keys.is_empty() && table != "device" {
        parts = r
            .columns
            .iter()
            .filter(|(c, v)| counts(c) && !v.trim().is_empty())
            .map(|(c, v)| format!("{c}={v}"))
            .collect();
    }
    parts.join(" ")
}

/// One device's table as facts, keyed as two runs are compared: key →
/// column → its values (several rows under one key, two equal-cost next
/// hops, are one fact with both).
pub fn facts_of(table: &str, rows: &[Row]) -> BTreeMap<String, BTreeMap<String, BTreeSet<String>>> {
    let mut out: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for r in rows {
        let cols = out.entry(fact_key(table, r)).or_default();
        for (c, v) in &r.columns {
            if counts(c) && !v.trim().is_empty() {
                cols.entry(c.clone())
                    .or_default()
                    .insert(in_one_spelling(table, c, v));
            }
        }
        for name in FACT_EXTRA
            .iter()
            .filter(|(t, _)| *t == table)
            .flat_map(|(_, names)| names.iter())
        {
            let value = match r.extra.get(*name) {
                Some(serde_json::Value::Array(items)) => items
                    .iter()
                    .map(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| v.to_string())
                    })
                    .map(|v| v.trim().to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                Some(serde_json::Value::String(v)) => v.trim().to_string(),
                _ => continue,
            };
            if !value.is_empty() {
                cols.entry((*name).to_string()).or_default().insert(value);
            }
        }
    }
    out
}

fn joined(v: Option<&BTreeSet<String>>) -> String {
    v.map(|s| s.iter().cloned().collect::<Vec<_>>().join(" | "))
        .unwrap_or_default()
}

/// Every table of every device in both runs, compared fact by fact. A
/// device is the same across runs as the graph comparison decided.
fn fact_changes(before: &Side, bn: &Names, after: &Side, an: &Names) -> Vec<FactChange> {
    type Tables = BTreeMap<String, BTreeMap<String, Vec<Row>>>;
    let by_device = |side: &Side, names: &Names| -> Tables {
        let dn = device_names(side.graph, names);
        let mut out: Tables = BTreeMap::new();
        for d in side.devices {
            let Some(me) = dn(&d.device_id) else { continue };
            for (table, rows) in &d.tables {
                out.entry(me.clone())
                    .or_default()
                    .entry(table.clone())
                    .or_default()
                    .extend(rows.iter().cloned());
            }
        }
        out
    };
    let (b, a) = (by_device(before, bn), by_device(after, an));
    let mut out = Vec::new();
    // Only devices in both runs: a device that came or went is said once, as a device.
    for (device, at) in &a {
        let Some(bt) = b.get(device) else { continue };
        let tables: BTreeSet<&String> = at.keys().chain(bt.keys()).collect();
        for table in tables {
            let empty = Vec::new();
            out.extend(fact_diff(
                device,
                table,
                bt.get(table).unwrap_or(&empty),
                at.get(table).unwrap_or(&empty),
            ));
        }
    }
    out
}

/// One device's table read twice, compared fact by fact: each fact that
/// appeared, went or changed between `before` and `after`. A fact is named
/// by its table's key columns; ages, uptimes and hit counts never count as
/// a change, and two rows under one key (two equal-cost next hops) are one
/// fact with both values.
pub fn fact_diff(device: &str, table: &str, before: &[Row], after: &[Row]) -> Vec<FactChange> {
    let fb = facts_of(table, before);
    let fa = facts_of(table, after);
    let mut out = Vec::new();
    let mut push = |key: &str, change: &str, columns: Vec<ColumnChange>| {
        out.push(FactChange {
            device: device.to_string(),
            table: table.to_string(),
            key: key.to_string(),
            change: change.into(),
            columns,
        })
    };
    for (key, cols) in &fa {
        match fb.get(key) {
            None => push(
                key,
                "new",
                cols.iter()
                    .map(|(c, v)| ColumnChange {
                        column: c.clone(),
                        before: String::new(),
                        after: joined(Some(v)),
                    })
                    .collect(),
            ),
            Some(was) => {
                let names: BTreeSet<&String> = cols.keys().chain(was.keys()).collect();
                let diffs: Vec<ColumnChange> = names
                    .into_iter()
                    .filter(|c| cols.get(*c) != was.get(*c))
                    .map(|c| ColumnChange {
                        column: c.clone(),
                        before: joined(was.get(c)),
                        after: joined(cols.get(c)),
                    })
                    .collect();
                if !diffs.is_empty() {
                    push(key, "changed", diffs);
                }
            }
        }
    }
    for (key, cols) in &fb {
        if !fa.contains_key(key) {
            push(
                key,
                "lost",
                cols.iter()
                    .map(|(c, v)| ColumnChange {
                        column: c.clone(),
                        before: joined(Some(v)),
                        after: String::new(),
                    })
                    .collect(),
            );
        }
    }
    out
}

/// One run: its devices and the graph built from them.
pub struct Side<'a> {
    pub graph: &'a Graph,
    pub devices: &'a [DeviceIn],
}

/// Each node of `after` → the name of the `before` node it is, when it is one.
fn match_nodes(before: &Graph, after: &Graph) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    // Strongest evidence first, across every node, so a name match never
    // takes a box a serial would have claimed.
    type Test = fn(&Node, &Node) -> bool;
    let tests: [Test; 3] = [
        |a, b| a.serials.iter().any(|s| b.serials.contains(s)),
        // A MAC in common, unless each read a serial and none is shared:
        // two clusters carry the same virtual MAC and are not one box.
        |a, b| {
            a.macs.iter().any(|m| b.macs.contains(m))
                && (a.serials.is_empty()
                    || b.serials.is_empty()
                    || !a.serials.is_disjoint(&b.serials))
        },
        |a, b| !name_key(&a.name).is_empty() && name_key(&a.name) == name_key(&b.name),
    ];
    for test in tests {
        for n in &after.nodes {
            if out.contains_key(&n.id) {
                continue;
            }
            if let Some(b) = before
                .nodes
                .iter()
                .find(|b| b.kind == n.kind && !taken.contains(&b.id) && test(n, b))
            {
                taken.insert(b.id.clone());
                out.insert(n.id.clone(), b.name.clone());
            }
        }
    }
    out
}

/// The name a node goes by in both runs: the earlier run's, when matched.
struct Names {
    of: BTreeMap<String, String>,
}

impl Names {
    fn get(&self, id: &str) -> String {
        self.of.get(id).cloned().unwrap_or_else(|| id.to_string())
    }
}

fn names_for(g: &Graph, matched: Option<&BTreeMap<String, String>>) -> Names {
    Names {
        of: g
            .nodes
            .iter()
            .map(|n| {
                (
                    n.id.clone(),
                    matched
                        .and_then(|m| m.get(&n.id).cloned())
                        .unwrap_or_else(|| n.name.clone()),
                )
            })
            .collect(),
    }
}

fn link_key(names: &Names, l: &Link) -> (String, String) {
    let a = format!(
        "{}\u{0}{}",
        name_key(&names.get(&l.a.node)),
        l.a.port.as_deref().map(key).unwrap_or_default()
    );
    let b = format!(
        "{}\u{0}{}",
        name_key(&names.get(&l.b.node)),
        l.b.port.as_deref().map(key).unwrap_or_default()
    );
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// A link in words: its two ends with their ports. The way out is no
/// cable and is worded as what it is: the device, the interface it leaves
/// by, and the next hop of its default route.
fn link_words(names: &Names, l: &Link) -> String {
    let end = |e: &End| {
        format!(
            "{}{}",
            names.get(&e.node),
            e.port
                .as_deref()
                .map(|p| format!(" {}", crate::ifname::short(p)))
                .unwrap_or_default()
        )
    };
    if l.kind == LinkKind::DefaultRoute {
        return format!("{}: the way out by {}", end(&l.a), names.get(&l.b.node));
    }
    format!("{} — {}", end(&l.a), end(&l.b))
}

fn link_ends(names: &Names, l: &Link) -> Vec<String> {
    vec![names.get(&l.a.node), names.get(&l.b.node)]
}

/// How a link is known: its kind and confidence. The way out is known by
/// a route, which is said in words and has no confidence to compare.
fn how_seen(l: &Link) -> String {
    if l.kind == LinkKind::DefaultRoute {
        return "the next hop of its default route".to_string();
    }
    let kind = serde_json::to_value(l.kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    format!("{kind}, confidence {:.1}", l.confidence)
}

/// A collected device's name in the shared naming, from its device id.
fn device_names<'a>(g: &'a Graph, names: &'a Names) -> impl Fn(&str) -> Option<String> + 'a {
    move |device_id: &str| {
        g.nodes
            .iter()
            .find(|n| n.device_ids.iter().any(|d| d == device_id))
            .map(|n| names.get(&n.id))
    }
}

/// Each collected device by the name [`diff`] gives it, with the device
/// ids it has in each run (none on a side it is not in), so a fact the
/// diff names can be traced back to the rows of either run.
pub fn device_ids(before: &Side, after: &Side) -> BTreeMap<String, (Vec<String>, Vec<String>)> {
    let matched = match_nodes(before.graph, after.graph);
    let bn = names_for(before.graph, None);
    let an = names_for(after.graph, Some(&matched));
    let mut out: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
    for n in before
        .graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
    {
        out.entry(bn.get(&n.id))
            .or_default()
            .0
            .extend(n.device_ids.iter().cloned());
    }
    for n in after
        .graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
    {
        out.entry(an.get(&n.id))
            .or_default()
            .1
            .extend(n.device_ids.iter().cloned());
    }
    out
}

pub fn diff(before: Side, after: Side) -> RunDiff {
    let matched = match_nodes(before.graph, after.graph);
    let bn = names_for(before.graph, None);
    let an = names_for(after.graph, Some(&matched));
    let mut changes: Vec<Change> = Vec::new();
    let mut push =
        |kind: &str, change: &str, devices: Vec<String>, subject: String, b: String, a: String| {
            changes.push(Change {
                kind: kind.into(),
                change: change.into(),
                subject,
                before: b,
                after: a,
                devices,
            })
        };

    // Devices: the collected ones.
    let collected = |g: &Graph| {
        g.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Collected)
            .map(|n| n.id.clone())
            .collect::<Vec<_>>()
    };
    let before_names: BTreeSet<String> = collected(before.graph)
        .iter()
        .map(|id| bn.get(id))
        .collect();
    for id in collected(after.graph) {
        let n = after.graph.node(&id).unwrap();
        match matched.get(&id) {
            Some(was) if before_names.contains(was) => {
                if name_key(was) != name_key(&n.name) {
                    push(
                        "device",
                        "changed",
                        vec![was.clone()],
                        was.clone(),
                        format!("named {was}"),
                        format!("named {}", n.name),
                    );
                }
                let b = before.graph.nodes.iter().find(|x| &x.name == was).unwrap();
                if b.version != n.version && b.version.is_some() && n.version.is_some() {
                    push(
                        "device",
                        "changed",
                        vec![was.clone()],
                        was.clone(),
                        format!("version {}", b.version.clone().unwrap_or_default()),
                        format!("version {}", n.version.clone().unwrap_or_default()),
                    );
                }
            }
            _ => push(
                "device",
                "new",
                vec![n.name.clone()],
                n.name.clone(),
                String::new(),
                n.model.clone().or(n.os.clone()).unwrap_or_default(),
            ),
        }
    }
    let after_names: BTreeSet<String> =
        collected(after.graph).iter().map(|id| an.get(id)).collect();
    for id in collected(before.graph) {
        let name = bn.get(&id);
        if !after_names.contains(&name) {
            let n = before.graph.node(&id).unwrap();
            push(
                "device",
                "lost",
                vec![name.clone()],
                name,
                n.model.clone().or(n.os.clone()).unwrap_or_default(),
                String::new(),
            );
        }
    }

    // Links, by their two ends.
    let bl: BTreeMap<(String, String), &Link> = before
        .graph
        .links
        .iter()
        .map(|l| (link_key(&bn, l), l))
        .collect();
    let al: BTreeMap<(String, String), &Link> = after
        .graph
        .links
        .iter()
        .map(|l| (link_key(&an, l), l))
        .collect();
    for (k, l) in &al {
        match bl.get(k) {
            None => push(
                "link",
                "new",
                link_ends(&an, l),
                link_words(&an, l),
                String::new(),
                how_seen(l),
            ),
            Some(b) if (b.confidence - l.confidence).abs() > f32::EPSILON => push(
                "link",
                "changed",
                link_ends(&an, l),
                link_words(&an, l),
                how_seen(b),
                how_seen(l),
            ),
            _ => {}
        }
    }
    for (k, l) in &bl {
        if !al.contains_key(k) {
            push(
                "link",
                "lost",
                link_ends(&bn, l),
                link_words(&bn, l),
                how_seen(l),
                String::new(),
            );
        }
    }

    // CDP/LLDP neighbours, as each device said.
    let neighbours =
        |side: &Side, names: &Names| -> BTreeMap<(String, String, String), (String, String)> {
            let dn = device_names(side.graph, names);
            let mut out = BTreeMap::new();
            for d in side.devices {
                let Some(me) = dn(&d.device_id) else { continue };
                for r in d.rows("neighbor") {
                    let far = r
                        .get("rem_sysname")
                        .or(r.get("rem_chassis_id"))
                        .unwrap_or("")
                        .to_string();
                    let local = r.get("local_if").unwrap_or("").to_string();
                    let port = r.get("rem_port_id").unwrap_or("").to_string();
                    out.insert(
                        (me.clone(), key(&local), name_key(&far)),
                        (
                            format!("{me} {} → {far}", crate::ifname::short(&local)),
                            port,
                        ),
                    );
                }
            }
            out
        };
    let bnb = neighbours(&before, &bn);
    let anb = neighbours(&after, &an);
    for (k, (words, port)) in &anb {
        match bnb.get(k) {
            None => push(
                "neighbor",
                "new",
                vec![k.0.clone()],
                words.clone(),
                String::new(),
                port.clone(),
            ),
            Some((_, was)) if key(was) != key(port) => push(
                "neighbor",
                "changed",
                vec![k.0.clone()],
                words.clone(),
                was.clone(),
                port.clone(),
            ),
            _ => {}
        }
    }
    for (k, (words, port)) in &bnb {
        if !anb.contains_key(k) {
            push(
                "neighbor",
                "lost",
                vec![k.0.clone()],
                words.clone(),
                port.clone(),
                String::new(),
            );
        }
    }

    // Routing neighbours, and their state.
    let peers =
        |side: &Side, names: &Names| -> BTreeMap<(String, String, String), (String, String)> {
            let dn = device_names(side.graph, names);
            let mut out = BTreeMap::new();
            for d in side.devices {
                let Some(me) = dn(&d.device_id) else { continue };
                for r in d.rows("routing_neighbor") {
                    let who = r
                        .get("neighbor_ip")
                        .or(r.get("neighbor_id"))
                        .unwrap_or("")
                        .to_string();
                    let proto = r.get("proto").unwrap_or("").to_ascii_lowercase();
                    out.insert(
                        (me.clone(), proto.clone(), who.clone()),
                        (
                            format!("{me} {proto} {who}"),
                            r.get("state").unwrap_or("").to_string(),
                        ),
                    );
                }
            }
            out
        };
    let bp = peers(&before, &bn);
    let ap = peers(&after, &an);
    for (k, (words, state)) in &ap {
        match bp.get(k) {
            None => push(
                "routing_neighbor",
                "new",
                vec![k.0.clone()],
                words.clone(),
                String::new(),
                state.clone(),
            ),
            Some((_, was)) if was != state => push(
                "routing_neighbor",
                "changed",
                vec![k.0.clone()],
                words.clone(),
                was.clone(),
                state.clone(),
            ),
            _ => {}
        }
    }
    for (k, (words, state)) in &bp {
        if !ap.contains_key(k) {
            push(
                "routing_neighbor",
                "lost",
                vec![k.0.clone()],
                words.clone(),
                state.clone(),
                String::new(),
            );
        }
    }

    // Routes, per device and VRF.
    let routes = |g: &Graph, names: &Names| -> BTreeMap<(String, String, String), String> {
        let mut out = BTreeMap::new();
        for n in g.nodes.iter().filter(|n| n.kind == NodeKind::Collected) {
            let me = names.get(&n.id);
            for r in &n.routes {
                let mut hops = r.next_hops.clone();
                hops.sort();
                let via = if hops.is_empty() {
                    r.interface.clone().unwrap_or_default()
                } else {
                    hops.join(", ")
                };
                out.insert(
                    (
                        me.clone(),
                        r.vrf.clone().unwrap_or_else(|| "default".into()),
                        r.prefix.clone(),
                    ),
                    format!("{} via {via}", r.proto),
                );
            }
        }
        out
    };
    let br = routes(before.graph, &bn);
    let ar = routes(after.graph, &an);
    let words = |(dev, vrf, prefix): &(String, String, String)| {
        if vrf == "default" {
            format!("{dev} {prefix}")
        } else {
            format!("{dev} {prefix} (VRF {vrf})")
        }
    };
    for (k, v) in &ar {
        match br.get(k) {
            None => push(
                "route",
                "new",
                vec![k.0.clone()],
                words(k),
                String::new(),
                v.clone(),
            ),
            Some(was) if was != v => push(
                "route",
                "changed",
                vec![k.0.clone()],
                words(k),
                was.clone(),
                v.clone(),
            ),
            _ => {}
        }
    }
    for (k, v) in &br {
        if !ar.contains_key(k) {
            push(
                "route",
                "lost",
                vec![k.0.clone()],
                words(k),
                v.clone(),
                String::new(),
            );
        }
    }

    // Overlays.
    let overlays = |g: &Graph, names: &Names| -> BTreeMap<(String, String, String), String> {
        g.overlays
            .iter()
            .map(|o| {
                let far =
                    o.b.as_deref()
                        .map(|b| names.get(b))
                        .or(o.remote_ip.clone())
                        .unwrap_or_default();
                (
                    (names.get(&o.a), o.kind.clone(), far.clone()),
                    format!(
                        "{} {} to {far}{}",
                        names.get(&o.a),
                        o.kind,
                        o.name
                            .as_deref()
                            .map(|n| format!(" ({n})"))
                            .unwrap_or_default()
                    ),
                )
            })
            .collect()
    };
    let bo = overlays(before.graph, &bn);
    let ao = overlays(after.graph, &an);
    for (k, w) in &ao {
        if !bo.contains_key(k) {
            push(
                "overlay",
                "new",
                vec![k.0.clone(), k.2.clone()],
                w.clone(),
                String::new(),
                k.1.clone(),
            );
        }
    }
    for (k, w) in &bo {
        if !ao.contains_key(k) {
            push(
                "overlay",
                "lost",
                vec![k.0.clone(), k.2.clone()],
                w.clone(),
                k.1.clone(),
                String::new(),
            );
        }
    }

    let mut counts: Vec<Count> = Vec::new();
    for kind in [
        "device",
        "link",
        "neighbor",
        "routing_neighbor",
        "route",
        "overlay",
    ] {
        let of = |c: &str| {
            changes
                .iter()
                .filter(|x| x.kind == kind && x.change == c)
                .count()
        };
        counts.push(Count {
            kind: kind.into(),
            new: of("new"),
            lost: of("lost"),
            changed: of("changed"),
        });
    }
    let facts = fact_changes(&before, &bn, &after, &an);
    RunDiff {
        changes,
        counts,
        facts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(columns: &[(&str, &str)], extra: serde_json::Value) -> Row {
        Row {
            command: String::new(),
            columns: columns
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: extra.as_object().cloned().unwrap_or_default(),
            at: None,
        }
    }

    /// An IPv4 and an IPv6 list may share a name and a sequence number
    /// (NX-OS's `ip access-list X` and `ipv6 access-list X`): they are two
    /// rules, and a change to one is no change to the other.
    #[test]
    fn an_ipv4_and_an_ipv6_rule_of_one_name_and_number_are_two_facts() {
        let v4 = row(
            &[
                ("name", "MGMT"),
                ("type", "ipv4"),
                ("seq", "10"),
                ("action", "permit"),
                ("src", "10.0.0.0/8"),
            ],
            serde_json::json!({}),
        );
        let v6 = row(
            &[
                ("name", "MGMT"),
                ("type", "ipv6"),
                ("seq", "10"),
                ("action", "permit"),
                ("src", "2001:db8::/32"),
            ],
            serde_json::json!({}),
        );
        let facts = facts_of("acl", &[v4, v6]);
        assert_eq!(facts.len(), 2, "{facts:#?}");
        assert!(
            facts.values().all(|cols| cols["src"].len() == 1),
            "{facts:#?}"
        );
    }

    /// An IPv4 and an IPv6 list of one name applied to one interface in
    /// one direction are two bindings.
    #[test]
    fn an_ipv4_and_an_ipv6_binding_of_one_name_are_two_facts() {
        let v4 = row(
            &[
                ("policy", "MGMT"),
                ("interface", "Ethernet1/1"),
                ("direction", "in"),
            ],
            serde_json::json!({"family": "ipv4"}),
        );
        let v6 = row(
            &[
                ("policy", "MGMT"),
                ("interface", "Ethernet1/1"),
                ("direction", "in"),
            ],
            serde_json::json!({"family": "ipv6"}),
        );
        assert_eq!(facts_of("fw_binding", &[v4, v6]).len(), 2);
        // A binding whose reader names no family is keyed as before.
        let asa = row(
            &[
                ("policy", "OUTSIDE-IN"),
                ("interface", "outside"),
                ("direction", "in"),
            ],
            serde_json::json!({}),
        );
        assert_eq!(
            facts_of("fw_binding", &[asa]).keys().collect::<Vec<_>>(),
            ["OUTSIDE-IN outside in"]
        );
    }
}
