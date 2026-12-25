//! As-built data from a collection run.
//!
//! What a run found, laid out the way a network is documented once the
//! work is done: the inventory with HA and stack membership; the
//! addressing, with the subnets it makes and where it conflicts, the VRFs
//! and gateway redundancy; and for each device a summary of its
//! configuration — routing processes and neighbours, VLANs and trunks,
//! and how many access-list, NAT and firewall-policy rules it holds.
//!
//! Every row names the facts it rests on by their cites, and a table that
//! holds nothing for a device says why by its coverage: found nothing,
//! failed, not asked and why, or not collected on that platform. Nothing
//! here asks a device, and the document is whole with the assistant off.
//!
//! A summary may be added, written by a model ([`summarise`]) through the
//! one door model calls outside the chat go through
//! ([`crate::ai::grounded::complete`]): the model is given the rows' facts
//! by their evidence handles, and keeps only sentences that cite them and
//! name nothing they do not hold. Wherever it is printed it is labelled
//! with the model that wrote it and that it is to be read before sending.
//!
//! Secrets: every value a device supplied is cleaned of the secrets known
//! by their keyword while it is still a value of its own, since once it
//! stands inside a table line its keyword is no longer at the start of a
//! line, where those rules look. Each part is then gated on its own
//! (`redact::gate_sections`): one that still looks as if it holds a
//! secret is withheld whole and says so, and the other parts are kept.
//! The written report is gated whole as well.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::ai::grounded::{self, Sentence};
use crate::cite::{self, AtKind, Cite, Coverage};
use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::mcp::redact::{self, Secrets};

/// Which part of the document a part belongs to.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Group {
    Inventory,
    Addressing,
    Configuration,
    Citations,
}

/// One line of a part, and the facts it rests on.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub cells: Vec<String>,
    /// Never empty: a row no fact stands behind is not written.
    pub cites: Vec<Cite>,
}

/// A table that holds nothing for a device, and why.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub device: String,
    pub table: String,
    pub coverage: Coverage,
}

/// One table of the document, made safe on its own.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub key: String,
    pub group: Group,
    pub title: String,
    /// The device a per-device part is about.
    pub device: Option<String>,
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    pub gaps: Vec<Gap>,
    /// The part held something that looks like a secret after cleaning,
    /// so its rows and gaps are left out.
    pub withheld: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunInfo {
    pub id: String,
    /// `live` or `import`.
    pub source: String,
    pub seed: String,
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
    pub status: String,
    pub at_kind: AtKind,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    /// The run's devices, and of them those it reached.
    pub devices: usize,
    pub reached: usize,
    pub addresses: usize,
    pub subnets: usize,
    pub conflicts: usize,
    pub gaps: usize,
    pub withheld: usize,
}

/// A run's as-built, every part made safe.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AsBuilt {
    pub run: RunInfo,
    pub parts: Vec<Part>,
    pub totals: Totals,
}

/// The tables the document reads.
const READS: &[&str] = &[
    "device",
    "ha_pair",
    "ip_address",
    "interface",
    "vrf",
    "fhrp",
    "routing_neighbor",
    "route",
    "vlan",
    "trunk",
    "acl",
    "nat_rule",
    "fw_policy",
];

/// The tables a device's configuration summary rests on, in its order.
const CONFIG_TABLES: &[&str] = &[
    "routing_neighbor",
    "route",
    "vlan",
    "trunk",
    "acl",
    "nat_rule",
    "fw_policy",
];

/// What a table is called in the document.
pub fn table_label(table: &str) -> &str {
    match table {
        "device" => "inventory",
        "ha_pair" => "HA and stack membership",
        "ip_address" => "addresses",
        "vrf" => "VRFs",
        "fhrp" => "gateway redundancy",
        "routing_neighbor" => "routing neighbours",
        "route" => "routes",
        "vlan" => "VLANs",
        "trunk" => "trunks",
        "acl" => "access lists",
        "nat_rule" => "NAT rules",
        "fw_policy" => "firewall policies",
        other => other,
    }
}

/// A value as a device gave it, fit for one cell: the secrets its keyword
/// announces removed while it is still a value of its own, then on one line.
fn cell_text(text: &str) -> String {
    let clean = corelens_collect::scrub::scrub(text);
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn val(row: &Value, col: &str) -> String {
    row.get(col)
        .and_then(Value::as_str)
        .map(cell_text)
        .unwrap_or_default()
}

struct Dev {
    id: String,
    label: String,
    os: Option<String>,
    role: Option<String>,
    reached: bool,
}

/// One thing a table holds for a device, as the commands that state it
/// gave it: several commands feed most tables, so one route, VLAN or
/// neighbour can arrive in the rows of more than one, and each is one fact.
/// Each column holds the first value any of its rows gave, cleaned.
struct Fact<'r> {
    cols: BTreeMap<String, String>,
    /// The rows that gave a value the fact holds: what it rests on.
    rows: Vec<&'r Value>,
}

impl Fact<'_> {
    fn get(&self, col: &str) -> String {
        self.cols.get(col).cloned().unwrap_or_default()
    }
}

/// A row's columns as a device gave them: not the reader's own fields.
fn columns(row: &Value) -> impl Iterator<Item = (&String, &str)> {
    row.as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !k.starts_with('_'))
        .filter_map(|(k, v)| v.as_str().filter(|v| !v.trim().is_empty()).map(|v| (k, v)))
}

/// What names one fact of `table` among a device's rows, or `None` for a
/// row that does not state one: a route without a prefix (a summary
/// line), a VLAN without an id (a switchport's settings), a routing
/// neighbour named by neither address nor router id.
fn fact_key(table: &str, row: &Value) -> Option<String> {
    let v = |c: &str| {
        row.get(c)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string()
    };
    let all = || {
        let cols: Vec<String> = columns(row)
            .map(|(k, v)| format!("{k}={}", v.trim()))
            .collect();
        (!cols.is_empty()).then(|| cols.join("\u{1f}"))
    };
    let required = |c: &str| Some(v(c)).filter(|x| !x.is_empty());
    match table {
        // A device is one device, however many commands describe it.
        "device" => Some(String::new()),
        "route" => required("prefix").map(|p| format!("{}|{p}|{}", vrf_name(&v("vrf")), v("mask"))),
        "vlan" => required("vlan_id"),
        "vrf" => required("name"),
        "trunk" => required("interface").map(|i| corelens_topology::ifname::key(&i)),
        "routing_neighbor" => required("neighbor_ip")
            .or_else(|| required("neighbor_id"))
            .map(|who| {
                format!(
                    "{}|{}|{who}",
                    vrf_name(&v("vrf")),
                    v("proto").to_ascii_lowercase()
                )
            }),
        "fhrp" if !v("group").is_empty() || !v("interface").is_empty() => Some(format!(
            "{}|{}|{}",
            v("proto").to_ascii_lowercase(),
            v("group"),
            corelens_topology::ifname::key(&v("interface"))
        )),
        "ha_pair" if !v("member").is_empty() => Some(format!("{}|{}", v("kind"), v("member"))),
        "acl" if !v("seq").is_empty() => Some(format!("{}|{}", v("name"), v("seq"))),
        _ => all(),
    }
}

/// `rows` as facts, in the order each was first stated.
fn facts<'r>(table: &str, rows: &[&'r Value]) -> Vec<Fact<'r>> {
    let mut order: Vec<String> = Vec::new();
    let mut by_key: BTreeMap<String, Fact<'r>> = BTreeMap::new();
    for r in rows {
        let Some(key) = fact_key(table, r) else {
            continue;
        };
        let fact = by_key.entry(key.clone()).or_insert_with(|| {
            order.push(key);
            Fact {
                cols: BTreeMap::new(),
                rows: Vec::new(),
            }
        });
        let mut gave = false;
        for (k, raw) in columns(r) {
            if !fact.cols.contains_key(k) {
                let clean = cell_text(raw);
                if !clean.is_empty() {
                    fact.cols.insert(k.clone(), clean);
                    gave = true;
                }
            }
        }
        if gave || fact.rows.is_empty() {
            fact.rows.push(r);
        }
    }
    order
        .into_iter()
        .filter_map(|k| by_key.remove(&k))
        .collect()
}

struct Ctx<'a> {
    run: &'a cdb::RunSummary,
    catalogs: &'a [corelens_catalog::Catalog],
    devices: Vec<Dev>,
    /// Each table's rows by device, in the order they were written.
    tables: BTreeMap<&'static str, BTreeMap<String, Vec<Value>>>,
    /// Each device's command log lines and its record, read once.
    log: BTreeMap<String, Vec<cdb::LogEntry>>,
    records: BTreeMap<String, cdb::DeviceSummary>,
}

impl Ctx<'_> {
    fn rows(&self, table: &str, device: &str) -> Vec<&Value> {
        self.tables
            .get(table)
            .and_then(|t| t.get(device))
            .map(|rows| rows.iter().collect())
            .unwrap_or_default()
    }

    fn facts(&self, table: &str, device: &str) -> Vec<Fact<'_>> {
        facts(table, &self.rows(table, device))
    }

    fn cite(&self, table: &str, row: &Value) -> Option<Cite> {
        cite::row_cite(
            &self.run.id,
            &self.run.source,
            self.run.started_ms,
            table,
            row,
        )
    }

    fn cites<'r>(&self, table: &str, rows: impl IntoIterator<Item = &'r Value>) -> Vec<Cite> {
        let mut seen = BTreeSet::new();
        rows.into_iter()
            .filter_map(|r| self.cite(table, r))
            .filter(|c| seen.insert(c.handle.clone()))
            .collect()
    }

    /// One cite per command log line among `rows`: what a count rests on.
    fn per_command<'r>(&self, table: &str, rows: impl IntoIterator<Item = &'r Value>) -> Vec<Cite> {
        let mut seen = BTreeSet::new();
        rows.into_iter()
            .filter(|r| seen.insert(r.get("_seq").and_then(Value::as_i64).unwrap_or(0)))
            .filter_map(|r| self.cite(table, r))
            .collect()
    }

    /// Why `table` shows nothing for `dev` when `held` of its facts are
    /// shown; `None` when some are.
    fn gap(&self, dev: &Dev, table: &str, held: usize) -> Result<Option<Gap>, String> {
        let log = self.log.get(&dev.id).map(Vec::as_slice).unwrap_or_default();
        Ok(
            match cite::coverage_of(
                &self.run.source,
                self.run.started_ms,
                held as i64,
                log,
                self.records.get(&dev.id),
                table,
                self.catalogs,
            )? {
                Coverage::Collected { .. } => None,
                coverage => Some(Gap {
                    device: dev.label.clone(),
                    table: table.to_string(),
                    coverage,
                }),
            },
        )
    }

    fn label_of(&self, device: &str) -> String {
        self.devices
            .iter()
            .find(|d| d.id == device)
            .map(|d| d.label.clone())
            .unwrap_or_else(|| device.to_string())
    }
}

fn part(
    key: String,
    group: Group,
    title: String,
    device: Option<String>,
    columns: &[&str],
) -> Part {
    Part {
        key,
        group,
        title,
        device,
        columns: columns.iter().map(|c| (*c).to_string()).collect(),
        rows: Vec::new(),
        gaps: Vec::new(),
        withheld: false,
    }
}

/// Adds a row where at least one fact stands behind it.
fn push(p: &mut Part, cells: Vec<String>, cites: Vec<Cite>) {
    if !cites.is_empty() {
        p.rows.push(Row { cells, cites });
    }
}

fn vrf_name(v: &str) -> String {
    match v.trim() {
        "" => "default".into(),
        v if v.eq_ignore_ascii_case("global") || v.eq_ignore_ascii_case("default") => {
            "default".into()
        }
        v => v.to_string(),
    }
}

/// An address and its prefix length, from the address (with `/len` or
/// not) and the prefix length or mask beside it.
fn address_of(ip: &str, prefixlen: &str) -> Option<(IpAddr, u8)> {
    let (addr, inline) = match ip.trim().split_once('/') {
        Some((a, l)) => (a.trim(), Some(l.trim())),
        None => (ip.trim(), None),
    };
    let addr: IpAddr = addr.parse().ok()?;
    let len_text = inline
        .filter(|l| !l.is_empty())
        .unwrap_or(prefixlen.trim())
        .trim_start_matches('/');
    let len = match len_text.parse::<u8>() {
        Ok(l) => l,
        Err(_) => {
            let mask: std::net::Ipv4Addr = len_text.parse().ok()?;
            let bits = u32::from(mask);
            if bits.leading_ones() + bits.trailing_zeros() != 32 {
                return None;
            }
            bits.leading_ones() as u8
        }
    };
    let max = if addr.is_ipv4() { 32 } else { 128 };
    (len <= max).then_some((addr, len))
}

fn network(addr: IpAddr, len: u8) -> IpAddr {
    match addr {
        IpAddr::V4(a) => {
            let mask = if len == 0 {
                0
            } else {
                u32::MAX << (32 - u32::from(len))
            };
            IpAddr::V4((u32::from(a) & mask).into())
        }
        IpAddr::V6(a) => {
            let mask = if len == 0 {
                0
            } else {
                u128::MAX << (128 - u32::from(len))
            };
            IpAddr::V6((u128::from(a) & mask).into())
        }
    }
}

fn is_virtual(kind: &str) -> bool {
    let k = kind.to_ascii_lowercase();
    ["virtual", "vip", "anycast", "hsrp", "vrrp", "glbp"]
        .iter()
        .any(|w| k.contains(w))
}

fn is_link_local(addr: IpAddr) -> bool {
    match addr {
        IpAddr::V4(a) => a.is_link_local(),
        IpAddr::V6(a) => (a.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// A network in a VRF: the VRF, the network address and its length.
type Net = (String, IpAddr, u8);

/// One address a device holds, read from its rows.
struct Held {
    device: String,
    label: String,
    interface: String,
    vrf: String,
    addr: IpAddr,
    /// `None` where no row gave a length and no connected route over the
    /// address says it (IOS's brief table carries no mask).
    len: Option<u8>,
    kind: String,
    cites: Vec<Cite>,
}

fn inventory(c: &Ctx) -> Result<Vec<Part>, String> {
    let mut inv = part(
        "inventory".into(),
        Group::Inventory,
        "Inventory".into(),
        None,
        &[
            "Device",
            "Hostname",
            "Vendor",
            "Model",
            "Serial",
            "OS version",
            "Management IP",
            "Role",
            "Platform",
        ],
    );
    let mut ha = part(
        "membership".into(),
        Group::Inventory,
        "HA and stack membership".into(),
        None,
        &[
            "Device",
            "Kind",
            "Member",
            "Role",
            "Model",
            "Serial",
            "Peer link",
        ],
    );
    for d in &c.devices {
        let facts = c.facts("device", &d.id);
        for f in &facts {
            let cells = vec![
                d.label.clone(),
                f.get("hostname"),
                f.get("vendor"),
                f.get("model"),
                f.get("serial"),
                f.get("os_version"),
                f.get("mgmt_ip"),
                d.role.as_deref().map(cell_text).unwrap_or_default(),
                d.os.as_deref().map(cell_text).unwrap_or_default(),
            ];
            push(&mut inv, cells, c.cites("device", f.rows.iter().copied()));
        }
        inv.gaps.extend(c.gap(d, "device", facts.len())?);
        let members = c.facts("ha_pair", &d.id);
        for f in &members {
            let cells = vec![
                d.label.clone(),
                f.get("kind"),
                f.get("member"),
                f.get("role"),
                f.get("model"),
                f.get("serial"),
                f.get("peer_link"),
            ];
            push(&mut ha, cells, c.cites("ha_pair", f.rows.iter().copied()));
        }
        ha.gaps.extend(c.gap(d, "ha_pair", members.len())?);
    }
    Ok(vec![inv, ha])
}

fn is_connected(proto: &str) -> bool {
    let p = proto.trim().to_ascii_lowercase();
    p == "c"
        || p == "connected"
        || p == "direct"
        || p == "attached"
        || p.starts_with("connected")
        || p.starts_with("direct")
}

/// The prefix length of `addr` in `vrf` as the device's connected route
/// over it says, and the route's rows, where a row of its own gave none.
fn connected_len<'r>(
    routes: &'r [Fact<'r>],
    vrf: &str,
    addr: IpAddr,
) -> Option<(u8, &'r [&'r Value])> {
    routes
        .iter()
        .filter(|r| is_connected(&r.get("proto")) && vrf_name(&r.get("vrf")) == vrf)
        .filter_map(|r| {
            let (net, len) = address_of(&r.get("prefix"), &r.get("mask"))?;
            let max = if net.is_ipv4() { 32 } else { 128 };
            (len < max
                && net.is_ipv4() == addr.is_ipv4()
                && network(net, len) == network(addr, len))
            .then_some((len, r.rows.as_slice()))
        })
        .max_by_key(|(len, _)| *len)
}

/// The addresses in one `ip` value: a reader gives several in one cell
/// (IOS's IPv6 brief table) and writes an unassigned interface as a word.
fn addresses_in(ip: &str, prefixlen: &str) -> Vec<(IpAddr, Option<u8>)> {
    ip.split(',')
        .filter_map(|one| {
            let one = one.trim();
            let bare = one.split_once('/').map_or(one, |(a, _)| a).trim();
            let addr: IpAddr = bare.parse().ok()?;
            Some((addr, address_of(one, prefixlen).map(|(_, len)| len)))
        })
        .collect()
}

/// One address on one interface of a device, and the rows that gave it.
struct OnInterface<'r> {
    iface: String,
    vrf: String,
    addr: IpAddr,
    len: Option<u8>,
    kind: String,
    rows: Vec<&'r Value>,
}

fn addressing(c: &Ctx, totals: &mut Totals) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut held: Vec<Held> = Vec::new();
    for d in &c.devices {
        let mut p = part(
            format!("addresses:{}", d.id),
            Group::Addressing,
            format!("Addresses: {}", d.label),
            Some(d.label.clone()),
            &["Interface", "Address", "VRF", "Kind", "Description"],
        );
        let interfaces = c.rows("interface", &d.id);
        let routes = c.facts("route", &d.id);
        // One address on one interface, however many commands gave it.
        let mut mine: Vec<OnInterface> = Vec::new();
        for r in c.rows("ip_address", &d.id) {
            let iface = val(r, "interface");
            let vrf = vrf_name(&val(r, "vrf"));
            for (addr, len) in addresses_in(&val(r, "ip"), &val(r, "prefixlen")) {
                let key = corelens_topology::ifname::key(&iface);
                match mine.iter_mut().find(|m| {
                    m.addr == addr
                        && m.vrf == vrf
                        && corelens_topology::ifname::key(&m.iface) == key
                }) {
                    Some(m) => {
                        if m.len.is_none() {
                            m.len = len;
                        }
                        if m.kind.is_empty() {
                            m.kind = val(r, "kind");
                        }
                        m.rows.push(r);
                    }
                    None => mine.push(OnInterface {
                        iface: iface.clone(),
                        vrf: vrf.clone(),
                        addr,
                        len,
                        kind: val(r, "kind"),
                        rows: vec![r],
                    }),
                }
            }
        }
        for OnInterface {
            iface,
            vrf,
            addr,
            len,
            kind,
            rows,
        } in mine
        {
            let key = corelens_topology::ifname::key(&iface);
            // The first row of this interface that carries a description.
            let described = interfaces.iter().find(|i| {
                i.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| corelens_topology::ifname::key(n) == key)
                    && !val(i, "descr").is_empty()
            });
            let mut cites = c.cites("ip_address", rows.iter().copied());
            let len = match len {
                Some(l) => Some(l),
                None => connected_len(&routes, &vrf, addr).map(|(l, on)| {
                    cites.extend(c.cites("route", on.iter().copied()));
                    l
                }),
            };
            let address = len.map_or_else(|| addr.to_string(), |l| format!("{addr}/{l}"));
            let mut row_cites = cites.clone();
            row_cites.extend(described.and_then(|i| c.cite("interface", i)));
            let cells = vec![
                iface.clone(),
                address,
                vrf.clone(),
                kind.clone(),
                described.map(|i| val(i, "descr")).unwrap_or_default(),
            ];
            push(&mut p, cells, row_cites);
            totals.addresses += 1;
            held.push(Held {
                device: d.id.clone(),
                label: d.label.clone(),
                interface: iface,
                vrf,
                addr,
                len,
                kind,
                cites,
            });
        }
        p.gaps.extend(c.gap(d, "ip_address", p.rows.len())?);
        parts.push(p);
    }

    // Subnets: the networks the addresses make, per VRF.
    let mut subnets = part(
        "subnets".into(),
        Group::Addressing,
        "Subnets".into(),
        None,
        &["Subnet", "VRF", "Members"],
    );
    let mut by_net: BTreeMap<Net, Vec<&Held>> = BTreeMap::new();
    let mut unknown: BTreeMap<String, Vec<&Held>> = BTreeMap::new();
    for h in &held {
        match h.len {
            Some(len) => by_net
                .entry((h.vrf.clone(), network(h.addr, len), len))
                .or_default()
                .push(h),
            None => unknown.entry(h.vrf.clone()).or_default().push(h),
        }
    }
    for ((vrf, net, len), members) in &by_net {
        let names: Vec<String> = members
            .iter()
            .map(|m| format!("{} {} {}", m.label, m.interface, m.addr))
            .collect();
        push(
            &mut subnets,
            vec![format!("{net}/{len}"), vrf.clone(), names.join("; ")],
            members.iter().flat_map(|m| m.cites.clone()).collect(),
        );
    }
    totals.subnets = subnets.rows.len();
    // An address whose length no row gave and no connected route says
    // makes no subnet that can be named; it is listed as such.
    for (vrf, members) in &unknown {
        let names: Vec<String> = members
            .iter()
            .map(|m| format!("{} {} {}", m.label, m.interface, m.addr))
            .collect();
        push(
            &mut subnets,
            vec![
                "prefix length not collected".into(),
                vrf.clone(),
                names.join("; "),
            ],
            members.iter().flat_map(|m| m.cites.clone()).collect(),
        );
    }

    // Conflicts: one address on two interfaces, and one network written
    // with two prefix lengths.
    let mut conflicts = part(
        "conflicts".into(),
        Group::Addressing,
        "Address conflicts".into(),
        None,
        &["Address", "VRF", "Where", "Problem"],
    );
    let mut by_addr: BTreeMap<(String, IpAddr), Vec<&Held>> = BTreeMap::new();
    for h in held
        .iter()
        .filter(|h| !is_virtual(&h.kind) && !is_link_local(h.addr))
    {
        by_addr.entry((h.vrf.clone(), h.addr)).or_default().push(h);
    }
    for ((vrf, addr), on) in &by_addr {
        // A place is a device and an interface: two devices that report
        // one hostname are still two places.
        let places: BTreeSet<(String, String)> = on
            .iter()
            .map(|h| {
                (
                    h.device.clone(),
                    corelens_topology::ifname::key(&h.interface),
                )
            })
            .collect();
        if places.len() < 2 {
            continue;
        }
        let names: Vec<String> = on
            .iter()
            .map(|h| format!("{} {}", h.label, h.interface))
            .collect();
        push(
            &mut conflicts,
            vec![
                addr.to_string(),
                vrf.clone(),
                names.join("; "),
                format!("the same address on {} interfaces", places.len()),
            ],
            on.iter().flat_map(|h| h.cites.clone()).collect(),
        );
    }
    let nets: Vec<(&Net, &Vec<&Held>)> = by_net
        .iter()
        .filter(|((_, a, l), _)| *l < if a.is_ipv4() { 32 } else { 128 })
        .collect();
    for (i, ((vrf, net, len), members)) in nets.iter().enumerate() {
        for ((vrf2, net2, len2), members2) in &nets[i + 1..] {
            if vrf != vrf2 || len == len2 || net.is_ipv4() != net2.is_ipv4() {
                continue;
            }
            let shorter = (*len).min(*len2);
            if network(*net, shorter) != network(*net2, shorter) {
                continue;
            }
            let all: Vec<&&Held> = members.iter().chain(members2.iter()).collect();
            let names: Vec<String> = all
                .iter()
                .map(|h| {
                    format!(
                        "{} {} {}/{}",
                        h.label,
                        h.interface,
                        h.addr,
                        h.len.unwrap_or_default()
                    )
                })
                .collect();
            push(
                &mut conflicts,
                vec![
                    format!("{}/{shorter}", network(*net, shorter)),
                    vrf.clone(),
                    names.join("; "),
                    format!("one network with prefix lengths /{len} and /{len2}"),
                ],
                all.iter().flat_map(|h| h.cites.clone()).collect(),
            );
        }
    }
    totals.conflicts = conflicts.rows.len();

    let mut vrfs = part(
        "vrfs".into(),
        Group::Addressing,
        "VRFs".into(),
        None,
        &["Device", "VRF", "RD", "Import", "Export", "Interfaces"],
    );
    let mut fhrp = part(
        "fhrp".into(),
        Group::Addressing,
        "Gateway redundancy".into(),
        None,
        &[
            "Device",
            "Protocol",
            "Group",
            "Interface",
            "Virtual IP",
            "Priority",
            "State",
            "Peer",
        ],
    );
    for d in &c.devices {
        let found = c.facts("vrf", &d.id);
        for f in &found {
            push(
                &mut vrfs,
                vec![
                    d.label.clone(),
                    f.get("name"),
                    f.get("rd"),
                    f.get("rt_import"),
                    f.get("rt_export"),
                    f.get("interfaces"),
                ],
                c.cites("vrf", f.rows.iter().copied()),
            );
        }
        vrfs.gaps.extend(c.gap(d, "vrf", found.len())?);
        let groups = c.facts("fhrp", &d.id);
        for f in &groups {
            push(
                &mut fhrp,
                vec![
                    d.label.clone(),
                    f.get("proto"),
                    f.get("group"),
                    f.get("interface"),
                    f.get("vip"),
                    f.get("prio"),
                    f.get("state"),
                    f.get("peer_ip"),
                ],
                c.cites("fhrp", f.rows.iter().copied()),
            );
        }
        fhrp.gaps.extend(c.gap(d, "fhrp", groups.len())?);
    }
    parts.extend([subnets, conflicts, vrfs, fhrp]);
    Ok(parts)
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a routing neighbour's `area_or_as` is for its protocol: an OSPF
/// area, a BGP peer's AS, an EIGRP AS; for another protocol it is not
/// shown.
fn area_or_as_label(proto: &str) -> Option<&'static str> {
    match proto.to_ascii_lowercase().as_str() {
        "ospf" | "ospfv3" | "ospf3" => Some("area"),
        "bgp" | "ibgp" | "ebgp" => Some("peer AS"),
        "eigrp" => Some("AS"),
        _ => None,
    }
}

fn configuration(c: &Ctx) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    for d in &c.devices {
        let mut p = part(
            format!("configuration:{}", d.id),
            Group::Configuration,
            format!("Configuration: {}", d.label),
            Some(d.label.clone()),
            &["Item", "Detail"],
        );
        let mut held: BTreeMap<&str, usize> = BTreeMap::new();
        // A device is not its own neighbour: a row that names one of its
        // own addresses (an OSPF interface table) states no adjacency.
        let own: BTreeSet<IpAddr> = c
            .rows("ip_address", &d.id)
            .iter()
            .flat_map(|r| addresses_in(&val(r, "ip"), ""))
            .map(|(a, _)| a)
            .collect();
        let neighbours: Vec<Fact> = c
            .facts("routing_neighbor", &d.id)
            .into_iter()
            .filter(|f| {
                f.get("neighbor_ip")
                    .parse::<IpAddr>()
                    .map_or(true, |ip| !own.contains(&ip))
            })
            .collect();
        held.insert("routing_neighbor", neighbours.len());
        // Per protocol and VRF: the areas or ASes named, and the neighbours.
        type Areas<'f, 'r> = (BTreeSet<String>, Vec<&'f Fact<'r>>);
        let mut protocols: BTreeMap<(String, String), Areas> = BTreeMap::new();
        for f in &neighbours {
            let e = protocols
                .entry((f.get("proto"), vrf_name(&f.get("vrf"))))
                .or_default();
            let area = f.get("area_or_as");
            if !area.is_empty() {
                e.0.insert(area);
            }
            e.1.push(f);
        }
        for ((proto, vrf), (areas, facts)) in &protocols {
            let named = match area_or_as_label(proto) {
                Some(label) if !areas.is_empty() => format!(
                    " ({label} {})",
                    areas.iter().cloned().collect::<Vec<_>>().join(", ")
                ),
                _ => String::new(),
            };
            push(
                &mut p,
                vec![
                    "Routing protocol".into(),
                    format!(
                        "{proto} in VRF {vrf}: {}{named}",
                        plural(facts.len(), "neighbour", "neighbours")
                    ),
                ],
                c.cites(
                    "routing_neighbor",
                    facts.iter().flat_map(|f| f.rows.iter().copied()),
                ),
            );
        }
        for f in &neighbours {
            let id = f.get("neighbor_id");
            let id = if id.is_empty() || id == f.get("neighbor_ip") {
                String::new()
            } else {
                format!(" (router id {id})")
            };
            let on = f.get("local_if");
            let on = if on.is_empty() {
                String::new()
            } else {
                format!(" on {on}")
            };
            let who = Some(f.get("neighbor_ip"))
                .filter(|w| !w.is_empty())
                .unwrap_or_else(|| f.get("neighbor_id"));
            let id = if who == f.get("neighbor_id") {
                String::new()
            } else {
                id
            };
            let state = f.get("state");
            let state = if state.is_empty() {
                String::new()
            } else {
                format!(", {state}")
            };
            push(
                &mut p,
                vec![
                    "Routing neighbour".into(),
                    format!("{} {who}{id}{on}{state}", f.get("proto")),
                ],
                c.cites("routing_neighbor", f.rows.iter().copied()),
            );
        }
        let routes = c.facts("route", &d.id);
        held.insert("route", routes.len());
        let mut by_vrf: BTreeMap<String, (BTreeMap<String, usize>, Vec<&Fact>)> = BTreeMap::new();
        for f in &routes {
            let e = by_vrf.entry(vrf_name(&f.get("vrf"))).or_default();
            let proto = f.get("proto");
            *e.0.entry(if proto.is_empty() {
                "unnamed".into()
            } else {
                proto
            })
            .or_default() += 1;
            e.1.push(f);
        }
        for (vrf, (protos, facts)) in &by_vrf {
            let counts: Vec<String> = protos.iter().map(|(p, n)| format!("{p} {n}")).collect();
            push(
                &mut p,
                vec![
                    "Routes".into(),
                    format!(
                        "VRF {vrf}: {} ({})",
                        plural(facts.len(), "route", "routes"),
                        counts.join(", ")
                    ),
                ],
                c.per_command("route", facts.iter().flat_map(|f| f.rows.iter().copied())),
            );
        }
        let vlans = c.facts("vlan", &d.id);
        held.insert("vlan", vlans.len());
        for f in &vlans {
            let name = f.get("name");
            let name = if name.is_empty() {
                String::new()
            } else {
                format!(" {name}")
            };
            let state = f.get("state");
            let state = if state.is_empty() {
                String::new()
            } else {
                format!(" ({state})")
            };
            push(
                &mut p,
                vec!["VLAN".into(), format!("{}{name}{state}", f.get("vlan_id"))],
                c.cites("vlan", f.rows.iter().copied()),
            );
        }
        let trunks = c.facts("trunk", &d.id);
        held.insert("trunk", trunks.len());
        for f in &trunks {
            let mut detail = vec![f.get("interface")];
            for (label, col) in [
                ("native", "native_vlan"),
                ("allowed", "allowed_vlans"),
                ("active", "active_vlans"),
                ("forwarding", "forwarding_vlans"),
            ] {
                let v = f.get(col);
                if !v.is_empty() {
                    detail.push(format!("{label} {v}"));
                }
            }
            push(
                &mut p,
                vec!["Trunk".into(), detail.join("; ")],
                c.cites("trunk", f.rows.iter().copied()),
            );
        }
        let acl = c.facts("acl", &d.id);
        held.insert("acl", acl.len());
        if !acl.is_empty() {
            let lists: BTreeSet<String> = acl.iter().map(|f| f.get("name")).collect();
            push(
                &mut p,
                vec![
                    "Access lists".into(),
                    format!(
                        "{}, {}",
                        plural(lists.len(), "list", "lists"),
                        plural(acl.len(), "rule", "rules")
                    ),
                ],
                c.per_command("acl", acl.iter().flat_map(|f| f.rows.iter().copied())),
            );
        }
        let nat = c.facts("nat_rule", &d.id);
        held.insert("nat_rule", nat.len());
        if !nat.is_empty() {
            push(
                &mut p,
                vec!["NAT rules".into(), plural(nat.len(), "rule", "rules")],
                c.per_command("nat_rule", nat.iter().flat_map(|f| f.rows.iter().copied())),
            );
        }
        let policies = c.facts("fw_policy", &d.id);
        held.insert("fw_policy", policies.len());
        if !policies.is_empty() {
            let disabled = policies
                .iter()
                .filter(|f| {
                    matches!(
                        f.get("enabled").to_ascii_lowercase().as_str(),
                        "no" | "false" | "disabled" | "disable" | "0"
                    )
                })
                .count();
            let detail = if disabled > 0 {
                format!(
                    "{}, {disabled} disabled",
                    plural(policies.len(), "policy", "policies")
                )
            } else {
                plural(policies.len(), "policy", "policies")
            };
            push(
                &mut p,
                vec!["Firewall policies".into(), detail],
                c.per_command(
                    "fw_policy",
                    policies.iter().flat_map(|f| f.rows.iter().copied()),
                ),
            );
        }
        for t in CONFIG_TABLES {
            p.gaps
                .extend(c.gap(d, t, held.get(t).copied().unwrap_or_default())?);
        }
        parts.push(p);
    }
    Ok(parts)
}

fn when(at: Option<i64>, kind: AtKind) -> String {
    match (at, kind) {
        (Some(ms), AtKind::Import) => format!("imported {}", crate::mcp::audit::when(ms)),
        (Some(ms), AtKind::Reply) => crate::mcp::audit::when(ms),
        (None, _) => "no time recorded".into(),
    }
}

/// How a gap reads.
pub fn coverage_text(c: &Coverage) -> String {
    c.says()
}

fn escape(cell: &str) -> String {
    cell.replace('|', "\\|")
}

/// A part's body as Markdown, without its heading.
fn body(p: &Part) -> String {
    let mut out = String::new();
    if p.rows.is_empty() {
        // Asked and empty is not the same as not collected.
        let ran_empty = p
            .gaps
            .iter()
            .filter(|g| matches!(g.coverage, Coverage::RanEmpty { .. }))
            .count();
        out.push_str(match (p.gaps.len(), ran_empty) {
            (0, _) => "None in this run.\n",
            (n, e) if n == e => "None found in this run.\n",
            (_, 0) => "Not collected in this run.\n",
            _ => "None in this run: some devices found none, and some were not collected.\n",
        });
    } else {
        out.push_str(&format!("| {} | Evidence |\n", p.columns.join(" | ")));
        out.push_str(&format!("|{}---|\n", "---|".repeat(p.columns.len())));
        for r in &p.rows {
            let cells: Vec<String> = r.cells.iter().map(|c| escape(c)).collect();
            let handles: Vec<String> = r.cites.iter().map(|c| format!("`{}`", c.handle)).collect();
            out.push_str(&format!(
                "| {} | {} |\n",
                cells.join(" | "),
                handles.join(" ")
            ));
        }
    }
    if !p.gaps.is_empty() {
        out.push_str("\nWhat this run does not show, and why:\n\n");
        for g in &p.gaps {
            out.push_str(&format!(
                "- {}, {}: {}\n",
                g.device,
                table_label(&g.table),
                coverage_text(&g.coverage)
            ));
        }
    }
    out
}

/// A string through the gate on its own; what cannot be made safe is
/// replaced by a word saying so.
fn clean(s: &mut String, secrets: &Secrets) {
    *s = redact::gate(s, secrets).unwrap_or_else(|_| "withheld".into());
}

fn clean_part(p: &mut Part, secrets: &Secrets) {
    clean(&mut p.title, secrets);
    for r in &mut p.rows {
        r.cells.iter_mut().for_each(|c| clean(c, secrets));
        for cite in &mut r.cites {
            if let Some(cmd) = cite.command.as_mut() {
                clean(cmd, secrets);
            }
        }
    }
    for g in &mut p.gaps {
        match &mut g.coverage {
            Coverage::RanEmpty { command, .. } => clean(command, secrets),
            Coverage::Failed { command, error, .. } => {
                clean(command, secrets);
                if let Some(e) = error.as_mut() {
                    clean(e, secrets);
                }
            }
            Coverage::NotRun {
                command, reason, ..
            } => {
                if let Some(c) = command.as_mut() {
                    clean(c, secrets);
                }
                if let Some(r) = reason.as_mut() {
                    clean(r, secrets);
                }
            }
            Coverage::Collected { .. } | Coverage::NotPlanned => {}
        }
    }
}

/// Each part gated on its own: a withheld part keeps its title and loses
/// its rows and gaps; a kept part's strings are cleaned one by one too.
fn gate_parts(parts: &mut [Part], secrets: &Secrets) {
    let bodies: Vec<(String, String)> = parts.iter().map(|p| (p.title.clone(), body(p))).collect();
    let refs: Vec<(&str, &str)> = bodies
        .iter()
        .map(|(t, b)| (t.as_str(), b.as_str()))
        .collect();
    for (p, section) in parts.iter_mut().zip(redact::gate_sections(&refs, secrets)) {
        if section.withheld {
            p.rows.clear();
            p.gaps.clear();
            p.withheld = true;
        }
        clean_part(p, secrets);
    }
}

/// Every handle the kept parts cite, with its device, command and time.
fn citations(parts: &[Part], c: &Ctx) -> Part {
    let mut p = part(
        "citations".into(),
        Group::Citations,
        "Citations".into(),
        None,
        &["Device", "Command", "Log line", "When"],
    );
    let mut seen: BTreeMap<String, Cite> = BTreeMap::new();
    for r in parts.iter().flat_map(|p| &p.rows) {
        for cite in &r.cites {
            seen.entry(cite.handle.clone())
                .or_insert_with(|| cite.clone());
        }
    }
    for cite in seen.into_values() {
        let line = cite.seq.map(|s| s.to_string()).unwrap_or_default();
        let cells = vec![
            c.label_of(&cite.device),
            cite.command.clone().unwrap_or_default(),
            line,
            when(cite.at, cite.at_kind),
        ];
        push(&mut p, cells, vec![cite]);
    }
    p
}

/// The as-built of `run_id`. Reads only what the run collected.
pub fn build(
    conn: &Connection,
    run_id: &str,
    catalogs: &[corelens_catalog::Catalog],
    secrets: &Secrets,
) -> Result<AsBuilt, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let project = cdb::run_project(conn, run_id)
        .map_err(err)?
        .ok_or("That collection run no longer exists.")?;
    let run = cdb::list_runs(conn, &project)
        .map_err(err)?
        .into_iter()
        .find(|r| r.id == run_id)
        .ok_or("That collection run no longer exists.")?;
    // Every table read once and grouped by device, and every device's log
    // lines and record read once, so the work grows with the run.
    let mut tables: BTreeMap<&'static str, BTreeMap<String, Vec<Value>>> = BTreeMap::new();
    for t in READS {
        let by_dev = tables.entry(*t).or_default();
        for r in cdb::read_table(conn, run_id, t, None).map_err(err)? {
            let dev = r
                .get("_device")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            by_dev.entry(dev).or_default().push(r);
        }
    }
    let mut log: BTreeMap<String, Vec<cdb::LogEntry>> = BTreeMap::new();
    for l in cdb::list_log(conn, run_id, None).map_err(err)? {
        log.entry(l.device_id.clone()).or_default().push(l);
    }
    let records: Vec<cdb::DeviceSummary> = cdb::list_devices(conn, run_id).map_err(err)?;
    let hostname_of = |id: &str| {
        tables["device"]
            .get(id)
            .into_iter()
            .flatten()
            .find_map(|r| {
                r.get("hostname")
                    .and_then(Value::as_str)
                    .map(cell_text)
                    .filter(|h| !h.is_empty())
            })
    };
    let mut devices: Vec<(Dev, String)> = records
        .iter()
        .map(|d| {
            let from_prompt = crate::mcp::project::hostname_from_prompt(&d.prompt);
            let label = hostname_of(&d.device_id)
                .or_else(|| Some(cell_text(&from_prompt)).filter(|h| !h.is_empty()))
                .unwrap_or_else(|| cell_text(&d.host));
            (
                Dev {
                    id: d.device_id.clone(),
                    label,
                    os: d.os.clone(),
                    role: d.role.clone(),
                    reached: d.failure.is_none(),
                },
                cell_text(&d.host),
            )
        })
        .collect();
    // Two devices that report one name (a factory default, or one name
    // used at two sites) are told apart by the address each was reached
    // on, and by their ids if that is shared too.
    for round in 0..2 {
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for (d, _) in &devices {
            *count.entry(d.label.to_lowercase()).or_default() += 1;
        }
        for (d, host) in &mut devices {
            if count[&d.label.to_lowercase()] > 1 {
                d.label = if round == 0 && !host.is_empty() {
                    format!("{} ({host})", d.label)
                } else {
                    format!("{} [{}]", d.label, cell_text(&d.id))
                };
            }
        }
    }
    let mut devices: Vec<Dev> = devices.into_iter().map(|(d, _)| d).collect();
    devices.sort_by(|a, b| {
        a.label
            .to_lowercase()
            .cmp(&b.label.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    let records = records
        .into_iter()
        .map(|d| (d.device_id.clone(), d))
        .collect();
    let at_kind = if run.source == "import" {
        AtKind::Import
    } else {
        AtKind::Reply
    };
    let ctx = Ctx {
        run: &run,
        catalogs,
        devices,
        tables,
        log,
        records,
    };
    let mut totals = Totals {
        devices: ctx.devices.len(),
        reached: ctx.devices.iter().filter(|d| d.reached).count(),
        ..Default::default()
    };
    let mut parts = inventory(&ctx)?;
    parts.extend(addressing(&ctx, &mut totals)?);
    parts.extend(configuration(&ctx)?);
    gate_parts(&mut parts, secrets);
    let mut cited = citations(&parts, &ctx);
    gate_parts(std::slice::from_mut(&mut cited), secrets);
    parts.push(cited);
    totals.gaps = parts.iter().map(|p| p.gaps.len()).sum();
    totals.withheld = parts.iter().filter(|p| p.withheld).count();
    let info = RunInfo {
        id: run.id.clone(),
        source: run.source.clone(),
        seed: run.seed.clone(),
        started_ms: run.started_ms,
        finished_ms: run.finished_ms,
        status: run.status.clone(),
        at_kind,
    };
    Ok(AsBuilt {
        run: info,
        parts,
        totals,
    })
}

/// The as-built as a Markdown document, gated whole, with a model's
/// summary of it under its label where one is given with whether the
/// engineer has read it. A summary nobody has read is refused.
pub fn markdown(
    a: &AsBuilt,
    project_name: &str,
    secrets: &Secrets,
    summary: Option<(&Summary, bool)>,
) -> Result<String, String> {
    if let Some((s, _)) = summary.filter(|(s, _)| s.run_id != a.run.id) {
        return Err(format!(
            "That summary is of collection run {}, not {}.",
            s.run_id, a.run.id
        ));
    }
    if summary.is_some_and(|(_, read)| !read) {
        return Err("This as-built carries a summary a model wrote. It is written only once the engineer has read it.".into());
    }
    let summary = summary.map(|(s, _)| s);
    let how = if a.run.source == "import" {
        "imported from files".to_string()
    } else {
        format!("collected live from {}", a.run.seed)
    };
    let finished = a
        .run
        .finished_ms
        .map(|f| format!(", finished {}", crate::mcp::audit::when(f)))
        .unwrap_or_default();
    let times = match a.run.at_kind {
        AtKind::Reply => "Each time is Corelens's clock when the device's reply arrived.",
        AtKind::Import => "A capture file does not say when the device answered, so each time is when the files were imported.",
    };
    let model = if summary.is_some() {
        "No device was asked. A model wrote the Summary, and nothing else; it says so under its heading."
    } else {
        "No device was asked and no model wrote any of it."
    };
    let mut out = format!(
        "# As-built: {}\n\nCollection run of {} ({how}){finished}, status {}.\n\n\
         Corelens wrote this from what the run collected. {model} \
         Each row names the facts it rests on by their evidence handles (ev:...); the Citations section gives each handle's device, \
         the command as sent, its command log line and its time, and Corelens opens a handle to show the row and the reply. {times} \
         Passwords, keys and community strings are removed; a section that still looked as if it held one is withheld.\n\n",
        cell_text(project_name),
        crate::mcp::audit::when(a.run.started_ms),
        a.run.status,
    );
    if let Some(sum) = summary {
        out.push_str(&format!(
            "## Summary\n\n*{}*\n\n",
            summary_label(&sum.model)
        ));
        for line in &sum.sentences {
            out.push_str(&format!("- {}\n", line.text.replace('\n', " ")));
        }
        out.push('\n');
    }
    for p in &a.parts {
        out.push_str(&format!("## {}\n\n", p.title));
        if p.withheld {
            out.push_str(&format!(
                "withheld: {} held something that looks like a secret\n\n",
                p.title
            ));
        } else {
            out.push_str(&body(p));
            out.push('\n');
        }
    }
    redact::gate(&out, secrets).map_err(|_| "The as-built still looked as if it held a secret after every section was cleaned, so it was not written.".to_string())
}

/// Where the open project's reports are written.
pub(crate) fn reports_dir(project: &str) -> PathBuf {
    #[cfg(test)]
    {
        tests::scratch_projects().join(project).join("reports")
    }
    #[cfg(not(test))]
    {
        crate::db::project_dir(project).join("reports")
    }
}

/// Writes `text` into `dir` under a name Corelens chooses from the kind of
/// report, what it is of (a run, an investigation) and the time, never
/// over another report.
pub(crate) fn write_file(
    dir: &Path,
    kind: &str,
    run_id: &str,
    text: &str,
) -> Result<PathBuf, String> {
    write_bytes(dir, kind, run_id, "md", text.as_bytes())
}

/// [`write_file`] for any content: a workbook as well as a report.
pub(crate) fn write_bytes(
    dir: &Path,
    kind: &str,
    run_id: &str,
    ext: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("The reports folder could not be made: {e}"))?;
    let safe: String = run_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stamp = crate::mcp::audit::when(crate::db::now_ms())
        .replace([' ', ':'], "-")
        .trim_end_matches("-UTC")
        .to_string();
    for n in 1..1000 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = dir.join(format!("{kind}-{safe}-{stamp}{suffix}.{ext}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(bytes)
                    .map_err(|e| format!("The report could not be written: {e}"))?;
                crate::db::owner_only(&path);
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("The report could not be written: {e}")),
        }
    }
    Err("The reports folder already holds a report of this for every name tried.".into())
}

pub(crate) fn catalogs(
    app: Option<&tauri::AppHandle>,
) -> Result<std::sync::Arc<Vec<corelens_catalog::Catalog>>, String> {
    let dir = match app {
        Some(app) => crate::collection::catalog_dir(app)?,
        None => crate::collection::repo_root()
            .map(|r| r.join("resources/catalog"))
            .ok_or("The discovery catalogs are not installed.")?,
    };
    crate::collection::catalogs_in(&dir)
}

/// `write_report`: writes the open project's as-built of a run (the newest
/// when none is named), the incident report of one of its investigations,
/// or a firewall's migration report, as Markdown into the project's reports folder, under a
/// name Corelens chooses, and says where and what it holds.
pub(crate) fn report_tool(
    host: &crate::mcp::Host<'_>,
    project: &str,
    args: &Value,
) -> Result<String, String> {
    let obj = args
        .as_object()
        .ok_or("write_report takes an object of arguments: kind, and run if not the newest.")?;
    match obj.get("kind").and_then(Value::as_str) {
        Some("asbuilt") => {}
        Some("incident") => return crate::incident::report_tool(host, project, args),
        Some("migration") => return crate::migrate::report_tool(host, project, args),
        Some(other) => return Err(format!("write_report cannot write a {other} report; the kinds are: asbuilt, incident, migration.")),
        None => return Err("write_report needs kind: asbuilt, incident or migration.".into()),
    }
    if let Some(k) = obj.keys().find(|k| !matches!(k.as_str(), "kind" | "run")) {
        return Err(format!("write_report of kind asbuilt takes run only, not {k}. Corelens chooses where the report goes (the open project's reports folder) and its name."));
    }
    let named = match obj.get("run") {
        None | Some(Value::Null) => None,
        Some(Value::String(r)) if !r.trim().is_empty() => Some(r.trim()),
        Some(_) => return Err("write_report's run is the id of one of the open project's collection runs, as text; leave it out for the newest.".into()),
    };
    let run_id = match named {
        Some(r) => {
            let conn = host.state.db.lock().map_err(|e| e.to_string())?;
            if cdb::run_project(&conn, r).map_err(|e| e.to_string())?.as_deref() != Some(project) {
                return Err(format!("{r} is not a collection run of the open project."));
            }
            r.to_string()
        }
        None => crate::collection::newest_run(host.state, project)?.ok_or("The open project has no collection run to document. The engineer collects first (Discover → Collect).")?,
    };
    let catalogs = catalogs(host.app.as_ref())?;
    // The vault before the database, as everywhere else.
    let secrets = crate::mcp::vault_secrets(host.state);
    let (asbuilt, text) = {
        let conn = host.state.db.lock().map_err(|e| e.to_string())?;
        let name = crate::db::load_project(&conn, project)
            .map_err(|e| e.to_string())?
            .map(|p| p.meta.name)
            .unwrap_or_default();
        let asbuilt = build(&conn, &run_id, &catalogs, &secrets)?;
        let text = markdown(&asbuilt, &name, &secrets, None)?;
        (asbuilt, text)
    };
    let path = write_file(&reports_dir(project), "asbuilt", &run_id, &text)?;
    let t = &asbuilt.totals;
    let how = if asbuilt.run.source == "import" {
        "imported from files"
    } else {
        "collected live"
    };
    Ok(format!(
        "Wrote the as-built of collection run {run_id} ({how}) to {}.\n\
         Devices: {} ({} reached). Addresses: {} in {}; conflicts: {}.\n\
         Tables a device holds nothing in, each with the reason: {}. Sections withheld because they still looked as if they held a secret: {}.\n\
         Every row names its evidence handle; the report's Citations section gives each one's command and time. No model wrote any of it.",
        path.display(),
        t.devices,
        t.reached,
        t.addresses,
        plural(t.subnets, "subnet", "subnets"),
        t.conflicts,
        t.gaps,
        t.withheld
    ))
}

/// The as-built of one of the open project's runs, and that project.
fn open_projects_asbuilt(
    app: &tauri::AppHandle,
    state: &AppState,
    run_id: &str,
) -> Result<(String, AsBuilt), String> {
    let catalogs = catalogs(Some(app))?;
    let secrets = crate::mcp::vault_secrets(state);
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let project = cdb::run_project(&conn, run_id)
        .map_err(|e| e.to_string())?
        .ok_or("That collection run no longer exists.")?;
    crate::commands::not_another_project(state, &project)?;
    build(&conn, run_id, &catalogs, &secrets).map(|a| (project, a))
}

/// The as-built of one of the open project's runs, for the report.
#[tauri::command(async)]
pub fn asbuilt_data(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    run_id: String,
) -> Result<AsBuilt, String> {
    open_projects_asbuilt(&app, &state, run_id.trim()).map(|(_, a)| a)
}

/// A model's summary of the as-built of one of the open project's runs,
/// for the engineer to read before it goes into a report. The question is
/// held to that project: sent only while it is open, and under local only
/// as its own workspace has it.
#[tauri::command]
pub async fn asbuilt_summary(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    run_id: String,
) -> Result<Summary, String> {
    let (project, asbuilt) = open_projects_asbuilt(&app, &state, run_id.trim())?;
    summarise(&state, &project, &asbuilt).await
}

/// A model's summary of an as-built, kept to the sentences that cite the
/// as-built's own facts and name nothing those facts do not hold.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// The run the as-built it summarises is of.
    pub run_id: String,
    /// The provider and model that wrote it.
    pub model: String,
    pub sentences: Vec<Sentence>,
    /// Sentences the model wrote that were left out: citing nothing, or
    /// what was not given, or naming what the facts cited do not hold.
    pub dropped: usize,
    /// Facts not sent because they still looked as if they held a secret.
    pub withheld_facts: usize,
    /// Facts not sent because the as-built held more than a summary is
    /// written from.
    pub left_out_facts: usize,
}

/// What a model's summary is printed under, wherever it is printed.
pub fn summary_label(model: &str) -> String {
    format!("Written by {model}; every sentence cites evidence; read before sending.")
}

/// The most facts a summary is written from, and the most characters of
/// any one of them.
const SUMMARY_FACTS: usize = 300;
const SUMMARY_FACT_CHARS: usize = 1_200;

const SUMMARY_ASK: &str = "Summarise this as-built of a collection run for the customer's network documentation, in no more than eight sentences: \
which devices the run found, how they are addressed, any address conflicts, and what their configuration holds. \
Name devices, interfaces, addresses and numbers only as the facts give them.";

/// The facts a summary is written from: each evidence handle the
/// as-built's kept rows cite, with every row that cites it written out as
/// its part's title and its columns' values. Withheld parts and the
/// citations themselves are not facts to summarise.
pub fn summary_facts(a: &AsBuilt) -> (Vec<(String, String)>, usize) {
    let mut order: Vec<String> = Vec::new();
    let mut text: BTreeMap<String, String> = BTreeMap::new();
    for p in a
        .parts
        .iter()
        .filter(|p| p.group != Group::Citations && !p.withheld)
    {
        for r in &p.rows {
            let cells: Vec<String> = p
                .columns
                .iter()
                .zip(&r.cells)
                .filter(|(_, v)| !v.is_empty())
                .map(|(c, v)| format!("{c}: {v}"))
                .collect();
            let line = format!("{}: {}.", p.title, cells.join("; "));
            for cite in &r.cites {
                match text.get_mut(&cite.handle) {
                    Some(t) => {
                        if t.chars().count() < SUMMARY_FACT_CHARS && !t.contains(&line) {
                            t.push(' ');
                            t.push_str(&line);
                        }
                    }
                    None => {
                        order.push(cite.handle.clone());
                        text.insert(cite.handle.clone(), line.clone());
                    }
                }
            }
        }
    }
    let left_out = order.len().saturating_sub(SUMMARY_FACTS);
    let facts = order
        .into_iter()
        .take(SUMMARY_FACTS)
        .map(|h| {
            let t: String = text
                .remove(&h)
                .unwrap_or_default()
                .chars()
                .take(SUMMARY_FACT_CHARS)
                .collect();
            (h, t)
        })
        .collect();
    (facts, left_out)
}

/// The names the run's devices go by in the as-built: the inventory's
/// Device and Hostname, and the device each per-device part is about. A
/// run's devices need not be drawn, so the drawing's names are not enough
/// to tell one device's fact from another's.
fn device_names(a: &AsBuilt) -> Vec<String> {
    let mut names: Vec<String> = a.parts.iter().filter_map(|p| p.device.clone()).collect();
    for p in a.parts.iter().filter(|p| p.key == "inventory") {
        let wanted: Vec<usize> = p
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c.as_str(), "Device" | "Hostname"))
            .map(|(i, _)| i)
            .collect();
        for r in &p.rows {
            names.extend(wanted.iter().filter_map(|&i| r.cells.get(i)).cloned());
        }
    }
    names.retain(|n| !n.trim().is_empty());
    names.sort();
    names.dedup();
    names
}

/// Asks the model chosen in Settings → AI for a summary of `a`, an
/// as-built of `project`'s, under the chat's own consent, local-only and
/// redaction rules.
pub async fn summarise(state: &AppState, project: &str, a: &AsBuilt) -> Result<Summary, String> {
    let (facts, left_out_facts) = summary_facts(a);
    if facts.is_empty() {
        return Err("This run's as-built has no row to summarise, so nothing was sent.".into());
    }
    let got = grounded::complete(
        state,
        project,
        "asbuilt_summary",
        &facts,
        SUMMARY_ASK,
        &device_names(a),
    )
    .await?;
    if got.sentences.is_empty() {
        return Err(format!(
            "{} wrote no sentence that cites the run's facts and holds to them ({} left out), so there is no summary to add.",
            got.model, got.dropped
        ));
    }
    Ok(Summary {
        run_id: a.run.id.clone(),
        model: got.model,
        sentences: got.sentences,
        dropped: got.dropped,
        withheld_facts: got.withheld_facts,
        left_out_facts,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cdb::{open_run, write_device, write_log, write_row, LogEntry, Source};
    use corelens_collect::tables::normalise;
    use serde_json::json;

    /// Where the tests' projects keep their reports: a folder of this
    /// process's own, never the data folder of whoever runs the tests.
    pub(crate) fn scratch_projects() -> PathBuf {
        static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        DIR.get_or_init(|| std::env::temp_dir().join(format!("cv-asbuilt-{}", std::process::id())))
            .clone()
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'P', 0, 0)",
            [],
        )
        .unwrap();
        conn
    }

    #[allow(clippy::too_many_arguments)] // one command log line, as written
    fn line(
        device: &str,
        seq: i64,
        step: &str,
        cmd: &str,
        feeds: &[&str],
        status: &str,
        rows: i64,
        at: Option<i64>,
    ) -> LogEntry {
        LogEntry {
            device_id: device.into(),
            seq,
            step_id: step.into(),
            cmd: cmd.into(),
            kind: "command".into(),
            context_kind: None,
            context_name: None,
            gate: String::new(),
            parser: "textfsm:x".into(),
            feeds: feeds.iter().map(|f| f.to_string()).collect(),
            status: status.into(),
            duration_ms: 5,
            rows,
            raw_ref: None,
            error: None,
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: at,
        }
    }

    /// One command's rows on one device, with their log line.
    #[allow(clippy::too_many_arguments)] // one command and what it returned
    fn rows(
        c: &Connection,
        run: &str,
        dev: &str,
        seq: i64,
        step: &str,
        cmd: &str,
        table: &str,
        values: &[serde_json::Value],
        at: Option<i64>,
    ) {
        write_log(
            c,
            run,
            dev,
            seq,
            &line(dev, seq, step, cmd, &[table], "ok", values.len() as i64, at),
        )
        .unwrap();
        for v in values {
            write_row(
                c,
                run,
                dev,
                Source {
                    step_id: step,
                    seq,
                    ran_at: at,
                },
                &normalise(table, v),
            )
            .unwrap();
        }
    }

    const AT: i64 = 1_796_000_000_000;

    /// Two switches and a firewall. SW-A and SW-B share 192.0.2.0/24 and
    /// both claim 192.0.2.10; FW-1 has a /25 inside it. SW-B's ARP-only
    /// plan leaves its VLANs asked and empty; FW-1 failed its trunk
    /// command. Every value is a documentation address or a fake.
    pub(crate) fn a_run(c: &Connection, run: &str, source: &str, descr_b: &str) {
        open_run(c, run, "p1", "192.0.2.1", false, None, source).unwrap();
        let at = |n: i64| (source != "import").then_some(AT + n);
        for (dev, host, os, role, name) in [
            ("dev-a", "192.0.2.1", "cisco_ios", "switch", "SW-A"),
            ("dev-b", "192.0.2.2", "cisco_ios", "switch", "SW-B"),
            ("dev-f", "192.0.2.3", "cisco_asa", "firewall", "FW-1"),
        ] {
            write_device(
                c,
                run,
                dev,
                host,
                Some(os),
                Some(role),
                &[],
                "",
                &format!("{name}#"),
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            rows(
                c,
                run,
                dev,
                1,
                "show_version",
                "show version",
                "device",
                &[
                    json!({"hostname": name, "serial": format!("FAKE-{name}"), "hardware": "FAKE-MODEL", "version": "17.9.4a"}),
                ],
                at(1),
            );
        }
        rows(
            c,
            run,
            "dev-a",
            2,
            "show_ip_interface",
            "show ip interface",
            "ip_address",
            &[
                json!({"interface": "Vlan10", "ip_address": "192.0.2.10", "prefix_length": "24"}),
                json!({"interface": "Loopback0", "ip_address": "198.51.100.1", "prefix_length": "32"}),
            ],
            at(2),
        );
        rows(
            c,
            run,
            "dev-a",
            3,
            "show_interfaces",
            "show interfaces",
            "interface",
            &[json!({"interface": "Vlan10", "description": "users fixture-pass-0001"})],
            at(3),
        );
        rows(
            c,
            run,
            "dev-a",
            4,
            "show_vlan",
            "show vlan brief",
            "vlan",
            &[json!({"vlan_id": "10", "name": "USERS", "status": "active"})],
            at(4),
        );
        rows(
            c,
            run,
            "dev-a",
            5,
            "show_ip_ospf_neighbor",
            "show ip ospf neighbor",
            "routing_neighbor",
            &[
                json!({"neighbor_id": "198.51.100.2", "address": "192.0.2.11", "interface": "Vlan10", "state": "FULL", "proto": "ospf", "area": "0"}),
            ],
            at(5),
        );
        rows(
            c,
            run,
            "dev-a",
            6,
            "show_interfaces_trunk",
            "show interfaces trunk",
            "trunk",
            &[json!({"interface": "Po13", "native_vlan": "1", "allowed_vlans": "10,20"})],
            at(6),
        );
        rows(
            c,
            run,
            "dev-b",
            2,
            "show_ip_interface",
            "show ip interface",
            "ip_address",
            &[
                json!({"interface": "Vlan10", "ip_address": "192.0.2.10", "prefix_length": "24"}),
                json!({"interface": "Vlan20", "ip_address": "203.0.113.1", "prefix_length": "24"}),
            ],
            at(2),
        );
        rows(
            c,
            run,
            "dev-b",
            3,
            "show_interfaces",
            "show interfaces",
            "interface",
            &[json!({"interface": "Vlan20", "description": descr_b})],
            at(3),
        );
        write_log(
            c,
            run,
            "dev-b",
            4,
            &line(
                "dev-b",
                4,
                "show_vlan",
                "show vlan brief",
                &["vlan"],
                "ok",
                0,
                at(4),
            ),
        )
        .unwrap();
        rows(
            c,
            run,
            "dev-f",
            2,
            "show_interface_ip",
            "show interface ip brief",
            "ip_address",
            &[json!({"interface": "inside", "ip_address": "192.0.2.129", "prefix_length": "25"})],
            at(2),
        );
        rows(
            c,
            run,
            "dev-f",
            3,
            "show_access_list",
            "show access-list",
            "acl",
            &[
                json!({"name": "OUTSIDE_IN", "seq": "1", "action": "permit"}),
                json!({"name": "OUTSIDE_IN", "seq": "2", "action": "deny"}),
                json!({"name": "INSIDE_IN", "seq": "1", "action": "permit"}),
            ],
            at(3),
        );
        let mut failed = line(
            "dev-f",
            4,
            "show_trunk",
            "show interface trunk",
            &["trunk"],
            "timeout",
            0,
            at(4),
        );
        failed.error = Some("no reply in 30 s".into());
        write_log(c, run, "dev-f", 4, &failed).unwrap();
        cdb::finish_run(c, run, "done").unwrap();
    }

    fn catalogs() -> std::sync::Arc<Vec<corelens_catalog::Catalog>> {
        super::catalogs(None).unwrap()
    }

    fn secrets() -> Secrets {
        Secrets::new(vec!["fixture-pass-0001".into()])
    }

    fn find<'a>(a: &'a AsBuilt, key: &str) -> &'a Part {
        a.parts.iter().find(|p| p.key == key).unwrap_or_else(|| {
            panic!(
                "no part {key}: {:?}",
                a.parts.iter().map(|p| &p.key).collect::<Vec<_>>()
            )
        })
    }

    #[test]
    fn every_row_cites_a_fact_that_resolves_to_its_device_command_and_time() {
        let c = db();
        a_run(&c, "col-1", "live", "printers");
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        assert_eq!((a.totals.devices, a.totals.reached), (3, 3));
        let mut rows = 0;
        for p in &a.parts {
            for r in &p.rows {
                rows += 1;
                assert!(
                    !r.cites.is_empty(),
                    "{} has a row citing nothing: {:?}",
                    p.key,
                    r.cells
                );
                for cite in &r.cites {
                    let cite::Resolved::Found { cite: resolved, .. } =
                        cite::resolve(&c, "p1", &cite.handle).unwrap()
                    else {
                        panic!("{} does not resolve", cite.handle)
                    };
                    assert_eq!(*resolved, *cite, "{}", p.key);
                    assert!(cite.command.is_some() && cite.at.is_some(), "{cite:?}");
                }
            }
        }
        assert!(rows > 15, "{rows}");
        let inv = find(&a, "inventory");
        assert_eq!(
            inv.rows
                .iter()
                .map(|r| r.cells[0].as_str())
                .collect::<Vec<_>>(),
            ["FW-1", "SW-A", "SW-B"]
        );
        let cfg = find(&a, "configuration:dev-a");
        let items: Vec<String> = cfg
            .rows
            .iter()
            .map(|r| format!("{}: {}", r.cells[0], r.cells[1]))
            .collect();
        for want in [
            "Routing protocol: ospf in VRF default: 1 neighbour (area 0)",
            "Routing neighbour: ospf 192.0.2.11 (router id 198.51.100.2) on Vlan10, FULL",
            "VLAN: 10 USERS (active)",
            "Trunk: Po13; native 1; allowed 10,20",
        ] {
            assert!(items.iter().any(|i| i == want), "{want} in {items:?}");
        }
        let fw = find(&a, "configuration:dev-f");
        let acl = fw
            .rows
            .iter()
            .find(|r| r.cells[0] == "Access lists")
            .unwrap();
        assert_eq!(acl.cells[1], "2 lists, 3 rules");
        assert_eq!(
            acl.cites.len(),
            1,
            "a count cites each command it was read from once"
        );
        let cited = find(&a, "citations");
        assert!(
            cited
                .rows
                .iter()
                .any(|r| r.cells[1] == "show ip ospf neighbor"
                    && r.cells[2] == "5"
                    && r.cites[0]
                        .handle
                        .starts_with("ev:col-1/dev-a/5/routing_neighbor/")),
            "{:?}",
            cited.rows
        );
    }

    #[test]
    fn subnets_and_conflicts_come_from_the_addresses() {
        let c = db();
        a_run(&c, "col-1", "live", "printers");
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        let subnets: Vec<&str> = find(&a, "subnets")
            .rows
            .iter()
            .map(|r| r.cells[0].as_str())
            .collect();
        assert_eq!(
            subnets,
            [
                "192.0.2.0/24",
                "192.0.2.128/25",
                "198.51.100.1/32",
                "203.0.113.0/24"
            ]
        );
        let shared = &find(&a, "subnets").rows[0];
        assert_eq!(
            shared.cells[2],
            "SW-A Vlan10 192.0.2.10; SW-B Vlan10 192.0.2.10"
        );
        assert_eq!(shared.cites.len(), 2);
        let conflicts: Vec<(String, String)> = find(&a, "conflicts")
            .rows
            .iter()
            .map(|r| (r.cells[0].clone(), r.cells[3].clone()))
            .collect();
        assert_eq!(
            conflicts,
            [
                (
                    "192.0.2.10".to_string(),
                    "the same address on 2 interfaces".to_string()
                ),
                (
                    "192.0.2.0/24".to_string(),
                    "one network with prefix lengths /24 and /25".to_string()
                )
            ]
        );
        assert_eq!(
            (a.totals.addresses, a.totals.subnets, a.totals.conflicts),
            (5, 4, 2)
        );
    }

    #[test]
    fn a_table_with_nothing_in_it_says_why() {
        let c = db();
        a_run(&c, "col-1", "live", "printers");
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        let gap = |key: &str, table: &str| {
            find(&a, key)
                .gaps
                .iter()
                .find(|g| g.table == table)
                .map(|g| g.coverage.clone())
        };
        assert!(
            matches!(gap("configuration:dev-b", "vlan"), Some(Coverage::RanEmpty { command, .. }) if command == "show vlan brief")
        );
        assert!(
            matches!(gap("configuration:dev-f", "trunk"), Some(Coverage::Failed { status, .. }) if status == "timeout")
        );
        assert!(
            gap("configuration:dev-a", "vlan").is_none(),
            "a collected table is not a gap"
        );
        // Nothing fed the FHRP table on any device: a section with no rows says it was not collected.
        let fhrp = find(&a, "fhrp");
        assert!(fhrp.rows.is_empty() && fhrp.gaps.len() == 3, "{fhrp:?}");
        let md = markdown(&a, "Example project", &secrets(), None).unwrap();
        let section = md
            .split("## Gateway redundancy")
            .nth(1)
            .unwrap()
            .split("\n## ")
            .next()
            .unwrap();
        assert!(section.contains("Not collected in this run."), "{section}");
        assert!(
            section.contains("- SW-A, gateway redundancy: "),
            "{section}"
        );
        let vlan_b = md
            .split("## Configuration: SW-B")
            .nth(1)
            .unwrap()
            .split("\n## ")
            .next()
            .unwrap();
        assert!(
            vlan_b.contains("- SW-B, VLANs: none found by `show vlan brief` at 2026-"),
            "{vlan_b}"
        );
        let trunk_f = md
            .split("## Configuration: FW-1")
            .nth(1)
            .unwrap()
            .split("\n## ")
            .next()
            .unwrap();
        assert!(
            trunk_f.contains(
                "- FW-1, trunks: `show interface trunk` failed (timeout): no reply in 30 s"
            ),
            "{trunk_f}"
        );
    }

    #[test]
    fn a_keyword_secret_in_a_description_and_a_vault_value_are_removed() {
        let c = db();
        a_run(
            &c,
            "col-1",
            "live",
            "snmp-server community fixture-ro-community RO",
        );
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        let b = find(&a, "addresses:dev-b");
        assert!(!b.withheld);
        let descr = &b
            .rows
            .iter()
            .find(|r| r.cells[0] == "Vlan20")
            .unwrap()
            .cells[4];
        assert_eq!(descr, "snmp-server community <removed-by-corelens> RO");
        let a_descr = &find(&a, "addresses:dev-a")
            .rows
            .iter()
            .find(|r| r.cells[0] == "Vlan10")
            .unwrap()
            .cells[4];
        assert_eq!(a_descr, "users <removed-by-corelens>");
        let md = markdown(&a, "Example project", &secrets(), None).unwrap();
        for gone in ["fixture-ro-community", "fixture-pass-0001"] {
            assert!(!md.contains(gone), "{gone} survived");
            assert!(
                !serde_json::to_string(&a).unwrap().contains(gone),
                "{gone} survived in the data"
            );
        }
        assert!(md.contains("snmp-server community <removed-by-corelens> RO"));
    }

    #[test]
    fn a_hash_withholds_only_its_own_section() {
        let c = db();
        a_run(&c, "col-1", "live", "note $9$ab");
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        let b = find(&a, "addresses:dev-b");
        assert!(b.withheld && b.rows.is_empty(), "{b:?}");
        assert_eq!(a.totals.withheld, 1);
        assert!(
            !find(&a, "addresses:dev-a").withheld && !find(&a, "addresses:dev-a").rows.is_empty()
        );
        assert!(!find(&a, "inventory").withheld && find(&a, "inventory").rows.len() == 3);
        let md = markdown(&a, "Example project", &secrets(), None).unwrap();
        assert!(
            md.contains("withheld: Addresses: SW-B held something that looks like a secret"),
            "{md}"
        );
        assert!(!md.contains("$9$") && !serde_json::to_string(&a).unwrap().contains("$9$"));
        assert!(
            md.contains("## Addresses: SW-A") && md.contains("| Vlan10 | 192.0.2.10/24 |"),
            "{md}"
        );
    }

    #[test]
    fn an_imported_run_reads_as_imported() {
        let c = db();
        a_run(&c, "imp-1", "import", "printers");
        let a = build(&c, "imp-1", &catalogs(), &secrets()).unwrap();
        assert_eq!(a.run.at_kind, AtKind::Import);
        let row = &find(&a, "inventory").rows[0];
        assert_eq!(row.cites[0].at_kind, AtKind::Import);
        assert_eq!(row.cites[0].at, Some(a.run.started_ms));
        let md = markdown(&a, "Example project", &secrets(), None).unwrap();
        assert!(
            md.contains("imported from files") && md.contains("when the files were imported"),
            "{md}"
        );
    }

    /// One IOS command's rows stored the way a collection stores them: the
    /// command, its parser and every table it feeds taken from the IOS
    /// catalog, each row normalised into each of those tables.
    fn ios(c: &Connection, run: &str, dev: &str, seq: i64, id: &str, values: &[serde_json::Value]) {
        let catalogs = catalogs();
        let command = catalogs
            .iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap()
            .commands
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("no IOS command {id}"));
        let step = corelens_catalog::Step {
            id: command.id.clone(),
            cmd: command.cmd.clone(),
            gate: String::new(),
            because: Vec::new(),
            parser: command.parser.clone(),
            feeds: command.feeds.clone(),
            weight: corelens_catalog::Weight::Light,
            timeout: 30,
            verified: corelens_catalog::Verified::Docs,
            context: None,
            scope: None,
        };
        let feeds: Vec<&str> = step.feeds.iter().map(String::as_str).collect();
        let at = Some(AT + seq);
        write_log(
            c,
            run,
            dev,
            seq,
            &line(
                dev,
                seq,
                &step.id,
                &step.cmd,
                &feeds,
                "ok",
                values.len() as i64,
                at,
            ),
        )
        .unwrap();
        for n in corelens_collect::tables::rows_for_step(&step, values) {
            write_row(
                c,
                run,
                dev,
                Source {
                    step_id: &step.id,
                    seq,
                    ran_at: at,
                },
                &n,
            )
            .unwrap();
        }
    }

    /// Two IOS switches fed the way the IOS catalog feeds each table, with
    /// the template field names of each command's parser: several commands
    /// per table, the brief address table with no mask, and SW-J holding
    /// SW-I's management address. Every value is a documentation address or
    /// a fake.
    fn an_ios_run(c: &Connection) {
        open_run(c, "col-i", "p1", "192.0.2.10", false, None, "live").unwrap();
        for (dev, name) in [("dev-i", "SW-I"), ("dev-j", "SW-J")] {
            write_device(
                c,
                "col-i",
                dev,
                "192.0.2.10",
                Some("cisco_ios"),
                Some("switch"),
                &[],
                "",
                &format!("{name}#"),
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            ios(
                c,
                "col-i",
                dev,
                1,
                "show_version",
                &[
                    json!({"HOSTNAME": name, "VERSION": "17.9.4a", "HARDWARE": ["FAKE-MODEL"], "SERIAL": [format!("FAKE-{name}")]}),
                ],
            );
            ios(
                c,
                "col-i",
                dev,
                2,
                "show_inventory",
                &[
                    json!({"NAME": "Chassis", "DESCR": "Fake chassis", "PID": "FAKE-MODEL", "VID": "V01", "SN": format!("FAKE-{name}")}),
                    json!({"NAME": "Power Supply 1", "DESCR": "Fake supply", "PID": "FAKE-PWR", "VID": "V01", "SN": "FAKE-PSU-0001"}),
                ],
            );
            ios(
                c,
                "col-i",
                dev,
                3,
                "show_vtp_status",
                &[
                    json!({"VERSION": "2", "DOMAIN": "fake", "MODE": "Transparent", "MAX_VLANS": "1005"}),
                ],
            );
            ios(
                c,
                "col-i",
                dev,
                4,
                "show_ip_interface_brief",
                &[
                    json!({"INTERFACE": "Vlan99", "IP_ADDRESS": "192.0.2.10", "STATUS": "up", "PROTO": "up"}),
                    json!({"INTERFACE": "GigabitEthernet1/0/2", "IP_ADDRESS": "unassigned", "STATUS": "up", "PROTO": "up"}),
                ],
            );
            ios(
                c,
                "col-i",
                dev,
                5,
                "show_interfaces_description",
                &[json!({"PORT": "Vl99", "STATUS": "up", "PROTOCOL": "up", "DESCRIPTION": "mgmt"})],
            );
            ios(
                c,
                "col-i",
                dev,
                6,
                "show_interfaces_switchport",
                &[
                    json!({"INTERFACE": "Gi1/0/1", "SWITCHPORT": "Enabled", "MODE": "static access", "ADMIN_MODE": "static access", "ACCESS_VLAN": "99", "NATIVE_VLAN": "1", "TRUNKING_VLANS": ["ALL"]}),
                ],
            );
            ios(
                c,
                "col-i",
                dev,
                7,
                "show_vlan_brief",
                &[
                    json!({"VLAN_ID": "99", "VLAN_NAME": "MGMT", "STATUS": "active", "INTERFACES": ["Gi1/0/1"]}),
                ],
            );
        }
        // SW-I routes: the connected route over its address, and a static
        // route that both the whole table and the static table show.
        ios(
            c,
            "col-i",
            "dev-i",
            8,
            "show_ip_route_summary",
            &[
                json!({"ROUTE_SOURCE": "connected", "NETWORKS": "0", "SUBNETS": "2"}),
                json!({"ROUTE_SOURCE": "static", "NETWORKS": "1", "SUBNETS": "0"}),
                json!({"ROUTE_SOURCE": "Total", "NETWORKS": "1", "SUBNETS": "2"}),
            ],
        );
        ios(
            c,
            "col-i",
            "dev-i",
            9,
            "show_ip_route",
            &[
                json!({"PROTOCOL": "S", "NETWORK": "198.51.100.0", "PREFIX_LENGTH": "24", "DISTANCE": "1", "METRIC": "0", "NEXTHOP_IP": "192.0.2.1"}),
                json!({"PROTOCOL": "C", "NETWORK": "192.0.2.0", "PREFIX_LENGTH": "24", "NEXTHOP_IF": "Vlan99"}),
                json!({"PROTOCOL": "L", "NETWORK": "192.0.2.10", "PREFIX_LENGTH": "32", "NEXTHOP_IF": "Vlan99"}),
            ],
        );
        ios(
            c,
            "col-i",
            "dev-i",
            10,
            "show_ip_route_static",
            &[
                json!({"PROTOCOL": "S", "NETWORK": "198.51.100.0", "PREFIX_LENGTH": "24", "DISTANCE": "1", "METRIC": "0", "NEXTHOP_IP": "192.0.2.1"}),
            ],
        );
        // One OSPF neighbour, the interface table that OSPF runs on (the
        // switch's own address in it), and a VPNv4 table read by the BGP
        // route template, which names no neighbour.
        ios(
            c,
            "col-i",
            "dev-i",
            11,
            "show_ip_ospf_neighbor",
            &[
                json!({"NEIGHBOR_ID": "198.51.100.2", "PRIORITY": "1", "STATE": "FULL/DR", "DEAD_TIME": "00:00:35", "IP_ADDRESS": "192.0.2.11", "INTERFACE": "Vlan99"}),
            ],
        );
        ios(
            c,
            "col-i",
            "dev-i",
            12,
            "show_ip_ospf_interface_brief",
            &[
                json!({"INTERFACE": "Vl99", "PROCESS": "1", "AREA": "0", "IP_ADDRESS": "192.0.2.10", "PREFIX_LENGTH": "24", "COST": "1", "STATE": "DR", "NEIGHBORS_FC": "1/1"}),
            ],
        );
        ios(
            c,
            "col-i",
            "dev-i",
            13,
            "show_ip_bgp_vpnv4_all_summary",
            &[
                json!({"STATUS": "*", "PATH_SELECTION": ">", "NETWORK": "203.0.113.0", "NEXT_HOP": "192.0.2.11", "METRIC": "0", "WEIGHT": "0", "AS_PATH": "65001", "ORIGIN": "i"}),
            ],
        );
        cdb::finish_run(c, "col-i", "done").unwrap();
    }

    fn items(p: &Part) -> Vec<String> {
        p.rows
            .iter()
            .map(|r| format!("{}: {}", r.cells[0], r.cells[1]))
            .collect()
    }

    #[test]
    fn an_ios_run_reads_each_fact_once_from_the_commands_that_state_it() {
        let c = db();
        an_ios_run(&c);
        let a = build(&c, "col-i", &catalogs(), &secrets()).unwrap();
        // One inventory row per device, from the version and the chassis.
        let inv: Vec<Vec<&str>> = find(&a, "inventory")
            .rows
            .iter()
            .map(|r| r.cells[..5].iter().map(String::as_str).collect())
            .collect();
        assert_eq!(
            inv,
            [
                ["SW-I", "SW-I", "", "FAKE-MODEL", "FAKE-SW-I"],
                ["SW-J", "SW-J", "", "FAKE-MODEL", "FAKE-SW-J"]
            ]
        );
        // An interface with no address is not an address; the description
        // comes from the command that has one, and is cited.
        let addrs = find(&a, "addresses:dev-i");
        assert_eq!(
            addrs
                .rows
                .iter()
                .map(|r| r.cells.clone())
                .collect::<Vec<_>>(),
            [["Vlan99", "192.0.2.10/24", "default", "", "mgmt"]]
        );
        assert!(
            addrs.rows[0].cites.iter().any(|c| c.table == "interface"
                && c.command.as_deref() == Some("show interfaces description")),
            "{:?}",
            addrs.rows[0].cites
        );
        assert!(
            addrs.rows[0].cites.iter().any(|c| c.table == "route"),
            "the prefix length rests on the connected route: {:?}",
            addrs.rows[0].cites
        );
        assert_eq!(a.totals.addresses, 2);
        // SW-J's length is unknown: its subnet says so rather than nothing.
        let subnets = items(find(&a, "subnets"));
        assert_eq!(
            subnets,
            [
                "192.0.2.0/24: default",
                "prefix length not collected: default"
            ],
            "{:?}",
            find(&a, "subnets").rows
        );
        assert_eq!(
            find(&a, "subnets").rows[1].cells[2],
            "SW-J Vlan99 192.0.2.10"
        );
        // The same address on two switches is a conflict without a length.
        let conflicts: Vec<(String, String, String)> = find(&a, "conflicts")
            .rows
            .iter()
            .map(|r| (r.cells[0].clone(), r.cells[2].clone(), r.cells[3].clone()))
            .collect();
        assert_eq!(
            conflicts,
            [(
                "192.0.2.10".to_string(),
                "SW-I Vlan99; SW-J Vlan99".to_string(),
                "the same address on 2 interfaces".to_string()
            )]
        );
        // Configuration: a static route counted once, no summary line as a
        // route, one VLAN, and only the neighbour that is a neighbour.
        let cfg = items(find(&a, "configuration:dev-i"));
        assert_eq!(
            cfg,
            [
                "Routing protocol: ospf in VRF default: 1 neighbour",
                "Routing neighbour: ospf 192.0.2.11 (router id 198.51.100.2) on Vlan99, FULL/DR",
                "Routes: VRF default: 3 routes (C 1, L 1, S 1)",
                "VLAN: 99 MGMT (active)",
            ]
        );
        assert_eq!(
            items(find(&a, "configuration:dev-j")),
            ["VLAN: 99 MGMT (active)"]
        );
    }

    /// Two boxes that report one hostname (a factory default) are two
    /// places, so the address both hold is a conflict, and each is told
    /// apart by its address wherever it is named.
    #[test]
    fn two_devices_with_one_hostname_are_two_places() {
        let c = db();
        open_run(&c, "col-s", "p1", "192.0.2.21", false, None, "live").unwrap();
        for (dev, host) in [("dev-x", "192.0.2.21"), ("dev-y", "192.0.2.22")] {
            write_device(
                &c,
                "col-s",
                dev,
                host,
                Some("arista_eos"),
                Some("switch"),
                &[],
                "",
                "Switch#",
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            rows(
                &c,
                "col-s",
                dev,
                1,
                "show_version",
                "show version",
                "device",
                &[json!({"hostname": "Switch", "serial": format!("FAKE-{dev}")})],
                Some(AT),
            );
            rows(
                &c,
                "col-s",
                dev,
                2,
                "show_ip_interface",
                "show ip interface",
                "ip_address",
                &[json!({"interface": "Vlan1", "ip_address": "192.0.2.5/24"})],
                Some(AT),
            );
        }
        cdb::finish_run(&c, "col-s", "done").unwrap();
        let a = build(&c, "col-s", &catalogs(), &secrets()).unwrap();
        let conflicts = &find(&a, "conflicts").rows;
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        assert_eq!(
            conflicts[0].cells[2],
            "Switch (192.0.2.21) Vlan1; Switch (192.0.2.22) Vlan1"
        );
        assert_eq!(
            find(&a, "inventory")
                .rows
                .iter()
                .map(|r| r.cells[0].as_str())
                .collect::<Vec<_>>(),
            ["Switch (192.0.2.21)", "Switch (192.0.2.22)"]
        );
    }

    /// A BGP neighbour's AS is its peer's, not a process of this router;
    /// an OSPF area is an area.
    #[test]
    fn a_peer_as_and_an_area_are_named_as_what_they_are() {
        let c = db();
        open_run(&c, "col-b", "p1", "192.0.2.1", false, None, "live").unwrap();
        write_device(
            &c,
            "col-b",
            "dev-r",
            "192.0.2.1",
            Some("cisco_ios"),
            Some("router"),
            &[],
            "",
            "R1#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        rows(
            &c,
            "col-b",
            "dev-r",
            1,
            "show_bgp",
            "show bgp all summary",
            "routing_neighbor",
            &[
                json!({"proto": "bgp", "neighbor_id": "192.0.2.21", "address": "192.0.2.21", "remote_as": "65001", "state": "Established"}),
                json!({"proto": "bgp", "neighbor_id": "192.0.2.22", "address": "192.0.2.22", "remote_as": "65002", "state": "Established"}),
            ],
            Some(AT),
        );
        rows(
            &c,
            "col-b",
            "dev-r",
            2,
            "show_ospf",
            "show ip ospf neighbor",
            "routing_neighbor",
            &[
                json!({"proto": "ospf", "neighbor_id": "198.51.100.2", "address": "192.0.2.11", "area": "0", "state": "FULL"}),
            ],
            Some(AT),
        );
        cdb::finish_run(&c, "col-b", "done").unwrap();
        let a = build(&c, "col-b", &catalogs(), &secrets()).unwrap();
        let cfg = items(find(&a, "configuration:dev-r"));
        assert!(
            cfg.contains(
                &"Routing protocol: bgp in VRF default: 2 neighbours (peer AS 65001, 65002)"
                    .to_string()
            ),
            "{cfg:?}"
        );
        assert!(
            cfg.contains(
                &"Routing protocol: ospf in VRF default: 1 neighbour (area 0)".to_string()
            ),
            "{cfg:?}"
        );
        assert!(
            !cfg.iter().any(|i| i.starts_with("Routing process")),
            "{cfg:?}"
        );
    }

    /// A table every device was asked for and held nothing in was
    /// collected: its heading does not say it was not.
    #[test]
    fn a_section_every_device_answered_empty_reads_as_found_empty() {
        let c = db();
        a_run(&c, "col-1", "live", "printers");
        for (dev, seq) in [("dev-a", 20), ("dev-b", 20), ("dev-f", 20)] {
            write_log(
                &c,
                "col-1",
                dev,
                seq,
                &line(
                    dev,
                    seq,
                    "show_vrf",
                    "show vrf",
                    &["vrf"],
                    "ok",
                    0,
                    Some(AT),
                ),
            )
            .unwrap();
        }
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        let md = markdown(&a, "Example project", &secrets(), None).unwrap();
        let section = md
            .split("## VRFs")
            .nth(1)
            .unwrap()
            .split("\n## ")
            .next()
            .unwrap();
        assert!(
            section.contains("None found in this run.") && !section.contains("Not collected"),
            "{section}"
        );
    }

    /// The report through the tool, as an assistant calls it: written into
    /// the project's reports folder under a name Corelens chose, with no
    /// model involved, and no argument that names where it goes.
    #[tokio::test]
    async fn write_report_writes_into_the_reports_folder_and_takes_no_path() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        {
            let c = state.db.lock().unwrap();
            // The vault's own login, written into a description.
            a_run(
                &c,
                "col-1",
                "live",
                &format!("lab {}", crate::mcp::fake_device::PASSWORD),
            );
        }
        let emit = |_: &crate::mcp::Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let host = crate::mcp::Host {
            state: &state,
            templates: None,
            ssh_port: 22,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source: crate::mcp::Source::Mcp {
                client: Some("test".into()),
            },
            app: None,
        };
        // The chat is off and no provider is set: the report is whole anyway.
        let out = crate::mcp::execute(&host, "write_report", json!({ "kind": "asbuilt" })).await;
        assert!(!out.is_error, "{}", out.text);
        let (began, _) =
            crate::collection_db::run_began_and_ended(&state.db.lock().unwrap(), "col-1").unwrap();
        let dir = scratch_projects().join("p1").join("reports");
        let path = out
            .text
            .split(" to ")
            .nth(1)
            .unwrap()
            .split(".\n")
            .next()
            .unwrap();
        let path = PathBuf::from(path);
        assert_eq!(path.parent(), Some(dir.as_path()), "{}", out.text);
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with("asbuilt-col-1-") && name.ends_with(".md"),
            "{name}"
        );
        let md = std::fs::read_to_string(&path).unwrap();
        assert!(
            md.contains("# As-built: Example project")
                && md.contains(&format!(
                    "\n\nCollection run of {} (",
                    crate::mcp::audit::when(began)
                ))
                && !md.contains("Collection run col-1")
                && md.contains("## Citations")
                && !md.contains(crate::mcp::fake_device::PASSWORD),
            "{md}"
        );
        assert!(
            md.contains("| Vlan20 | 203.0.113.1/24 | default |  | lab <removed-by-corelens> |"),
            "{md}"
        );
        assert!(out.text.contains("Devices: 3 (3 reached)"), "{}", out.text);

        for bad in [
            json!({ "kind": "asbuilt", "path": "/tmp/elsewhere.md" }),
            json!({ "kind": "asbuilt", "file": "x.md" }),
            json!({ "kind": "incident" }),
            json!({ "kind": "incident", "investigation": "inv-none" }),
            json!({ "kind": "incident", "investigation": "inv-none", "path": "/tmp/elsewhere.md" }),
            json!({ "kind": "asbuilt", "run": "col-other" }),
            json!({ "kind": "asbuilt", "run": 42 }),
            json!({ "kind": "asbuilt", "run": "  " }),
        ] {
            let refused = crate::mcp::execute(&host, "write_report", bad.clone()).await;
            assert!(refused.is_error, "{bad}: {}", refused.text);
        }
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "only the one report was written"
        );
        let schema = (corelens_mcp::tools::find("write_report").unwrap().schema)();
        let props: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
        assert_eq!(
            props,
            ["firewall", "investigation", "kind", "map", "run", "to"]
        );
        assert_eq!(schema["additionalProperties"], false);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
