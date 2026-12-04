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
//! here asks a device or a model, so the report is whole with the
//! assistant off.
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
const READS: &[&str] = &["device", "ha_pair", "ip_address", "interface", "vrf", "fhrp", "routing_neighbor", "route", "vlan", "trunk", "acl", "nat_rule", "fw_policy"];

/// The tables a device's configuration summary rests on, in its order.
const CONFIG_TABLES: &[&str] = &["routing_neighbor", "route", "vlan", "trunk", "acl", "nat_rule", "fw_policy"];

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
    row.get(col).and_then(Value::as_str).map(cell_text).unwrap_or_default()
}

struct Dev {
    id: String,
    label: String,
    os: Option<String>,
    role: Option<String>,
    reached: bool,
}

struct Ctx<'a> {
    conn: &'a Connection,
    run: &'a cdb::RunSummary,
    catalogs: &'a [corelens_catalog::Catalog],
    devices: Vec<Dev>,
    tables: BTreeMap<&'static str, Vec<Value>>,
}

impl Ctx<'_> {
    fn rows(&self, table: &str, device: &str) -> Vec<&Value> {
        self.tables.get(table).map(|rows| rows.iter().filter(|r| r.get("_device").and_then(Value::as_str) == Some(device)).collect()).unwrap_or_default()
    }

    fn cite(&self, table: &str, row: &Value) -> Option<Cite> {
        cite::row_cite(&self.run.id, &self.run.source, self.run.started_ms, table, row)
    }

    fn cites<'r>(&self, table: &str, rows: impl IntoIterator<Item = &'r Value>) -> Vec<Cite> {
        rows.into_iter().filter_map(|r| self.cite(table, r)).collect()
    }

    /// One cite per command log line among `rows`: what a count rests on.
    fn per_command<'r>(&self, table: &str, rows: impl IntoIterator<Item = &'r Value>) -> Vec<Cite> {
        let mut seen = BTreeSet::new();
        rows.into_iter().filter(|r| seen.insert(r.get("_seq").and_then(Value::as_i64).unwrap_or(0))).filter_map(|r| self.cite(table, r)).collect()
    }

    /// Why `table` holds nothing for `dev`; `None` when it holds rows.
    fn gap(&self, dev: &Dev, table: &str) -> Result<Option<Gap>, String> {
        Ok(match cite::coverage(self.conn, &self.run.id, &dev.id, table, self.catalogs)? {
            Coverage::Collected { .. } => None,
            coverage => Some(Gap { device: dev.label.clone(), table: table.to_string(), coverage }),
        })
    }

    fn label_of(&self, device: &str) -> String {
        self.devices.iter().find(|d| d.id == device).map(|d| d.label.clone()).unwrap_or_else(|| device.to_string())
    }
}

fn part(key: String, group: Group, title: String, device: Option<String>, columns: &[&str]) -> Part {
    Part { key, group, title, device, columns: columns.iter().map(|c| (*c).to_string()).collect(), rows: Vec::new(), gaps: Vec::new(), withheld: false }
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
        v if v.eq_ignore_ascii_case("global") || v.eq_ignore_ascii_case("default") => "default".into(),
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
    let len_text = inline.filter(|l| !l.is_empty()).unwrap_or(prefixlen.trim()).trim_start_matches('/');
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
            let mask = if len == 0 { 0 } else { u32::MAX << (32 - u32::from(len)) };
            IpAddr::V4((u32::from(a) & mask).into())
        }
        IpAddr::V6(a) => {
            let mask = if len == 0 { 0 } else { u128::MAX << (128 - u32::from(len)) };
            IpAddr::V6((u128::from(a) & mask).into())
        }
    }
}

fn is_virtual(kind: &str) -> bool {
    let k = kind.to_ascii_lowercase();
    ["virtual", "vip", "anycast", "hsrp", "vrrp", "glbp"].iter().any(|w| k.contains(w))
}

fn is_link_local(addr: IpAddr) -> bool {
    match addr {
        IpAddr::V4(a) => a.is_link_local(),
        IpAddr::V6(a) => (a.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// A network in a VRF: the VRF, the network address and its length.
type Net = (String, IpAddr, u8);

/// One address a device holds, read from its row.
struct Held<'r> {
    device: String,
    interface: String,
    vrf: String,
    addr: IpAddr,
    len: u8,
    kind: String,
    row: &'r Value,
}

fn inventory(c: &Ctx) -> Result<Vec<Part>, String> {
    let mut inv = part("inventory".into(), Group::Inventory, "Inventory".into(), None, &["Device", "Hostname", "Vendor", "Model", "Serial", "OS version", "Management IP", "Role", "Platform"]);
    let mut ha = part("membership".into(), Group::Inventory, "HA and stack membership".into(), None, &["Device", "Kind", "Member", "Role", "Model", "Serial", "Peer link"]);
    for d in &c.devices {
        let rows = c.rows("device", &d.id);
        for r in &rows {
            let cells = vec![
                d.label.clone(),
                val(r, "hostname"),
                val(r, "vendor"),
                val(r, "model"),
                val(r, "serial"),
                val(r, "os_version"),
                val(r, "mgmt_ip"),
                d.role.as_deref().map(cell_text).unwrap_or_default(),
                d.os.as_deref().map(cell_text).unwrap_or_default(),
            ];
            push(&mut inv, cells, c.cites("device", [*r]));
        }
        inv.gaps.extend(c.gap(d, "device")?);
        for r in c.rows("ha_pair", &d.id) {
            let cells = vec![d.label.clone(), val(r, "kind"), val(r, "member"), val(r, "role"), val(r, "model"), val(r, "serial"), val(r, "peer_link")];
            push(&mut ha, cells, c.cites("ha_pair", [r]));
        }
        ha.gaps.extend(c.gap(d, "ha_pair")?);
    }
    Ok(vec![inv, ha])
}

fn addressing(c: &Ctx, totals: &mut Totals) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut held: Vec<Held> = Vec::new();
    for d in &c.devices {
        let mut p = part(format!("addresses:{}", d.id), Group::Addressing, format!("Addresses: {}", d.label), Some(d.label.clone()), &["Interface", "Address", "VRF", "Kind", "Description"]);
        let interfaces = c.rows("interface", &d.id);
        for r in c.rows("ip_address", &d.id) {
            let iface = val(r, "interface");
            let key = corelens_topology::ifname::key(&iface);
            let described = interfaces.iter().find(|i| i.get("name").and_then(Value::as_str).is_some_and(|n| corelens_topology::ifname::key(n) == key)).filter(|i| !val(i, "descr").is_empty());
            let address = match (val(r, "ip"), val(r, "prefixlen")) {
                (ip, len) if len.is_empty() || ip.contains('/') => ip,
                (ip, len) => format!("{ip}/{}", len.trim_start_matches('/')),
            };
            let mut cites = c.cites("ip_address", [r]);
            cites.extend(described.and_then(|i| c.cite("interface", i)));
            let cells = vec![iface.clone(), address, vrf_name(&val(r, "vrf")), val(r, "kind"), described.map(|i| val(i, "descr")).unwrap_or_default()];
            push(&mut p, cells, cites);
            totals.addresses += 1;
            if let Some((addr, len)) = address_of(&val(r, "ip"), &val(r, "prefixlen")) {
                held.push(Held { device: d.label.clone(), interface: iface, vrf: vrf_name(&val(r, "vrf")), addr, len, kind: val(r, "kind"), row: r });
            }
        }
        p.gaps.extend(c.gap(d, "ip_address")?);
        parts.push(p);
    }

    // Subnets: the networks the addresses make, per VRF.
    let mut subnets = part("subnets".into(), Group::Addressing, "Subnets".into(), None, &["Subnet", "VRF", "Members"]);
    let mut by_net: BTreeMap<Net, Vec<&Held>> = BTreeMap::new();
    for h in &held {
        by_net.entry((h.vrf.clone(), network(h.addr, h.len), h.len)).or_default().push(h);
    }
    for ((vrf, net, len), members) in &by_net {
        let names: Vec<String> = members.iter().map(|m| format!("{} {} {}", m.device, m.interface, m.addr)).collect();
        push(&mut subnets, vec![format!("{net}/{len}"), vrf.clone(), names.join("; ")], c.cites("ip_address", members.iter().map(|m| m.row)));
    }
    totals.subnets = subnets.rows.len();

    // Conflicts: one address on two interfaces, and one network written
    // with two prefix lengths.
    let mut conflicts = part("conflicts".into(), Group::Addressing, "Address conflicts".into(), None, &["Address", "VRF", "Where", "Problem"]);
    let mut by_addr: BTreeMap<(String, IpAddr), Vec<&Held>> = BTreeMap::new();
    for h in held.iter().filter(|h| !is_virtual(&h.kind) && !is_link_local(h.addr)) {
        by_addr.entry((h.vrf.clone(), h.addr)).or_default().push(h);
    }
    for ((vrf, addr), on) in &by_addr {
        let places: BTreeSet<(String, String)> = on.iter().map(|h| (h.device.clone(), corelens_topology::ifname::key(&h.interface))).collect();
        if places.len() < 2 {
            continue;
        }
        let names: Vec<String> = on.iter().map(|h| format!("{} {}", h.device, h.interface)).collect();
        push(&mut conflicts, vec![addr.to_string(), vrf.clone(), names.join("; "), format!("the same address on {} interfaces", places.len())], c.cites("ip_address", on.iter().map(|h| h.row)));
    }
    let nets: Vec<(&Net, &Vec<&Held>)> = by_net.iter().filter(|((_, a, l), _)| *l < if a.is_ipv4() { 32 } else { 128 }).collect();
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
            let names: Vec<String> = all.iter().map(|h| format!("{} {} {}/{}", h.device, h.interface, h.addr, h.len)).collect();
            push(
                &mut conflicts,
                vec![format!("{}/{shorter}", network(*net, shorter)), vrf.clone(), names.join("; "), format!("one network with prefix lengths /{len} and /{len2}")],
                c.cites("ip_address", all.iter().map(|h| h.row)),
            );
        }
    }
    totals.conflicts = conflicts.rows.len();

    let mut vrfs = part("vrfs".into(), Group::Addressing, "VRFs".into(), None, &["Device", "VRF", "RD", "Import", "Export", "Interfaces"]);
    let mut fhrp = part("fhrp".into(), Group::Addressing, "Gateway redundancy".into(), None, &["Device", "Protocol", "Group", "Interface", "Virtual IP", "Priority", "State", "Peer"]);
    for d in &c.devices {
        for r in c.rows("vrf", &d.id) {
            push(&mut vrfs, vec![d.label.clone(), val(r, "name"), val(r, "rd"), val(r, "rt_import"), val(r, "rt_export"), val(r, "interfaces")], c.cites("vrf", [r]));
        }
        vrfs.gaps.extend(c.gap(d, "vrf")?);
        for r in c.rows("fhrp", &d.id) {
            push(&mut fhrp, vec![d.label.clone(), val(r, "proto"), val(r, "group"), val(r, "interface"), val(r, "vip"), val(r, "prio"), val(r, "state"), val(r, "peer_ip")], c.cites("fhrp", [r]));
        }
        fhrp.gaps.extend(c.gap(d, "fhrp")?);
    }
    parts.extend([subnets, conflicts, vrfs, fhrp]);
    Ok(parts)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn configuration(c: &Ctx) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    for d in &c.devices {
        let mut p = part(format!("configuration:{}", d.id), Group::Configuration, format!("Configuration: {}", d.label), Some(d.label.clone()), &["Item", "Detail"]);
        let neighbours = c.rows("routing_neighbor", &d.id);
        let mut processes: BTreeMap<(String, String, String), Vec<&Value>> = BTreeMap::new();
        for r in &neighbours {
            processes.entry((val(r, "proto"), vrf_name(&val(r, "vrf")), val(r, "area_or_as"))).or_default().push(*r);
        }
        for ((proto, vrf, area), rows) in &processes {
            let area = if area.is_empty() { String::new() } else { format!(" {area}") };
            push(&mut p, vec!["Routing process".into(), format!("{proto}{area} in VRF {vrf}: {}", plural(rows.len(), "neighbour", "neighbours"))], c.cites("routing_neighbor", rows.iter().copied()));
        }
        for r in &neighbours {
            let id = val(r, "neighbor_id");
            let id = if id.is_empty() { String::new() } else { format!(" (router id {id})") };
            let on = val(r, "local_if");
            let on = if on.is_empty() { String::new() } else { format!(" on {on}") };
            push(&mut p, vec!["Routing neighbour".into(), format!("{} {}{id}{on}, {}", val(r, "proto"), val(r, "neighbor_ip"), val(r, "state"))], c.cites("routing_neighbor", [*r]));
        }
        let routes = c.rows("route", &d.id);
        let mut by_vrf: BTreeMap<String, (BTreeMap<String, usize>, Vec<&Value>)> = BTreeMap::new();
        for r in &routes {
            let e = by_vrf.entry(vrf_name(&val(r, "vrf"))).or_default();
            let proto = val(r, "proto");
            *e.0.entry(if proto.is_empty() { "unnamed".into() } else { proto }).or_default() += 1;
            e.1.push(*r);
        }
        for (vrf, (protos, rows)) in &by_vrf {
            let counts: Vec<String> = protos.iter().map(|(p, n)| format!("{p} {n}")).collect();
            push(&mut p, vec!["Routes".into(), format!("VRF {vrf}: {} ({})", plural(rows.len(), "route", "routes"), counts.join(", "))], c.per_command("route", rows.iter().copied()));
        }
        for r in c.rows("vlan", &d.id) {
            let name = val(r, "name");
            let state = val(r, "state");
            let state = if state.is_empty() { String::new() } else { format!(" ({state})") };
            push(&mut p, vec!["VLAN".into(), format!("{} {name}{state}", val(r, "vlan_id")).replace("  ", " ")], c.cites("vlan", [r]));
        }
        for r in c.rows("trunk", &d.id) {
            let mut detail = vec![val(r, "interface")];
            for (label, col) in [("native", "native_vlan"), ("allowed", "allowed_vlans"), ("active", "active_vlans"), ("forwarding", "forwarding_vlans")] {
                let v = val(r, col);
                if !v.is_empty() {
                    detail.push(format!("{label} {v}"));
                }
            }
            push(&mut p, vec!["Trunk".into(), detail.join("; ")], c.cites("trunk", [r]));
        }
        let acl = c.rows("acl", &d.id);
        if !acl.is_empty() {
            let lists: BTreeSet<String> = acl.iter().map(|r| val(r, "name")).collect();
            push(&mut p, vec!["Access lists".into(), format!("{}, {}", plural(lists.len(), "list", "lists"), plural(acl.len(), "rule", "rules"))], c.per_command("acl", acl.iter().copied()));
        }
        let nat = c.rows("nat_rule", &d.id);
        if !nat.is_empty() {
            push(&mut p, vec!["NAT rules".into(), plural(nat.len(), "rule", "rules")], c.per_command("nat_rule", nat.iter().copied()));
        }
        let policies = c.rows("fw_policy", &d.id);
        if !policies.is_empty() {
            let disabled = policies.iter().filter(|r| matches!(val(r, "enabled").to_ascii_lowercase().as_str(), "no" | "false" | "disabled" | "disable" | "0")).count();
            let detail = if disabled > 0 { format!("{}, {disabled} disabled", plural(policies.len(), "policy", "policies")) } else { plural(policies.len(), "policy", "policies") };
            push(&mut p, vec!["Firewall policies".into(), detail], c.per_command("fw_policy", policies.iter().copied()));
        }
        for t in CONFIG_TABLES {
            p.gaps.extend(c.gap(d, t)?);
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
    match c {
        Coverage::Collected { rows } => format!("{rows} collected"),
        Coverage::RanEmpty { command, at, at_kind } => format!("none found by `{command}` at {}", when(*at, *at_kind)),
        Coverage::Failed { command, status, error } => format!("`{command}` failed ({status}){}", error.as_deref().map(|e| format!(": {e}")).unwrap_or_default()),
        Coverage::NotRun { command, status, reason } => {
            let what = match status.as_str() {
                "skipped" => "skipped",
                "refused" => "refused by the read-only allowlist",
                "unsupported" => "not supported by the device",
                "planSkipped" => "left out of the plan",
                "notSent" => "planned, and the run ended before it was sent",
                "notCaptured" => "not among the imported files",
                "deviceFailed" => "the device was not collected",
                other => other,
            };
            let cmd = command.as_deref().map(|c| format!("`{c}` ")).unwrap_or_default();
            format!("not asked: {cmd}{what}{}", reason.as_deref().map(|r| format!(" ({r})")).unwrap_or_default())
        }
        Coverage::NotPlanned => "not collected: no command collects it on this platform".into(),
    }
}

fn escape(cell: &str) -> String {
    cell.replace('|', "\\|")
}

/// A part's body as Markdown, without its heading.
fn body(p: &Part) -> String {
    let mut out = String::new();
    if p.rows.is_empty() {
        out.push_str(if p.gaps.is_empty() { "None in this run.\n" } else { "Not collected in this run.\n" });
    } else {
        out.push_str(&format!("| {} | Evidence |\n", p.columns.join(" | ")));
        out.push_str(&format!("|{}---|\n", "---|".repeat(p.columns.len())));
        for r in &p.rows {
            let cells: Vec<String> = r.cells.iter().map(|c| escape(c)).collect();
            let handles: Vec<String> = r.cites.iter().map(|c| format!("`{}`", c.handle)).collect();
            out.push_str(&format!("| {} | {} |\n", cells.join(" | "), handles.join(" ")));
        }
    }
    if !p.gaps.is_empty() {
        out.push_str("\nWhat this run does not show, and why:\n\n");
        for g in &p.gaps {
            out.push_str(&format!("- {}, {}: {}\n", g.device, table_label(&g.table), coverage_text(&g.coverage)));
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
            Coverage::NotRun { command, reason, .. } => {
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
    let refs: Vec<(&str, &str)> = bodies.iter().map(|(t, b)| (t.as_str(), b.as_str())).collect();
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
    let mut p = part("citations".into(), Group::Citations, "Citations".into(), None, &["Device", "Command", "Log line", "When"]);
    let mut seen: BTreeMap<String, Cite> = BTreeMap::new();
    for r in parts.iter().flat_map(|p| &p.rows) {
        for cite in &r.cites {
            seen.entry(cite.handle.clone()).or_insert_with(|| cite.clone());
        }
    }
    for cite in seen.into_values() {
        let line = cite.seq.map(|s| s.to_string()).unwrap_or_default();
        let cells = vec![c.label_of(&cite.device), cite.command.clone().unwrap_or_default(), line, when(cite.at, cite.at_kind)];
        push(&mut p, cells, vec![cite]);
    }
    p
}

/// The as-built of `run_id`. Reads only what the run collected.
pub fn build(conn: &Connection, run_id: &str, catalogs: &[corelens_catalog::Catalog], secrets: &Secrets) -> Result<AsBuilt, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let project = cdb::run_project(conn, run_id).map_err(err)?.ok_or("That collection run no longer exists.")?;
    let run = cdb::list_runs(conn, &project).map_err(err)?.into_iter().find(|r| r.id == run_id).ok_or("That collection run no longer exists.")?;
    let mut tables = BTreeMap::new();
    for t in READS {
        tables.insert(*t, cdb::read_table(conn, run_id, t, None).map_err(err)?);
    }
    let hostname_of = |id: &str| tables["device"].iter().filter(|r| r.get("_device").and_then(Value::as_str) == Some(id)).find_map(|r| r.get("hostname").and_then(Value::as_str).map(cell_text).filter(|h| !h.is_empty()));
    let mut devices: Vec<Dev> = cdb::list_devices(conn, run_id)
        .map_err(err)?
        .into_iter()
        .map(|d| {
            let from_prompt = crate::mcp::project::hostname_from_prompt(&d.prompt);
            let label = hostname_of(&d.device_id).or_else(|| Some(cell_text(&from_prompt)).filter(|h| !h.is_empty())).unwrap_or_else(|| cell_text(&d.host));
            Dev { id: d.device_id, label, os: d.os, role: d.role, reached: d.failure.is_none() }
        })
        .collect();
    devices.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    let at_kind = if run.source == "import" { AtKind::Import } else { AtKind::Reply };
    let ctx = Ctx { conn, run: &run, catalogs, devices, tables };
    let mut totals = Totals { devices: ctx.devices.len(), reached: ctx.devices.iter().filter(|d| d.reached).count(), ..Default::default() };
    let mut parts = inventory(&ctx)?;
    parts.extend(addressing(&ctx, &mut totals)?);
    parts.extend(configuration(&ctx)?);
    gate_parts(&mut parts, secrets);
    let mut cited = citations(&parts, &ctx);
    gate_parts(std::slice::from_mut(&mut cited), secrets);
    parts.push(cited);
    totals.gaps = parts.iter().map(|p| p.gaps.len()).sum();
    totals.withheld = parts.iter().filter(|p| p.withheld).count();
    let info = RunInfo { id: run.id.clone(), source: run.source.clone(), seed: run.seed.clone(), started_ms: run.started_ms, finished_ms: run.finished_ms, status: run.status.clone(), at_kind };
    Ok(AsBuilt { run: info, parts, totals })
}

/// The as-built as a Markdown document, gated whole.
pub fn markdown(a: &AsBuilt, project_name: &str, secrets: &Secrets) -> Result<String, String> {
    let how = if a.run.source == "import" { "imported from files".to_string() } else { format!("collected live from {}", a.run.seed) };
    let finished = a.run.finished_ms.map(|f| format!(", finished {}", crate::mcp::audit::when(f))).unwrap_or_default();
    let times = match a.run.at_kind {
        AtKind::Reply => "Each time is Corelens's clock when the device's reply arrived.",
        AtKind::Import => "A capture file does not say when the device answered, so each time is when the files were imported.",
    };
    let mut out = format!(
        "# As-built: {}\n\nCollection run {} ({how}), started {}{finished}, status {}.\n\n\
         Corelens wrote this from what the run collected. No device was asked and no model wrote any of it. \
         Each row names the facts it rests on by their evidence handles (ev:...); the Citations section gives each handle's device, \
         the command as sent, its command log line and its time, and Corelens opens a handle to show the row and the reply. {times} \
         Passwords, keys and community strings are removed; a section that still looked as if it held one is withheld.\n\n",
        cell_text(project_name),
        a.run.id,
        crate::mcp::audit::when(a.run.started_ms),
        a.run.status,
    );
    for p in &a.parts {
        out.push_str(&format!("## {}\n\n", p.title));
        if p.withheld {
            out.push_str(&format!("withheld: {} held something that looks like a secret\n\n", p.title));
        } else {
            out.push_str(&body(p));
            out.push('\n');
        }
    }
    redact::gate(&out, secrets).map_err(|_| "The as-built still looked as if it held a secret after every section was cleaned, so it was not written.".to_string())
}

/// Where the open project's reports are written.
fn reports_dir(project: &str) -> PathBuf {
    #[cfg(test)]
    {
        tests::scratch_projects().join(project).join("reports")
    }
    #[cfg(not(test))]
    {
        crate::db::project_dir(project).join("reports")
    }
}

/// Writes `text` into `dir` under a name Corelens chooses from the run and
/// the time, never over another report.
fn write_file(dir: &Path, run_id: &str, text: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("The reports folder could not be made: {e}"))?;
    let safe: String = run_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let stamp = crate::mcp::audit::when(crate::db::now_ms()).replace([' ', ':'], "-").trim_end_matches("-UTC").to_string();
    for n in 1..1000 {
        let suffix = if n == 1 { String::new() } else { format!("-{n}") };
        let path = dir.join(format!("asbuilt-{safe}-{stamp}{suffix}.md"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(text.as_bytes()).map_err(|e| format!("The report could not be written: {e}"))?;
                crate::db::owner_only(&path);
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("The report could not be written: {e}")),
        }
    }
    Err("The reports folder already holds a report of this run for every name tried.".into())
}

fn catalogs(app: Option<&tauri::AppHandle>) -> Result<Vec<corelens_catalog::Catalog>, String> {
    let dir = match app {
        Some(app) => crate::collection::catalog_dir(app)?,
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/catalog"),
    };
    corelens_catalog::load_dir(&dir).map_err(|e| format!("The discovery catalogs could not be read: {e}"))
}

/// `write_report`: writes the open project's as-built of a run (the newest
/// when none is named) as Markdown into the project's reports folder,
/// under a name Corelens chooses, and says where and what it holds.
pub(crate) fn report_tool(host: &crate::mcp::Host<'_>, project: &str, args: &Value) -> Result<String, String> {
    let obj = args.as_object().ok_or("write_report takes an object of arguments: kind, and run if not the newest.")?;
    if let Some(k) = obj.keys().find(|k| !matches!(k.as_str(), "kind" | "run")) {
        return Err(format!("write_report takes kind and run only, not {k}. Corelens chooses where the report goes (the open project's reports folder) and its name."));
    }
    match obj.get("kind").and_then(Value::as_str) {
        Some("asbuilt") => {}
        Some(other) => return Err(format!("write_report cannot write a {other} report; the kinds are: asbuilt.")),
        None => return Err("write_report needs kind: asbuilt.".into()),
    }
    let run_id = match obj.get("run").and_then(Value::as_str).map(str::trim).filter(|r| !r.is_empty()) {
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
        let name = crate::db::load_project(&conn, project).map_err(|e| e.to_string())?.map(|p| p.meta.name).unwrap_or_default();
        let asbuilt = build(&conn, &run_id, &catalogs, &secrets)?;
        let text = markdown(&asbuilt, &name, &secrets)?;
        (asbuilt, text)
    };
    let path = write_file(&reports_dir(project), &run_id, &text)?;
    let t = &asbuilt.totals;
    let how = if asbuilt.run.source == "import" { "imported from files" } else { "collected live" };
    Ok(format!(
        "Wrote the as-built of collection run {run_id} ({how}) to {}.\n\
         Devices: {} ({} reached). Addresses: {} in {} subnets; conflicts: {}.\n\
         Tables a device holds nothing in, each with the reason: {}. Sections withheld because they still looked as if they held a secret: {}.\n\
         Every row names its evidence handle; the report's Citations section gives each one's command and time. No model wrote any of it.",
        path.display(),
        t.devices,
        t.reached,
        t.addresses,
        t.subnets,
        t.conflicts,
        t.gaps,
        t.withheld
    ))
}

/// The as-built of one of the open project's runs, for the report.
#[tauri::command(async)]
pub fn asbuilt_data(app: tauri::AppHandle, state: State<'_, AppState>, run_id: String) -> Result<AsBuilt, String> {
    let catalogs = catalogs(Some(&app))?;
    let secrets = crate::mcp::vault_secrets(&state);
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let project = cdb::run_project(&conn, run_id.trim()).map_err(|e| e.to_string())?.ok_or("That collection run no longer exists.")?;
    crate::commands::not_another_project(&state, &project)?;
    build(&conn, run_id.trim(), &catalogs, &secrets)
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
        DIR.get_or_init(|| std::env::temp_dir().join(format!("cv-asbuilt-{}", std::process::id()))).clone()
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        conn.execute("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'P', 0, 0)", []).unwrap();
        conn
    }

    #[allow(clippy::too_many_arguments)] // one command log line, as written
    fn line(device: &str, seq: i64, step: &str, cmd: &str, feeds: &[&str], status: &str, rows: i64, at: Option<i64>) -> LogEntry {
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
    fn rows(c: &Connection, run: &str, dev: &str, seq: i64, step: &str, cmd: &str, table: &str, values: &[serde_json::Value], at: Option<i64>) {
        write_log(c, run, dev, seq, &line(dev, seq, step, cmd, &[table], "ok", values.len() as i64, at)).unwrap();
        for v in values {
            write_row(c, run, dev, Source { step_id: step, seq, ran_at: at }, &normalise(table, v)).unwrap();
        }
    }

    const AT: i64 = 1_796_000_000_000;

    /// Two switches and a firewall. SW-A and SW-B share 192.0.2.0/24 and
    /// both claim 192.0.2.10; FW-1 has a /25 inside it. SW-B's ARP-only
    /// plan leaves its VLANs asked and empty; FW-1 failed its trunk
    /// command. Every value is a documentation address or a fake.
    fn a_run(c: &Connection, run: &str, source: &str, descr_b: &str) {
        open_run(c, run, "p1", "192.0.2.1", false, None, source).unwrap();
        let at = |n: i64| (source != "import").then_some(AT + n);
        for (dev, host, os, role, name) in [("dev-a", "192.0.2.1", "cisco_ios", "switch", "SW-A"), ("dev-b", "192.0.2.2", "cisco_ios", "switch", "SW-B"), ("dev-f", "192.0.2.3", "cisco_asa", "firewall", "FW-1")] {
            write_device(c, run, dev, host, Some(os), Some(role), &[], "", &format!("{name}#"), None, &[], None, &[], None).unwrap();
            rows(c, run, dev, 1, "show_version", "show version", "device", &[json!({"hostname": name, "serial": format!("FAKE-{name}"), "hardware": "FAKE-MODEL", "version": "17.9.4a"})], at(1));
        }
        rows(c, run, "dev-a", 2, "show_ip_interface", "show ip interface", "ip_address", &[json!({"interface": "Vlan10", "ip_address": "192.0.2.10", "prefix_length": "24"}), json!({"interface": "Loopback0", "ip_address": "198.51.100.1", "prefix_length": "32"})], at(2));
        rows(c, run, "dev-a", 3, "show_interfaces", "show interfaces", "interface", &[json!({"interface": "Vlan10", "description": "users fixture-pass-0001"})], at(3));
        rows(c, run, "dev-a", 4, "show_vlan", "show vlan brief", "vlan", &[json!({"vlan_id": "10", "name": "USERS", "status": "active"})], at(4));
        rows(c, run, "dev-a", 5, "show_ip_ospf_neighbor", "show ip ospf neighbor", "routing_neighbor", &[json!({"neighbor_id": "198.51.100.2", "address": "192.0.2.11", "interface": "Vlan10", "state": "FULL", "proto": "ospf", "area": "0"})], at(5));
        rows(c, run, "dev-a", 6, "show_interfaces_trunk", "show interfaces trunk", "trunk", &[json!({"interface": "Po13", "native_vlan": "1", "allowed_vlans": "10,20"})], at(6));
        rows(c, run, "dev-b", 2, "show_ip_interface", "show ip interface", "ip_address", &[json!({"interface": "Vlan10", "ip_address": "192.0.2.10", "prefix_length": "24"}), json!({"interface": "Vlan20", "ip_address": "203.0.113.1", "prefix_length": "24"})], at(2));
        rows(c, run, "dev-b", 3, "show_interfaces", "show interfaces", "interface", &[json!({"interface": "Vlan20", "description": descr_b})], at(3));
        write_log(c, run, "dev-b", 4, &line("dev-b", 4, "show_vlan", "show vlan brief", &["vlan"], "ok", 0, at(4))).unwrap();
        rows(c, run, "dev-f", 2, "show_interface_ip", "show interface ip brief", "ip_address", &[json!({"interface": "inside", "ip_address": "192.0.2.129", "prefix_length": "25"})], at(2));
        rows(c, run, "dev-f", 3, "show_access_list", "show access-list", "acl", &[json!({"name": "OUTSIDE_IN", "seq": "1", "action": "permit"}), json!({"name": "OUTSIDE_IN", "seq": "2", "action": "deny"}), json!({"name": "INSIDE_IN", "seq": "1", "action": "permit"})], at(3));
        let mut failed = line("dev-f", 4, "show_trunk", "show interface trunk", &["trunk"], "timeout", 0, at(4));
        failed.error = Some("no reply in 30 s".into());
        write_log(c, run, "dev-f", 4, &failed).unwrap();
        cdb::finish_run(c, run, "done").unwrap();
    }

    fn catalogs() -> Vec<corelens_catalog::Catalog> {
        super::catalogs(None).unwrap()
    }

    fn secrets() -> Secrets {
        Secrets::new(vec!["fixture-pass-0001".into()])
    }

    fn find<'a>(a: &'a AsBuilt, key: &str) -> &'a Part {
        a.parts.iter().find(|p| p.key == key).unwrap_or_else(|| panic!("no part {key}: {:?}", a.parts.iter().map(|p| &p.key).collect::<Vec<_>>()))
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
                assert!(!r.cites.is_empty(), "{} has a row citing nothing: {:?}", p.key, r.cells);
                for cite in &r.cites {
                    let cite::Resolved::Found { cite: resolved, .. } = cite::resolve(&c, "p1", &cite.handle).unwrap() else { panic!("{} does not resolve", cite.handle) };
                    assert_eq!(*resolved, *cite, "{}", p.key);
                    assert!(cite.command.is_some() && cite.at.is_some(), "{cite:?}");
                }
            }
        }
        assert!(rows > 15, "{rows}");
        let inv = find(&a, "inventory");
        assert_eq!(inv.rows.iter().map(|r| r.cells[0].as_str()).collect::<Vec<_>>(), ["FW-1", "SW-A", "SW-B"]);
        let cfg = find(&a, "configuration:dev-a");
        let items: Vec<String> = cfg.rows.iter().map(|r| format!("{}: {}", r.cells[0], r.cells[1])).collect();
        for want in ["Routing process: ospf 0 in VRF default: 1 neighbour", "Routing neighbour: ospf 192.0.2.11 (router id 198.51.100.2) on Vlan10, FULL", "VLAN: 10 USERS (active)", "Trunk: Po13; native 1; allowed 10,20"] {
            assert!(items.iter().any(|i| i == want), "{want} in {items:?}");
        }
        let fw = find(&a, "configuration:dev-f");
        let acl = fw.rows.iter().find(|r| r.cells[0] == "Access lists").unwrap();
        assert_eq!(acl.cells[1], "2 lists, 3 rules");
        assert_eq!(acl.cites.len(), 1, "a count cites each command it was read from once");
        let cited = find(&a, "citations");
        assert!(cited.rows.iter().any(|r| r.cells[1] == "show ip ospf neighbor" && r.cells[2] == "5" && r.cites[0].handle.starts_with("ev:col-1/dev-a/5/routing_neighbor/")), "{:?}", cited.rows);
    }

    #[test]
    fn subnets_and_conflicts_come_from_the_addresses() {
        let c = db();
        a_run(&c, "col-1", "live", "printers");
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        let subnets: Vec<&str> = find(&a, "subnets").rows.iter().map(|r| r.cells[0].as_str()).collect();
        assert_eq!(subnets, ["192.0.2.0/24", "192.0.2.128/25", "198.51.100.1/32", "203.0.113.0/24"]);
        let shared = &find(&a, "subnets").rows[0];
        assert_eq!(shared.cells[2], "SW-A Vlan10 192.0.2.10; SW-B Vlan10 192.0.2.10");
        assert_eq!(shared.cites.len(), 2);
        let conflicts: Vec<(String, String)> = find(&a, "conflicts").rows.iter().map(|r| (r.cells[0].clone(), r.cells[3].clone())).collect();
        assert_eq!(conflicts, [("192.0.2.10".to_string(), "the same address on 2 interfaces".to_string()), ("192.0.2.0/24".to_string(), "one network with prefix lengths /24 and /25".to_string())]);
        assert_eq!((a.totals.addresses, a.totals.subnets, a.totals.conflicts), (5, 4, 2));
    }

    #[test]
    fn a_table_with_nothing_in_it_says_why() {
        let c = db();
        a_run(&c, "col-1", "live", "printers");
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        let gap = |key: &str, table: &str| find(&a, key).gaps.iter().find(|g| g.table == table).map(|g| g.coverage.clone());
        assert!(matches!(gap("configuration:dev-b", "vlan"), Some(Coverage::RanEmpty { command, .. }) if command == "show vlan brief"));
        assert!(matches!(gap("configuration:dev-f", "trunk"), Some(Coverage::Failed { status, .. }) if status == "timeout"));
        assert!(gap("configuration:dev-a", "vlan").is_none(), "a collected table is not a gap");
        // Nothing fed the FHRP table on any device: a section with no rows says it was not collected.
        let fhrp = find(&a, "fhrp");
        assert!(fhrp.rows.is_empty() && fhrp.gaps.len() == 3, "{fhrp:?}");
        let md = markdown(&a, "Example project", &secrets()).unwrap();
        let section = md.split("## Gateway redundancy").nth(1).unwrap().split("\n## ").next().unwrap();
        assert!(section.contains("Not collected in this run."), "{section}");
        assert!(section.contains("- SW-A, gateway redundancy: "), "{section}");
        let vlan_b = md.split("## Configuration: SW-B").nth(1).unwrap().split("\n## ").next().unwrap();
        assert!(vlan_b.contains("- SW-B, VLANs: none found by `show vlan brief` at 2026-"), "{vlan_b}");
        let trunk_f = md.split("## Configuration: FW-1").nth(1).unwrap().split("\n## ").next().unwrap();
        assert!(trunk_f.contains("- FW-1, trunks: `show interface trunk` failed (timeout): no reply in 30 s"), "{trunk_f}");
    }

    #[test]
    fn a_keyword_secret_in_a_description_and_a_vault_value_are_removed() {
        let c = db();
        a_run(&c, "col-1", "live", "snmp-server community fixture-ro-community RO");
        let a = build(&c, "col-1", &catalogs(), &secrets()).unwrap();
        let b = find(&a, "addresses:dev-b");
        assert!(!b.withheld);
        let descr = &b.rows.iter().find(|r| r.cells[0] == "Vlan20").unwrap().cells[4];
        assert_eq!(descr, "snmp-server community <removed-by-corelens> RO");
        let a_descr = &find(&a, "addresses:dev-a").rows.iter().find(|r| r.cells[0] == "Vlan10").unwrap().cells[4];
        assert_eq!(a_descr, "users <removed-by-corelens>");
        let md = markdown(&a, "Example project", &secrets()).unwrap();
        for gone in ["fixture-ro-community", "fixture-pass-0001"] {
            assert!(!md.contains(gone), "{gone} survived");
            assert!(!serde_json::to_string(&a).unwrap().contains(gone), "{gone} survived in the data");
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
        assert!(!find(&a, "addresses:dev-a").withheld && !find(&a, "addresses:dev-a").rows.is_empty());
        assert!(!find(&a, "inventory").withheld && find(&a, "inventory").rows.len() == 3);
        let md = markdown(&a, "Example project", &secrets()).unwrap();
        assert!(md.contains("withheld: Addresses: SW-B held something that looks like a secret"), "{md}");
        assert!(!md.contains("$9$") && !serde_json::to_string(&a).unwrap().contains("$9$"));
        assert!(md.contains("## Addresses: SW-A") && md.contains("| Vlan10 | 192.0.2.10/24 |"), "{md}");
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
        let md = markdown(&a, "Example project", &secrets()).unwrap();
        assert!(md.contains("imported from files") && md.contains("when the files were imported"), "{md}");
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
            a_run(&c, "col-1", "live", &format!("lab {}", crate::mcp::fake_device::PASSWORD));
        }
        let emit = |_: &crate::mcp::Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let host = crate::mcp::Host { state: &state, templates: None, ssh_port: 22, emit: &emit, changes: None, emit_change: &emit_change, source: crate::mcp::Source::Mcp { client: Some("test".into()) }, app: None };
        // The chat is off and no provider is set: the report is whole anyway.
        let out = crate::mcp::execute(&host, "write_report", json!({ "kind": "asbuilt" })).await;
        assert!(!out.is_error, "{}", out.text);
        let dir = scratch_projects().join("p1").join("reports");
        let path = out.text.split(" to ").nth(1).unwrap().split(".\n").next().unwrap();
        let path = PathBuf::from(path);
        assert_eq!(path.parent(), Some(dir.as_path()), "{}", out.text);
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("asbuilt-col-1-") && name.ends_with(".md"), "{name}");
        let md = std::fs::read_to_string(&path).unwrap();
        assert!(md.contains("# As-built: Example project") && md.contains("## Citations") && !md.contains(crate::mcp::fake_device::PASSWORD), "{md}");
        assert!(md.contains("| Vlan20 | 203.0.113.1/24 | default |  | lab <removed-by-corelens> |"), "{md}");
        assert!(out.text.contains("Devices: 3 (3 reached)"), "{}", out.text);

        for bad in [json!({ "kind": "asbuilt", "path": "/tmp/elsewhere.md" }), json!({ "kind": "asbuilt", "file": "x.md" }), json!({ "kind": "incident" }), json!({ "kind": "asbuilt", "run": "col-other" })] {
            let refused = crate::mcp::execute(&host, "write_report", bad.clone()).await;
            assert!(refused.is_error, "{bad}: {}", refused.text);
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "only the one report was written");
        let schema = (corelens_mcp::tools::find("write_report").unwrap().schema)();
        let props: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
        assert_eq!(props, ["kind", "run"]);
        assert_eq!(schema["additionalProperties"], false);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
