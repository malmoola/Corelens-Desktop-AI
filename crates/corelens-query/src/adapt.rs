//! A collection run's rows read as Diagnose's analyses read a diagnosis.
//!
//! The analyses across devices (`corelens_diagnose::analyses`) compare
//! tables named and shaped by the diagnose playbooks: `switchport` rows
//! with `port`, `mode`, `native` and `allowed`; `vlans` rows with `vlan`
//! and `status`; and so on. A collection run holds the same facts in its
//! typed tables under the catalog's column names. The map here takes each
//! of those to the other, and nothing else: the comparisons themselves are
//! Diagnose's, called unchanged, so a finding over a run is the finding a
//! diagnosis over the same replies gives.
//!
//! Some tables the analyses read have no counterpart in a collection run
//! (error counters, sessions, VPN security associations, DHCP relays; see
//! [`NOT_KEPT`]). An analysis that reads one of them, or a table this run
//! holds no row of, is reported as not available over the run, with the
//! table named. It is never reported as passed.

use std::collections::{BTreeMap, BTreeSet};

use corelens_diagnose::analyses::{canon_port, Analyses, AnalysisSpec, DeviceTables, Input};
use corelens_diagnose::model::{Finding, TopoLink};
use corelens_topology::identity::name_key;
use corelens_topology::{DeviceIn, Row};
use serde::Serialize;
use serde_json::Value;

/// Each table the analyses read that a collection run can supply: the
/// analyses' name for it, the run's tables it is read from, and the word a
/// message uses for it.
pub const TABLE_MAP: &[(&str, &[&str], &str)] = &[
    ("interfaces", &["interface"], "interface"),
    // A port's switchport settings (`show interfaces switchport` and the
    // like, kept in `interface`), with each trunk's own report beside them.
    ("switchport", &["interface", "trunk"], "trunk"),
    ("vlans", &["vlan"], "vlan"),
    ("neighbors", &["neighbor"], "neighbor"),
    ("stp_root", &["stp"], "spanning-tree root"),
    ("fhrp", &["fhrp"], "fhrp"),
    ("arp", &["arp"], "arp"),
    ("ip_interfaces", &["ip_address"], "ip_address"),
    ("ospf", &["routing_neighbor"], "OSPF neighbour"),
    ("vrf_rt", &["vrf"], "vrf"),
    ("aps", &["ap"], "ap"),
];

/// The tables the analyses read that a collection run does not keep, and
/// what each holds.
pub const NOT_KEPT: &[(&str, &str)] = &[
    ("counters", "per-port error counters or MTU"),
    (
        "acl_entries",
        "access-list lines as the device expanded them",
    ),
    ("nat_rules", "NAT rules with the zone each applies in"),
    ("fw_sessions", "firewall sessions"),
    ("vpn_peers", "site-to-site tunnel groups"),
    ("vpn_sas", "IKE security associations"),
    ("helpers", "DHCP relay addresses"),
    // Kept by the collectors in each platform's own words for its trees;
    // the loop check reads Cisco IOS's.
    (
        "stp_ports",
        "spanning-tree port states in the form this check reads",
    ),
];

/// The analyses that compare with the run before: over one run alone they
/// have nothing to compare.
pub const NEEDS_PREVIOUS: &[&str] = &["x.stp_root_moved", "x.ospf_neighbor_lost"];

/// The analyses that compare the project's diagram with what the devices
/// say. A collection run's links are what the devices said, so over a run
/// these would compare the devices with themselves.
pub const DIAGRAM: &[&str] = &["x.link_not_seen", "x.neighbor_not_drawn"];

/// Where an adapted row came from: one row of the run's own tables.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// The run's table (`trunk`, `interface`), without its `d_` prefix.
    pub table: String,
    /// The command as it was sent; the catalog step's id where the run
    /// kept no command line behind the row.
    pub command: String,
    /// The row's line in the device's command log, where the run kept one.
    pub seq: Option<i64>,
    /// When the reply arrived, in ms since the epoch, by this computer's
    /// clock (not a time the device reported), where the run kept it.
    pub at: Option<i64>,
    /// The row's hash, which its evidence handle names it by
    /// ([`crate::cite::hash_of`]).
    pub hash: String,
}

/// A collection run as the analyses read it.
#[derive(Debug, Clone, Default)]
pub struct Adapted {
    /// Device name → its tables, in the analyses' own field names.
    pub now: BTreeMap<String, DeviceTables>,
    /// Device name → table → for each row of `now`, the run's rows it was
    /// read from, in the same order.
    pub sources: BTreeMap<String, BTreeMap<String, Vec<Vec<Source>>>>,
    /// Device name → its role, as the run identified it. A caller that
    /// knows the project's roles (`core`, `distribution`, `access`) puts
    /// them here; the spanning-tree analysis reads them.
    pub roles: BTreeMap<String, String>,
    /// The run's links, with each pair of bundles whose members a link
    /// joins added as a link of its own: a trunk is configured on the
    /// port-channel, and its members only follow it.
    pub links: Vec<TopoLink>,
    /// The run's id, where the caller knows it: a comparison with an
    /// earlier run cites that run's answers by it, and cites none without.
    pub run: String,
}

impl Adapted {
    /// The answers that filled each device's tables, as the analyses cite
    /// them: per table, each answer with the rows it filled, rows from one
    /// answer next to each other taken together.
    pub fn cited_sources(&self) -> BTreeMap<String, corelens_diagnose::model::Sources> {
        let mut out = BTreeMap::new();
        for (device, tables) in &self.sources {
            let mut per = corelens_diagnose::model::Sources::new();
            for (table, rows) in tables {
                let mut filled: Vec<corelens_diagnose::model::Source> = Vec::new();
                for (i, from) in rows.iter().enumerate() {
                    for s in from {
                        let asked_ms = s.at.unwrap_or(0);
                        match filled.iter_mut().find(|f| {
                            f.command == s.command && f.asked_ms == asked_ms && f.rows.end == i
                        }) {
                            Some(f) => f.rows.end = i + 1,
                            None => filled.push(corelens_diagnose::model::Source {
                                command: s.command.clone(),
                                asked_ms,
                                rows: i..i + 1,
                            }),
                        }
                    }
                }
                per.insert(table.clone(), filled);
            }
            out.insert(device.clone(), per);
        }
        out
    }

    /// The devices with at least one row of the analyses' `table`.
    pub fn holding(&self, table: &str) -> BTreeSet<&str> {
        self.now
            .iter()
            .filter(|(_, t)| t.get(table).is_some_and(|r| !r.is_empty()))
            .map(|(d, _)| d.as_str())
            .collect()
    }

    /// The device of this run that `name` means, case and domain aside.
    pub fn device(&self, name: &str) -> Option<&str> {
        let key = name_key(name);
        self.now
            .keys()
            .find(|d| name_key(d) == key)
            .map(String::as_str)
    }
}

/// A device's name as the run's links name it: its own hostname, else the
/// name its prompt shows, else the address it was reached on. The topology
/// builder names a collected device the same way.
pub fn device_name(d: &DeviceIn) -> String {
    if let Some(h) = d.rows("device").iter().find_map(|r| r.get("hostname")) {
        return h.to_string();
    }
    let p = d.prompt.trim().trim_end_matches(['#', '>', '$', ' ']);
    let p = p.rsplit('@').next().unwrap_or(p);
    let p = p
        .split([':', '(', ' '])
        .next()
        .unwrap_or("")
        .trim_matches(['[', ']', '<', '>']);
    if p.is_empty() {
        d.host.clone()
    } else {
        p.to_string()
    }
}

/// A column, or a key the row kept beside its columns, as text: a list is
/// joined with commas, the way Diagnose reads a list field.
fn field(r: &Row, key: &str) -> String {
    if let Some(v) = r.get(key) {
        return v.to_string();
    }
    match r.extra.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn source(table: &str, r: &Row) -> Source {
    let command = r
        .columns
        .get("_cmd")
        .filter(|c| !c.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| r.command.clone());
    Source {
        table: table.to_string(),
        command,
        seq: r.extra.get("_seq").and_then(Value::as_i64),
        at: r.at,
        hash: crate::cite::hash_of(r),
    }
}

fn row(pairs: &[(&str, String)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// A port's state in the analyses' words (`up`, `down`, `admin-down`,
/// `err-disabled`) from the run's administrative and operational columns,
/// which hold each platform's own (`connected`, `notconnect`, `disabled`,
/// `administratively down`). `None` where the row does not say.
fn port_state(admin: &str, oper: &str) -> Option<&'static str> {
    let a = admin.trim().to_ascii_lowercase();
    let o = oper.trim().to_ascii_lowercase();
    if a == "err-disabled" || o == "err-disabled" {
        return Some("err-disabled");
    }
    if a.contains("administratively")
        || matches!(a.as_str(), "admin down" | "admin-down" | "disabled")
    {
        return Some("admin-down");
    }
    match a.as_str() {
        "connected" | "monitoring" => return Some("up"),
        "notconnect" | "not connected" | "sfpabsent" | "inactive" | "suspended" => {
            return Some("down")
        }
        _ => {}
    }
    let link = match o.as_str() {
        "up" | "connected" => Some("up"),
        "down" | "notconnect" | "lowerlayerdown" | "notpresent" => Some("down"),
        _ => None,
    };
    match a.as_str() {
        // Down while enabled: the link, not the configuration.
        "down" => Some("down"),
        _ => link,
    }
}

/// How much of a port's state a row tells, best first: a row with speed or
/// duplex is the port's status line, which also says its link.
fn rank(r: &Row) -> u8 {
    if r.get("duplex").is_some() || r.get("speed").is_some() {
        0
    } else if r.get("oper").is_some() {
        1
    } else {
        2
    }
}

/// Rows of the analyses' tables, each with the run's rows behind it.
type Built = Vec<(BTreeMap<String, String>, Vec<Source>)>;

/// One row per port, from every row the run holds of it: a port is
/// reported by several commands (its status, its description, its
/// addresses), each a row of `interface`.
fn interfaces(d: &DeviceIn) -> Built {
    let mut ports: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for r in d.rows("interface") {
        let Some(name) = r.get("name") else { continue };
        let key = canon_port(name);
        if !ports.contains_key(&key) {
            order.push(key.clone());
        }
        ports.entry(key).or_default().push(r);
    }
    let mut out = Vec::new();
    for key in order {
        let mut rows = ports.remove(&key).unwrap_or_default();
        rows.sort_by_key(|r| rank(r));
        let first = |col: &str| {
            rows.iter()
                .find_map(|r| r.get(col))
                .unwrap_or("")
                .to_string()
        };
        let status = rows
            .iter()
            .find_map(|r| port_state(r.get("admin").unwrap_or(""), r.get("oper").unwrap_or("")))
            .unwrap_or("")
            .to_string();
        let port = rows
            .first()
            .and_then(|r| r.get("name"))
            .unwrap_or("")
            .to_string();
        out.push((
            row(&[
                ("port", port),
                ("status", status),
                ("vlan", first("vlan")),
                ("duplex", first("duplex")),
                ("speed", first("speed")),
                ("description", first("descr")),
            ]),
            rows.iter().map(|r| source("interface", r)).collect(),
        ));
    }
    out
}

/// Whether an `interface` row is a port's switchport settings: it says
/// which VLANs the port trunks, its native VLAN, or its administrative
/// switchport mode.
fn is_switchport(r: &Row) -> bool {
    [
        "trunking_vlans",
        "native_vlan",
        "admin_mode",
        "allowed_vlans",
        "trunk_vlans",
    ]
    .iter()
    .any(|k| r.extra.contains_key(*k))
}

fn switchport(d: &DeviceIn) -> Built {
    let mut out: Built = Vec::new();
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    for r in d.rows("interface").iter().filter(|r| is_switchport(r)) {
        let Some(name) = r.get("name") else { continue };
        let allowed = ["trunking_vlans", "allowed_vlans", "trunk_vlans"]
            .iter()
            .map(|k| field(r, k))
            .find(|v| !v.is_empty())
            .unwrap_or_default();
        at.insert(canon_port(name), out.len());
        out.push((
            row(&[
                ("port", name.to_string()),
                ("mode", field(r, "mode")),
                ("access_vlan", field(r, "vlan")),
                ("native", field(r, "native_vlan")),
                ("allowed", allowed),
            ]),
            vec![source("interface", r)],
        ));
    }
    // Each trunk as the switch lists its trunks: it fills what the port's
    // settings left unsaid, and is the row where there were none.
    for r in d.rows("trunk") {
        let Some(name) = r.get("interface") else {
            continue;
        };
        let (native, allowed) = (field(r, "native_vlan"), field(r, "allowed_vlans"));
        match at.get(&canon_port(name)) {
            Some(&i) => {
                let (t, src) = &mut out[i];
                let mut used = false;
                for (k, v) in [("native", &native), ("allowed", &allowed)] {
                    if t.get(k).is_none_or(|x| x.is_empty()) && !v.is_empty() {
                        t.insert(k.to_string(), v.clone());
                        used = true;
                    }
                }
                if !t
                    .get("mode")
                    .is_some_and(|m| m.to_ascii_lowercase().contains("trunk"))
                {
                    t.insert("mode".into(), "trunk".into());
                    used = true;
                }
                if used {
                    src.push(source("trunk", r));
                }
            }
            None => {
                at.insert(canon_port(name), out.len());
                out.push((
                    row(&[
                        ("port", name.to_string()),
                        ("mode", "trunk".into()),
                        ("access_vlan", String::new()),
                        ("native", native),
                        ("allowed", allowed),
                    ]),
                    vec![source("trunk", r)],
                ));
            }
        }
    }
    out
}

/// Rows of one run table, one adapted row each, read by `fields` (the
/// analyses' field ← the run's column or kept key), where `keep` says so.
fn each(d: &DeviceIn, table: &str, keep: impl Fn(&Row) -> bool, fields: &[(&str, &str)]) -> Built {
    d.rows(table)
        .iter()
        .filter(|r| keep(r))
        .map(|r| {
            (
                fields
                    .iter()
                    .map(|(to, from)| (to.to_string(), field(r, from)))
                    .collect(),
                vec![source(table, r)],
            )
        })
        .collect()
}

fn is_ipv4(ip: &str) -> bool {
    ip.split('/')
        .next()
        .is_some_and(|a| a.trim().parse::<std::net::Ipv4Addr>().is_ok())
}

/// The default routing table: a row that names no VRF, or the default one.
fn default_vrf(r: &Row) -> bool {
    r.get("vrf").is_none_or(|v| {
        matches!(
            v.to_ascii_lowercase().as_str(),
            "default" | "global" | "main"
        )
    })
}

/// One device's tables in the analyses' names.
fn tables_of(d: &DeviceIn) -> BTreeMap<&'static str, Built> {
    let ifs = interfaces(d);
    let state_of: BTreeMap<String, String> = ifs
        .iter()
        .map(|(r, _)| (canon_port(&r["port"]), r["status"].clone()))
        .collect();
    let mut t: BTreeMap<&'static str, Built> = BTreeMap::new();
    t.insert("switchport", switchport(d));
    // What a bundle's members follow it in is compared once, on the bundle.
    t.insert("bundles", bundle_rows(d));
    t.insert(
        "vlans",
        each(
            d,
            "vlan",
            |r| r.get("vlan_id").is_some(),
            &[
                ("vlan", "vlan_id"),
                ("name", "name"),
                ("status", "state"),
                ("ports", "ports"),
            ],
        ),
    );
    t.insert(
        "neighbors",
        each(
            d,
            "neighbor",
            |r| r.get("rem_sysname").is_some(),
            &[
                ("local_port", "local_if"),
                ("remote", "rem_sysname"),
                ("remote_port", "rem_port_id"),
                ("address", "rem_mgmt_ip"),
                ("platform", "rem_platform"),
            ],
        ),
    );
    // The root as each switch sees it, one row per instance: a row of the
    // spanning tree that names no port.
    t.insert(
        "stp_root",
        each(
            d,
            "stp",
            |r| r.get("interface").is_none() && r.get("root_bridge").is_some(),
            &[
                ("vlan", "instance"),
                ("root_id", "root_bridge"),
                ("priority", "bridge_prio"),
                ("root_port", "root_port"),
                ("cost", "root_cost"),
            ],
        ),
    );
    t.insert(
        "fhrp",
        each(
            d,
            "fhrp",
            |_| true,
            &[
                ("interface", "interface"),
                ("group", "group"),
                ("state", "state"),
                ("vip", "vip"),
                ("active", "active"),
                ("standby", "standby"),
            ],
        ),
    );
    // ARP in the default table, as Diagnose reads it: the same address in
    // two VRFs is two hosts, not one answering from two MACs.
    t.insert(
        "arp",
        each(
            d,
            "arp",
            default_vrf,
            &[("ip", "ip"), ("mac", "mac"), ("interface", "interface")],
        ),
    );
    let mut ips = each(
        d,
        "ip_address",
        |r| {
            r.get("ip")
                .is_some_and(|ip| is_ipv4(ip) || ip.eq_ignore_ascii_case("unassigned"))
        },
        &[
            ("interface", "interface"),
            ("ip", "ip"),
            ("prefix_length", "prefixlen"),
        ],
    );
    for (r, _) in &mut ips {
        let status = state_of
            .get(&canon_port(&r["interface"]))
            .cloned()
            .unwrap_or_default();
        r.insert("status".into(), status);
    }
    t.insert("ip_interfaces", ips);
    t.insert(
        "ospf",
        each(
            d,
            "routing_neighbor",
            |r| {
                r.get("proto")
                    .is_some_and(|p| p.eq_ignore_ascii_case("ospf"))
            },
            &[
                ("neighbor", "neighbor_id"),
                ("state", "state"),
                ("interface", "local_if"),
                ("address", "neighbor_ip"),
            ],
        ),
    );
    t.insert(
        "vrf_rt",
        each(
            d,
            "vrf",
            |r| r.get("name").is_some(),
            &[
                ("vrf", "name"),
                ("import", "rt_import"),
                ("export", "rt_export"),
            ],
        ),
    );
    t.insert(
        "aps",
        each(
            d,
            "ap",
            |r| r.get("ap_name").is_some(),
            &[
                ("name", "ap_name"),
                ("state", "state"),
                ("ip", "ap_ip"),
                ("model", "model"),
            ],
        ),
    );
    t.insert("interfaces", ifs);
    t
}

/// A bundle's name as written beside its flags: `Po13(SU)` is `Po13`.
fn bare(name: &str) -> String {
    name.split('(').next().unwrap_or(name).trim().to_string()
}

/// Which ports each of a device's bundles is made of, a row a member, as
/// the analyses read it (`bundle`, `members`): from its bundles' member
/// lists, from a port's own parent, and from a switchport mode that says
/// `trunk (member of bundle Po13)`. Each with the run's row that says so.
fn bundle_rows(d: &DeviceIn) -> Built {
    let mut out: Built = Vec::new();
    let mut seen = BTreeSet::new();
    for r in d.rows("lag") {
        let Some(name) = r.get("name").map(bare).filter(|n| !n.is_empty()) else {
            continue;
        };
        for m in r.list("members") {
            let m = bare(&m);
            if !m.is_empty() && seen.insert(canon_port(&m)) {
                out.push((
                    row(&[("bundle", name.clone()), ("members", m)]),
                    vec![source("lag", r)],
                ));
            }
        }
    }
    for r in d.rows("interface") {
        let Some(port) = r.get("name") else { continue };
        let parent = r.get("lag_parent").map(bare).or_else(|| {
            let mode = r.get("mode")?;
            let at = mode.find("member of bundle ")?;
            Some(bare(
                mode[at + "member of bundle ".len()..].trim_end_matches(')'),
            ))
        });
        if let Some(p) = parent.filter(|p| !p.is_empty() && canon_port(p) != canon_port(port)) {
            if seen.insert(canon_port(port)) {
                out.push((
                    row(&[("bundle", p), ("members", port.to_string())]),
                    vec![source("interface", r)],
                ));
            }
        }
    }
    out
}

/// A device's bundle members, by port, to their bundle.
pub(crate) fn bundles(d: &DeviceIn) -> BTreeMap<String, String> {
    bundle_rows(d)
        .into_iter()
        .map(|(r, _)| (canon_port(&r["members"]), r["bundle"].clone()))
        .collect()
}

/// The run's rows, by device, read as Diagnose's analyses read a
/// diagnosis; and the run's links, between the devices by the names the
/// adapted tables use, with the bundles the links' members belong to.
pub fn adapt(devices: &[DeviceIn], links: &[TopoLink]) -> Adapted {
    let mut out = Adapted::default();
    let mut members: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for d in devices.iter().filter(|d| !d.tables.is_empty()) {
        let name = device_name(d);
        let mut tables = DeviceTables::new();
        let mut sources = BTreeMap::new();
        for (table, built) in tables_of(d) {
            if built.is_empty() {
                continue;
            }
            let (rows, srcs): (Vec<_>, Vec<_>) = built.into_iter().unzip();
            tables.insert(table.to_string(), rows);
            sources.insert(table.to_string(), srcs);
        }
        out.roles
            .insert(name.clone(), d.role.clone().unwrap_or_default());
        members.insert(name.clone(), bundles(d));
        out.now.insert(name.clone(), tables);
        out.sources.insert(name, sources);
    }
    // A link names its devices as the run's links do; held to the names
    // used here, case and domain aside.
    let named = |n: &str| {
        out.device(n)
            .map(str::to_string)
            .unwrap_or_else(|| n.to_string())
    };
    let mut given: Vec<TopoLink> = links
        .iter()
        .map(|l| TopoLink {
            a: named(&l.a),
            a_port: l.a_port.clone(),
            b: named(&l.b),
            b_port: l.b_port.clone(),
        })
        .collect();
    // The cables the devices' own neighbour tables show, so a bundle is
    // found where the run's links leave a member out.
    let mut cables: Vec<TopoLink> = given.clone();
    for (dev, t) in &out.now {
        for n in t.get("neighbors").map(Vec::as_slice).unwrap_or(&[]) {
            let remote = n.get("remote").map(String::as_str).unwrap_or("");
            let base = remote.split(['.', '(']).next().unwrap_or("");
            if let Some(peer) = out.device(remote).or_else(|| out.device(base)) {
                cables.push(TopoLink {
                    a: dev.clone(),
                    a_port: n.get("local_port").cloned().unwrap_or_default(),
                    b: peer.to_string(),
                    b_port: n.get("remote_port").cloned().unwrap_or_default(),
                });
            }
        }
    }
    let mut seen: BTreeSet<[(String, String); 2]> = given.iter().map(link_key).collect();
    for c in &cables {
        let bundle = |dev: &str, port: &str| {
            members
                .get(dev)
                .and_then(|m| m.get(&canon_port(port)))
                .cloned()
        };
        if let (Some(a), Some(b)) = (bundle(&c.a, &c.a_port), bundle(&c.b, &c.b_port)) {
            let l = TopoLink {
                a: c.a.clone(),
                a_port: a,
                b: c.b.clone(),
                b_port: b,
            };
            if seen.insert(link_key(&l)) {
                given.push(l);
            }
        }
    }
    out.links = given;
    out
}

fn link_key(l: &TopoLink) -> [(String, String); 2] {
    let mut k = [
        (l.a.to_lowercase(), canon_port(&l.a_port)),
        (l.b.to_lowercase(), canon_port(&l.b_port)),
    ];
    k.sort();
    k
}

/// What became of one analysis over the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    /// It compared what the run holds and found something.
    Found { findings: usize },
    /// It compared what the run holds and found nothing: the analysis's
    /// own words for that.
    Passed { says: String },
    /// The run holds what it reads, but nothing of it was the analysis's
    /// to compare (no trunk with both ends collected, no gateway group).
    NothingToCompare,
    /// The run does not hold what it reads; why, in a sentence.
    NotAvailable { reason: String },
}

/// One analysis over the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub id: String,
    pub title: String,
    #[serde(flatten)]
    pub state: State,
    /// Devices the run holds no row of a table this analysis reads for,
    /// and which: the analysis judged the rest. The run's command log says
    /// whether such a table was not collected there or came back empty.
    pub without: BTreeMap<String, Vec<String>>,
}

/// Every analysis across devices over one run.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysed {
    /// Diagnose's findings, as its analyses word them, of the analyses
    /// available over the run.
    pub findings: Vec<Finding>,
    /// Each analysis that reads tables, in the order `analyses.yaml` lists them.
    pub outcomes: Vec<Outcome>,
}

impl Analysed {
    pub fn outcome(&self, id: &str) -> Option<&Outcome> {
        self.outcomes.iter().find(|o| o.id == id)
    }
}

/// The word a message uses for an analyses table.
fn word(table: &str) -> String {
    TABLE_MAP
        .iter()
        .find(|(t, _, _)| *t == table)
        .map(|(_, _, w)| w.to_string())
        .unwrap_or_else(|| table.to_string())
}

/// Why `spec` cannot be run over this run, if it cannot; otherwise the
/// devices it judges without one of its tables.
fn availability(
    spec: &AnalysisSpec,
    now: &Adapted,
    before: Option<&Adapted>,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    if DIAGRAM.contains(&spec.id.as_str()) {
        return Err("not available over this run: it compares the project's diagram with what the devices say, and a collection run's links are what the devices said".into());
    }
    if NEEDS_PREVIOUS.contains(&spec.id.as_str()) && before.is_none() {
        return Err(
            "not available over this run: it compares with the run before, and none was given"
                .into(),
        );
    }
    let mut missing: Vec<String> = Vec::new();
    let mut kept_nowhere: Vec<String> = Vec::new();
    for t in &spec.needs {
        if let Some((_, what)) = NOT_KEPT.iter().find(|(n, _)| n == t) {
            kept_nowhere.push(what.to_string());
        } else if !TABLE_MAP.iter().any(|(n, _, _)| n == t) {
            kept_nowhere.push(t.clone());
        } else if now.holding(t).is_empty() {
            missing.push(word(t));
        }
    }
    let mut why: Vec<String> = Vec::new();
    if !missing.is_empty() {
        why.push(format!("{} not collected", missing.join(" and ")));
    }
    if !kept_nowhere.is_empty() {
        why.push(format!(
            "a collection keeps no {}",
            kept_nowhere.join(" and no ")
        ));
    }
    if !why.is_empty() {
        return Err(format!("not available over this run: {}", why.join("; ")));
    }
    let mut without: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (dev, tables) in &now.now {
        for t in &spec.needs {
            if tables.get(t).is_none_or(Vec::is_empty) {
                without.entry(dev.clone()).or_default().push(word(t));
            }
        }
    }
    Ok(without)
}

/// Diagnose's analyses across devices over `now`, and over `before` where
/// one compares with the run before: each analysis's findings, or that it
/// passed, had nothing to compare, or is not available over this run.
pub fn analyse(specs: &Analyses, now: &Adapted, before: Option<&Adapted>) -> Analysed {
    let sources = now.cited_sources();
    let earlier = before
        .filter(|b| !b.run.is_empty())
        .map(|b| (b.run.as_str(), b.cited_sources()));
    let input = Input {
        now: &now.now,
        before: before.map(|b| &b.now),
        links: &now.links,
        roles: &now.roles,
        sources: &sources,
        before_sources: earlier.as_ref().map(|(id, s)| (*id, s)),
    };
    let (findings, ran) = corelens_diagnose::analyses::run(specs, &input);
    let mut out = Analysed::default();
    for spec in specs.analyses.iter().filter(|a| !a.needs.is_empty()) {
        let (state, without) = match availability(spec, now, before) {
            Err(reason) => (State::NotAvailable { reason }, BTreeMap::new()),
            Ok(without) => {
                let found: Vec<&Finding> = findings.iter().filter(|f| f.check == spec.id).collect();
                let state = if !found.is_empty() {
                    State::Found {
                        findings: found.len(),
                    }
                } else if ran.contains(&spec.id) {
                    State::Passed {
                        says: spec.passed.clone(),
                    }
                } else {
                    State::NothingToCompare
                };
                out.findings.extend(found.into_iter().cloned());
                (state, without)
            }
        };
        out.outcomes.push(Outcome {
            id: spec.id.clone(),
            title: spec.title.clone(),
            state,
            without,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_s_state_in_the_analyses_words() {
        assert_eq!(port_state("connected", ""), Some("up"));
        assert_eq!(port_state("notconnect", ""), Some("down"));
        assert_eq!(port_state("disabled", ""), Some("admin-down"));
        assert_eq!(port_state("", "err-disabled"), Some("err-disabled"));
        assert_eq!(
            port_state("administratively down", "down"),
            Some("admin-down")
        );
        assert_eq!(port_state("up", "down"), Some("down"));
        assert_eq!(port_state("up", "up"), Some("up"));
        assert_eq!(port_state("down", "down"), Some("down"));
        // Enabled says nothing of the link.
        assert_eq!(port_state("up", ""), None);
        assert_eq!(port_state("", ""), None);
    }

    #[test]
    fn a_bundle_s_flags_are_not_its_name() {
        assert_eq!(bare("Po13(SU)"), "Po13");
        assert_eq!(bare("Twe1/0/5(P)"), "Twe1/0/5");
    }

    #[test]
    fn every_table_an_analysis_reads_is_mapped_or_said_to_be_kept_nowhere() {
        let lib = corelens_diagnose::Library::embedded();
        for a in &lib.analyses.analyses {
            for t in &a.needs {
                let mapped = TABLE_MAP.iter().any(|(n, _, _)| n == t);
                let not_kept = NOT_KEPT.iter().any(|(n, _)| n == t);
                assert!(
                    mapped != not_kept,
                    "{}: {t} must be in exactly one of TABLE_MAP and NOT_KEPT",
                    a.id
                );
            }
        }
        for id in NEEDS_PREVIOUS.iter().chain(DIAGRAM) {
            assert!(
                lib.analyses.get(id).is_some_and(|a| !a.needs.is_empty()),
                "{id} is no analysis across devices"
            );
        }
    }
}
