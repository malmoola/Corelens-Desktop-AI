//! Connected devices: everything plugged into the switches a collection run
//! read, one row per device, with its name, what it most likely is and why,
//! its port's setup, and whether it is new, moved or gone since the runs
//! before.
//!
//! Read from the project's newest collection run that reached a device. The
//! placing is the topology builder's (which port a MAC is really on, not
//! every uplink it was learned over); the facts around it are the run's
//! own tables: ARP, DHCP snooping and device tracking for addresses, the
//! interface table and the running configuration for the port, `show power
//! inline`, the 802.1X/MAB sessions and the device sensor's cache. The only
//! thing asked of the network is a name: a reverse DNS lookup unless it is
//! turned off, and NetBIOS/mDNS only where it is turned on.
//!
//! The engineer's own word about a device (what it is, its owner, where it
//! is, a note) is kept per project by MAC and wins over the profile.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use corelens_endpoints::{ConnectedDevice, Facts, Neighbour, PortConfig, PortRow, Power, Status};
use corelens_topology::ifname;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::collection_db as cdb;
use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

/// The project setting the engineer's word about each device is kept under.
pub const NOTES_KEY: &str = "connectedDeviceNotes";
/// App settings: reverse DNS for names (on unless `0`), NetBIOS/mDNS (off unless `1`).
pub const DNS_KEY: &str = "connectedDnsNames";
pub const LOCAL_NAMES_KEY: &str = "connectedLocalNames";

const DNS_TIMEOUT_MS: u64 = 1_000;
const LOCAL_TIMEOUT_MS: u64 = 600;
const LOOKUPS_AT_ONCE: usize = 32;
/// The most addresses one listing looks up; a larger estate is named from
/// what the switches said and from the lookups already kept.
const MAX_LOOKUPS: usize = 4_000;
/// How long a looked-up name is kept before it is asked again.
const NAME_KEPT: Duration = Duration::from_secs(30 * 60);

/// The engineer's word about one device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct DeviceNote {
    pub kind: String,
    pub owner: String,
    pub location: String,
    pub notes: String,
}

/// What a listing is narrowed to. Empty means everything.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ConnectedScope {
    /// Switches by name or address.
    pub switches: Vec<String>,
    pub vlans: Vec<String>,
    /// Kind ids or labels: `ip_phone`, `Printer`...
    pub kinds: Vec<String>,
    /// Words that must each appear in the row: name, address, MAC, maker,
    /// kind, switch, port.
    pub text: String,
    /// Only what needs a person's look: unknown or low confidence, a private
    /// MAC, a port that is not known.
    pub needs_review: bool,
    /// Gone devices too (they are always in the workbook's Changes sheet).
    pub include_gone: bool,
}

impl ConnectedScope {
    /// How the scope reads in the workbook's summary.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.switches.is_empty() {
            parts.push(format!("switches {}", self.switches.join(", ")));
        }
        if !self.vlans.is_empty() {
            parts.push(format!("VLANs {}", self.vlans.join(", ")));
        }
        if !self.kinds.is_empty() {
            parts.push(format!("kinds {}", self.kinds.join(", ")));
        }
        if !self.text.trim().is_empty() {
            parts.push(format!("matching \"{}\"", self.text.trim()));
        }
        if self.needs_review {
            parts.push("needing review".into());
        }
        if parts.is_empty() {
            "All switches".into()
        } else {
            parts.join("; ")
        }
    }

    fn holds_switch(&self, name: &str, address: &str) -> bool {
        self.switches.is_empty()
            || self.switches.iter().any(|s| {
                s.trim().eq_ignore_ascii_case(name) || (!address.is_empty() && s.trim() == address)
            })
    }

    pub fn holds(&self, d: &ConnectedDevice) -> bool {
        let f = &d.facts;
        if !self.include_gone && f.status == Status::Gone {
            return false;
        }
        if !self.holds_switch(&f.switch, &f.switch_address) {
            return false;
        }
        if !self.vlans.is_empty()
            && !self
                .vlans
                .iter()
                .any(|v| Some(v.trim()) == f.vlan.as_deref())
        {
            return false;
        }
        if !self.kinds.is_empty()
            && !self
                .kinds
                .iter()
                .any(|k| corelens_endpoints::Kind::parse(k) == Some(d.profile.kind))
        {
            return false;
        }
        if self.needs_review && !needs_review(d) {
            return false;
        }
        let hay = [
            d.name.as_str(),
            f.ip.as_deref().unwrap_or(""),
            &f.other_ips.join(" "),
            &f.mac,
            &ifname::mac(&f.mac).unwrap_or_default(),
            f.vendor.as_deref().unwrap_or(""),
            d.profile.kind_label,
            &f.switch,
            &f.port,
            &f.owner,
            &f.location,
            &f.notes,
        ]
        .join(" ")
        .to_ascii_lowercase();
        self.text
            .split_whitespace()
            .all(|w| hay.contains(&w.to_ascii_lowercase()))
    }
}

pub fn needs_review(d: &ConnectedDevice) -> bool {
    use corelens_endpoints::Confidence;
    matches!(d.profile.confidence, Confidence::Unknown | Confidence::Low)
        || d.facts.randomized
        || d.facts.port.is_empty()
}

/// Everything one run says about what is plugged in.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub run_id: String,
    pub run_started_ms: i64,
    pub run_finished_ms: Option<i64>,
    pub devices: Vec<ConnectedDevice>,
    pub ports: Vec<PortRow>,
    /// The collected switches, by name.
    pub switches: Vec<String>,
    /// MACs learned only on ports that lead to other switches: where they
    /// are plugged in is not known.
    pub unplaced: usize,
    /// Whether new, moved and gone could be told: there is a run before
    /// this one that read the same switches.
    pub history: bool,
    /// Whether names were looked up in DNS, and over NetBIOS/mDNS.
    pub dns_names: bool,
    pub local_names: bool,
}

/// What reverse DNS and NetBIOS/mDNS said, kept a while by address.
/// Names looked up, by address and whether NetBIOS/mDNS was asked, with when.
type NamesKept = Mutex<HashMap<(IpAddr, bool), (Option<String>, Instant)>>;

fn names_kept() -> &'static NamesKept {
    static KEPT: std::sync::OnceLock<NamesKept> = std::sync::OnceLock::new();
    KEPT.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Names for `ips`: by reverse DNS (`local == false`) or by NetBIOS, then
/// mDNS (`local == true`). An address that answers nothing in time has no
/// name; the listing is never held up for longer than the timeouts.
async fn look_up(ips: Vec<IpAddr>, local: bool) -> HashMap<IpAddr, String> {
    let mut out = HashMap::new();
    let mut ask = Vec::new();
    if let Ok(kept) = names_kept().lock() {
        for ip in ips {
            match kept.get(&(ip, local)) {
                Some((name, at)) if at.elapsed() < NAME_KEPT => {
                    if let Some(n) = name {
                        out.insert(ip, n.clone());
                    }
                }
                _ => ask.push(ip),
            }
        }
    }
    ask.truncate(MAX_LOOKUPS);
    let gate = Arc::new(tokio::sync::Semaphore::new(LOOKUPS_AT_ONCE));
    let mut set = tokio::task::JoinSet::new();
    for ip in ask {
        let gate = gate.clone();
        set.spawn(async move {
            let _slot = gate.acquire_owned().await.ok();
            let name = if local {
                match ip {
                    IpAddr::V4(v4) => {
                        match corelens_probe::names::netbios_name(v4, LOCAL_TIMEOUT_MS)
                            .await
                            .and_then(|r| r.name)
                        {
                            Some(n) => Some(n),
                            None => corelens_probe::names::mdns_name(v4, LOCAL_TIMEOUT_MS).await,
                        }
                    }
                    IpAddr::V6(_) => None,
                }
            } else {
                corelens_probe::sweep::reverse_name(ip, DNS_TIMEOUT_MS).await
            };
            (ip, name)
        });
    }
    let mut found = Vec::new();
    while let Some(done) = set.join_next().await {
        if let Ok(pair) = done {
            found.push(pair);
        }
    }
    if let Ok(mut kept) = names_kept().lock() {
        for (ip, name) in &found {
            kept.insert((*ip, local), (name.clone(), Instant::now()));
        }
    }
    out.extend(found.into_iter().filter_map(|(ip, n)| n.map(|n| (ip, n))));
    out
}

/// The project's kept word about each device, by MAC as twelve hex digits.
pub fn notes(conn: &Connection, project: &str) -> BTreeMap<String, DeviceNote> {
    crate::db::project_settings(conn, project)
        .unwrap_or_default()
        .get(NOTES_KEY)
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or_default()
}

fn lookups(conn: &Connection) -> (bool, bool) {
    let s = crate::db::all_settings(conn).unwrap_or_default();
    (
        s.get(DNS_KEY).map(String::as_str) != Some("0"),
        s.get(LOCAL_NAMES_KEY).map(String::as_str) == Some("1"),
    )
}

/// The newest run of the project that collected something and finished.
fn newest_run(conn: &Connection, project: &str) -> CmdResult<cdb::RunSummary> {
    cdb::list_runs(conn, project)
        .map_err(db_err)?
        .into_iter()
        .find(|r| !r.plan_only && r.devices > 0 && r.status != "running")
        .ok_or_else(|| {
            "This project has no finished collection run yet. Collect from the switches first (Discover, then Collect), then list what is connected.".to_string()
        })
}

fn col<'a>(r: &'a corelens_topology::Row, k: &str) -> &'a str {
    r.columns.get(k).map(String::as_str).unwrap_or("")
}

fn extra<'a>(r: &'a corelens_topology::Row, k: &str) -> &'a str {
    r.extra.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

fn some(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// A MAC as ISE and most inventories write it: `00:00:5E:00:53:01`.
pub fn mac_text(raw: &str) -> String {
    match ifname::mac(raw) {
        Some(hex) => hex
            .as_bytes()
            .chunks(2)
            .map(|p| String::from_utf8_lossy(p).to_ascii_uppercase())
            .collect::<Vec<_>>()
            .join(":"),
        None => raw.trim().to_string(),
    }
}

/// A port in the short form a switch prints in its tables: `Gi1/0/5`.
fn port_text(raw: &str) -> String {
    if raw.trim().is_empty() {
        String::new()
    } else {
        ifname::short(raw)
    }
}

fn is_access_like(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ![
        "vlan",
        "loopback",
        "tunnel",
        "port-channel",
        "po",
        "bdi",
        "nve",
        "null",
        "mgmt",
        "management",
        "stackport",
        "cpu",
        "lo",
        "ae",
        "irb",
        "vme",
        "em",
        "me",
        "bond",
        "br",
    ]
    .iter()
    .any(|p| {
        lower.starts_with(p)
            && lower[p.len()..]
                .chars()
                .next()
                .is_none_or(|c| c.is_ascii_digit() || c == '/' || c == '.' || c == '-')
    })
}

/// The facts one collected device's tables give, by port and by MAC.
#[derive(Default)]
struct DeviceFacts {
    ports: BTreeMap<String, (String, PortConfig)>,
    power: HashMap<String, Power>,
    auth: HashMap<String, corelens_endpoints::Auth>,
    auth_port: HashMap<String, corelens_endpoints::Auth>,
    sensor: HashMap<String, corelens_topology::Row>,
    ips: HashMap<String, BTreeSet<String>>,
}

fn device_facts(d: &corelens_topology::DeviceIn, config: Option<&str>) -> DeviceFacts {
    let mut f = DeviceFacts::default();
    for r in d.rows("interface") {
        let name = col(r, "name");
        if name.is_empty() || !is_access_like(name) {
            continue;
        }
        let key = ifname::key(name);
        let entry = f
            .ports
            .entry(key)
            .or_insert_with(|| (name.to_string(), PortConfig::default()));
        let c = &mut entry.1;
        let set = |slot: &mut String, v: &str| {
            if slot.is_empty() && !v.trim().is_empty() {
                *slot = v.trim().to_string();
            }
        };
        set(&mut c.description, col(r, "descr"));
        set(&mut c.speed, col(r, "speed"));
        set(&mut c.duplex, col(r, "duplex"));
        set(&mut c.mode, col(r, "mode"));
        set(&mut c.media, extra(r, "type"));
        let oper = col(r, "oper");
        let admin = col(r, "admin");
        if c.status.is_empty() {
            c.status = if admin.contains("down") || admin == "disabled" {
                "disabled".into()
            } else {
                oper.to_string()
            };
        }
        if c.access_vlan.is_none() {
            c.access_vlan = some(extra(r, "access_vlan"))
                .or_else(|| some(col(r, "vlan")).filter(|v| v.chars().all(|c| c.is_ascii_digit())));
        }
        if c.voice_vlan.is_none() {
            c.voice_vlan =
                some(extra(r, "voice_vlan")).filter(|v| v.chars().all(|c| c.is_ascii_digit()));
        }
    }
    if let Some(text) = config {
        for (name, cfg) in corelens_endpoints::port_config::from_running_config(text) {
            let entry = f
                .ports
                .entry(ifname::key(&name))
                .or_insert_with(|| (name.clone(), PortConfig::default()));
            let c = &mut entry.1;
            if c.description.is_empty() {
                c.description = cfg.description;
            }
            if c.mode.is_empty() {
                c.mode = cfg.mode;
            }
            c.access_vlan = c.access_vlan.take().or(cfg.access_vlan);
            c.voice_vlan = cfg.voice_vlan.or(c.voice_vlan.take());
            c.dot1x = cfg.dot1x.or(c.dot1x);
            c.mab = cfg.mab.or(c.mab);
            c.port_security = cfg.port_security.or(c.port_security);
            if cfg.status == "disabled" {
                c.status = cfg.status;
            }
        }
    }
    for r in d.rows("poe") {
        let watts = col(r, "watts").trim().parse::<f64>().ok();
        f.power.insert(
            ifname::key(col(r, "interface")),
            Power {
                watts,
                class: col(r, "class").trim().to_string(),
                device: col(r, "device").trim().to_string(),
            },
        );
    }
    for r in d.rows("port_auth") {
        let a = corelens_endpoints::Auth {
            method: col(r, "method").trim().to_string(),
            status: col(r, "status").trim().to_string(),
            domain: col(r, "domain").trim().to_string(),
            username: col(r, "user").trim().to_string(),
        };
        match ifname::mac(col(r, "mac")) {
            Some(m) => {
                f.auth.insert(m, a);
            }
            None => {
                f.auth_port
                    .entry(ifname::key(col(r, "interface")))
                    .or_insert(a);
            }
        }
    }
    for r in d.rows("endpoint_profile") {
        if let Some(m) = ifname::mac(col(r, "mac")) {
            f.sensor.insert(m, r.clone());
        }
    }
    for table in ["arp", "endpoint"] {
        for r in d.rows(table) {
            if let (Some(m), Some(ip)) = (ifname::mac(col(r, "mac")), some(col(r, "ip"))) {
                if ip.parse::<IpAddr>().is_ok() {
                    f.ips.entry(m).or_default().insert(ip);
                }
            }
        }
    }
    f
}

/// The word for a neighbour that carries the network on rather than ends it.
fn network_word(class: corelens_discover::types::DeviceClass) -> Option<&'static str> {
    use corelens_discover::types::DeviceClass as C;
    match class {
        C::Switch => Some("Switch"),
        C::Router => Some("Router"),
        C::Firewall => Some("Router, firewall"),
        _ => None,
    }
}

/// The ports a phone is on, as (switch, port), each with the MACs there that
/// are the phone's: those learned in the port's voice VLAN (a phone's is in
/// the data VLAN as well), and those of a neighbour that says it is one.
fn phone_ports(
    input: &[corelens_topology::DeviceIn],
    graph: &corelens_topology::Graph,
    facts: &HashMap<&str, DeviceFacts>,
) -> HashMap<(String, String), BTreeSet<String>> {
    let mut out: HashMap<(String, String), BTreeSet<String>> = HashMap::new();
    for d in input {
        let Some(node) = graph
            .nodes
            .iter()
            .find(|n| n.device_ids.contains(&d.device_id))
        else {
            continue;
        };
        for r in d.rows("mac_table") {
            let port = ifname::key(col(r, "interface"));
            let voice = facts
                .get(d.device_id.as_str())
                .and_then(|f| f.ports.get(&port))
                .and_then(|(_, c)| c.voice_vlan.as_deref());
            if let Some(m) = ifname::mac(col(r, "mac"))
                .filter(|_| voice.is_some_and(|v| v == col(r, "vlan").trim()))
            {
                out.entry((node.id.clone(), port)).or_default().insert(m);
            }
        }
    }
    for l in &graph.links {
        for (here, there) in [(&l.a, &l.b), (&l.b, &l.a)] {
            let phone = graph.node(&there.node).filter(|n| {
                n.kind == corelens_topology::NodeKind::Neighbor
                    && n.capabilities
                        .iter()
                        .any(|c| c.to_ascii_lowercase().contains("phone"))
            });
            if let (Some(n), Some(p)) = (phone, &here.port) {
                out.entry((here.node.clone(), ifname::key(p)))
                    .or_default()
                    .extend(n.macs.iter().cloned());
            }
        }
    }
    out.retain(|_, macs| !macs.is_empty());
    out
}

/// The connected devices and ports of the project's newest run, before
/// names are looked up.
fn gather(conn: &Connection, project: &str) -> CmdResult<(Report, Vec<IpAddr>)> {
    let run = newest_run(conn, project)?;
    let input = cdb::topology_input(conn, &run.id).map_err(db_err)?;
    let graph =
        corelens_topology::build_with(&input, &crate::collection::topology_options(conn, project));
    let configs: HashMap<String, String> = crate::baselines::collected_configs(conn, project)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| c.address.clone().map(|a| (a, c.text)))
        .collect();
    let by_device: HashMap<&str, &corelens_topology::DeviceIn> =
        input.iter().map(|d| (d.device_id.as_str(), d)).collect();
    let facts: HashMap<&str, DeviceFacts> = input
        .iter()
        .map(|d| {
            (
                d.device_id.as_str(),
                device_facts(d, configs.get(&d.host).map(String::as_str)),
            )
        })
        .collect();
    // Every collected device's facts, merged, for a node that is several (a stack's members).
    let node_of: HashMap<&str, &corelens_topology::Node> =
        graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let facts_of = |node: &str| -> Vec<&DeviceFacts> {
        node_of
            .get(node)
            .map(|n| {
                n.device_ids
                    .iter()
                    .filter_map(|id| facts.get(id.as_str()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let address_of = |n: &corelens_topology::Node| -> String {
        n.mgmt_ip
            .clone()
            .or_else(|| {
                n.device_ids
                    .first()
                    .and_then(|id| by_device.get(id.as_str()))
                    .map(|d| d.host.clone())
            })
            .unwrap_or_default()
    };
    let all_ips: HashMap<String, BTreeSet<String>> = {
        let mut m: HashMap<String, BTreeSet<String>> = HashMap::new();
        for f in facts.values() {
            for (mac, ips) in &f.ips {
                m.entry(mac.clone())
                    .or_default()
                    .extend(ips.iter().cloned());
            }
        }
        m
    };
    let notes = notes(conn, project);
    let phones = phone_ports(&input, &graph, &facts);

    let mut devices: Vec<Facts> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    // The MACs placed on a wireless network: on no port of the port map.
    let mut off_ports: BTreeSet<String> = BTreeSet::new();
    let enrich = |mut f: Facts, node: &str, port_key: &str| -> Facts {
        let key = ifname::mac(&f.mac).unwrap_or_else(|| f.mac.to_ascii_lowercase());
        for df in facts_of(node) {
            if f.port_config.is_none() {
                f.port_config = df.ports.get(port_key).map(|(_, c)| c.clone());
            }
            if f.power.is_none() {
                f.power = df.power.get(port_key).cloned();
            }
            if f.auth.is_none() {
                f.auth = df.auth.get(&key).cloned();
            }
            if let Some(r) = df.sensor.get(&key) {
                f.dhcp_host = f.dhcp_host.or_else(|| some(col(r, "host_name")));
                f.dhcp_class = f.dhcp_class.or_else(|| some(col(r, "vendor_class")));
                if f.neighbour.is_none()
                    && (!col(r, "platform").is_empty() || !col(r, "capabilities").is_empty())
                {
                    f.neighbour = Some(Neighbour {
                        name: col(r, "system_name").trim().to_string(),
                        platform: col(r, "platform").trim().to_string(),
                        description: col(r, "system_description").trim().to_string(),
                        capabilities: col(r, "capabilities")
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect(),
                        protocol: "device sensor".into(),
                    });
                }
            }
        }
        f.behind_phone = phones
            .get(&(node.to_string(), port_key.to_string()))
            .is_some_and(|on| !on.contains(&key));
        if f.behind_phone {
            f.power = None;
        }
        // Several devices on one port share its one authentication row
        // only when the switch named no MAC, and a computer never the
        // phone's before it.
        if f.auth.is_none() && !f.behind_phone {
            for df in facts_of(node) {
                if let Some(a) = df.auth_port.get(port_key) {
                    f.auth = Some(a.clone());
                }
            }
        }
        if let Some(ips) = all_ips.get(&key) {
            for ip in ips {
                if f.ip.is_none() {
                    f.ip = Some(ip.clone());
                } else if f.ip.as_deref() != Some(ip) && !f.other_ips.contains(ip) {
                    f.other_ips.push(ip.clone());
                }
            }
        }
        f.vendor = f
            .vendor
            .or_else(|| corelens_probe::oui::vendor(&f.mac).map(str::to_string));
        if let Some(n) = notes.get(&key) {
            f.confirmed_kind = some(&n.kind);
            f.owner = n.owner.clone();
            f.location = n.location.clone();
            f.notes = n.notes.clone();
        }
        f
    };

    // What was announced over CDP/LLDP and not collected: a phone, an
    // access point, a switch nobody logged into.
    for link in graph.links.iter().filter(|l| l.kind.is_cable()) {
        for (here, there) in [(&link.a, &link.b), (&link.b, &link.a)] {
            let (Some(h), Some(t)) = (
                node_of.get(here.node.as_str()),
                node_of.get(there.node.as_str()),
            ) else {
                continue;
            };
            if h.kind != corelens_topology::NodeKind::Collected
                || t.kind != corelens_topology::NodeKind::Neighbor
            {
                continue;
            }
            let port = here.port.clone().unwrap_or_default();
            let mac = t.macs.iter().next().cloned().unwrap_or_default();
            // Heard on two switches, or on two ports, it is one device.
            if seen.contains(&mac) {
                continue;
            }
            // What it is on the diagram, it is here: an LLDP row gives its
            // capabilities as letters, which name nothing to a person.
            let mut capabilities = t.capabilities.clone();
            let class = corelens_topology::crawl_view::class_of(t);
            if let Some(word) = network_word(class) {
                if !capabilities.iter().any(|c| c.eq_ignore_ascii_case(word)) {
                    capabilities.push(word.into());
                }
            }
            let f = Facts {
                switch: h.name.clone(),
                switch_address: address_of(h),
                port: port_text(&port),
                mac: if mac.is_empty() {
                    t.name.clone()
                } else {
                    mac_text(&mac)
                },
                ip: t.mgmt_ip.clone(),
                neighbour: Some(Neighbour {
                    name: t.name.clone(),
                    platform: t.platform.clone().unwrap_or_default(),
                    description: t.version.clone().unwrap_or_default(),
                    capabilities,
                    protocol: if link
                        .evidence
                        .iter()
                        .any(|e| e.command.to_ascii_lowercase().contains("lldp"))
                    {
                        "lldp".into()
                    } else {
                        "cdp".into()
                    },
                }),
                status: Status::Unknown,
                ..Facts::default()
            };
            let f = enrich(f, &h.id, &ifname::key(&port));
            seen.insert(ifname::mac(&f.mac).unwrap_or_else(|| f.mac.to_ascii_lowercase()));
            devices.push(f);
        }
    }
    for e in &graph.endpoints {
        let Some(n) = node_of.get(e.switch.as_str()) else {
            continue;
        };
        let key = ifname::mac(&e.mac).unwrap_or_default();
        if seen.contains(&key) {
            continue;
        }
        // A wireless client is on a network, named as the controller
        // wrote it: no port of the device, so it is spelled as given and
        // takes nothing from a port that happens to be spelled alike.
        let on_air = e.source == corelens_topology::Sighting::Wireless;
        let f = Facts {
            switch: n.name.clone(),
            switch_address: address_of(n),
            port: if on_air {
                e.port.trim().to_string()
            } else {
                port_text(&e.port)
            },
            mac: mac_text(&e.mac),
            ip: e.ip.clone(),
            vlan: e.vlan.clone(),
            randomized: e.randomized,
            status: Status::Unknown,
            ..Facts::default()
        };
        let port_key = if on_air {
            String::new()
        } else {
            ifname::key(&e.port)
        };
        let f = enrich(f, &n.id, &port_key);
        if on_air {
            off_ports.insert(key.clone());
        }
        seen.insert(key);
        devices.push(f);
    }

    // The port map: every port of every collected switch.
    let mut ports: Vec<PortRow> = Vec::new();
    let mut uplinks: BTreeSet<(String, String)> = BTreeSet::new();
    for link in &graph.links {
        if !link.kind.is_cable() {
            // The way out is no cable and its far end no neighbour, but
            // the port a default route leaves by leads to the provider's
            // router and not to end devices: it is no access port.
            if let Some(port) = link.a.port.as_deref().filter(|p| !p.trim().is_empty()) {
                uplinks.insert((link.a.node.clone(), ifname::key(port)));
            }
            continue;
        }
        for (here, there) in [(&link.a, &link.b), (&link.b, &link.a)] {
            let end_system = node_of.get(there.node.as_str()).is_some_and(|t| {
                t.kind == corelens_topology::NodeKind::Neighbor
                    && t.capabilities.iter().any(|c| {
                        let c = c.to_ascii_lowercase();
                        c.contains("phone")
                            || c.contains("host")
                            || c.contains("trans-bridge")
                            || c.contains("wlan")
                            || c.contains("station")
                    })
            });
            if !end_system {
                uplinks.insert((
                    here.node.clone(),
                    ifname::key(here.port.as_deref().unwrap_or("")),
                ));
            }
        }
    }
    let mut on_port: HashMap<(String, String), usize> = HashMap::new();
    for d in &devices {
        let mac = ifname::mac(&d.mac).unwrap_or_default();
        if off_ports.contains(&mac) {
            continue;
        }
        *on_port
            .entry((d.switch.clone(), ifname::key(&d.port)))
            .or_default() += 1;
    }
    let mut switches = Vec::new();
    for n in graph
        .nodes
        .iter()
        .filter(|n| n.kind == corelens_topology::NodeKind::Collected)
    {
        switches.push(n.name.clone());
        let mut merged: BTreeMap<String, (String, PortConfig, Option<Power>)> = BTreeMap::new();
        for df in facts_of(&n.id) {
            for (key, (name, cfg)) in &df.ports {
                merged
                    .entry(key.clone())
                    .or_insert_with(|| (name.clone(), cfg.clone(), df.power.get(key).cloned()));
            }
        }
        for (key, (name, config, power)) in merged {
            ports.push(PortRow {
                switch: n.name.clone(),
                devices: on_port
                    .get(&(n.name.clone(), key.clone()))
                    .copied()
                    .unwrap_or(0),
                uplink: uplinks.contains(&(n.id.clone(), key))
                    || config.mode.eq_ignore_ascii_case("trunk"),
                port: port_text(&name),
                config,
                power,
            });
        }
    }

    let ips: Vec<IpAddr> = devices
        .iter()
        .filter(|d| d.dhcp_host.is_none() && d.neighbour.as_ref().is_none_or(|n| n.name.is_empty()))
        .filter_map(|d| d.ip.as_deref().and_then(|ip| ip.parse().ok()))
        .collect();
    let report = Report {
        run_id: run.id.clone(),
        run_started_ms: run.started_ms,
        run_finished_ms: run.finished_ms,
        devices: devices
            .into_iter()
            .map(|f| ConnectedDevice {
                profile: corelens_endpoints::profile(&f),
                name: String::new(),
                name_source: String::new(),
                facts: f,
            })
            .collect(),
        ports,
        switches,
        unplaced: graph.unplaced.len(),
        history: false,
        dns_names: false,
        local_names: false,
    };
    Ok((report, ips))
}

/// New, moved and gone, and first and last seen, from the runs before.
fn with_history(db: &Mutex<Connection>, project: &str, report: &mut Report) {
    use corelens_query::history::Status as H;
    let Ok(history) = crate::endpoint_history::tracks(db, project) else {
        return;
    };
    if history.runs.first().map(|r| r.id.as_str()) != Some(report.run_id.as_str())
        || history.runs.len() < 2
    {
        return;
    }
    report.history = true;
    let tracks: HashMap<&str, &corelens_query::history::Track> = history
        .endpoints
        .iter()
        .map(|t| (t.key.as_str(), t))
        .collect();
    for d in &mut report.devices {
        let key = ifname::mac(&d.facts.mac).unwrap_or_default();
        match tracks.get(key.as_str()) {
            Some(t) => {
                d.facts.first_seen = Some(t.first_seen_ms);
                d.facts.last_seen = Some(t.last_seen_ms);
                d.facts.status = match t.status {
                    H::New => Status::New,
                    H::Moved => Status::Moved,
                    H::Steady => Status::Same,
                    _ => Status::Unknown,
                };
                if t.status == H::Moved {
                    if let Some(before) = t.sightings.iter().find(|s| s.run != report.run_id) {
                        d.facts.was = format!("{} {}", before.device, before.port)
                            .trim()
                            .to_string();
                    }
                }
            }
            None => d.facts.status = Status::Unknown,
        }
    }
    let here: BTreeSet<String> = report
        .devices
        .iter()
        .filter_map(|d| ifname::mac(&d.facts.mac))
        .collect();
    for t in history
        .endpoints
        .iter()
        .filter(|t| t.status == H::Gone && !here.contains(&t.key))
    {
        let Some(last) = t.sightings.first() else {
            continue;
        };
        let f = Facts {
            switch: last.device.clone(),
            port: port_text(&last.port),
            mac: mac_text(&t.mac),
            ip: t.ips.first().cloned(),
            vlan: some(&last.vlan),
            randomized: t.randomized,
            vendor: corelens_probe::oui::vendor(&t.mac).map(str::to_string),
            first_seen: Some(t.first_seen_ms),
            last_seen: Some(t.last_seen_ms),
            status: Status::Gone,
            ..Facts::default()
        };
        report.devices.push(ConnectedDevice {
            profile: corelens_endpoints::profile(&f),
            name: String::new(),
            name_source: String::new(),
            facts: f,
        });
    }
}

/// The connected devices of `project`'s newest run, named and profiled.
pub async fn report(db: &Mutex<Connection>, project: &str) -> CmdResult<Report> {
    let (mut report, ips, (dns, local)) = crate::db::reading(db, |conn| {
        let (r, ips) = gather(conn, project)?;
        Ok((r, ips, lookups(conn)))
    })?;
    with_history(db, project, &mut report);
    let dns_names = if dns {
        look_up(ips.clone(), false).await
    } else {
        HashMap::new()
    };
    let local_names = if local {
        look_up(ips, true).await
    } else {
        HashMap::new()
    };
    report.dns_names = dns;
    report.local_names = local;
    for d in &mut report.devices {
        if let Some(ip) = d
            .facts
            .ip
            .as_deref()
            .and_then(|ip| ip.parse::<IpAddr>().ok())
        {
            d.facts.dns_name = dns_names.get(&ip).cloned();
            d.facts.local_name = local_names.get(&ip).cloned();
        }
        let (name, from) = d.facts.best_name();
        d.name = name;
        d.name_source = from.to_string();
        d.profile = corelens_endpoints::profile(&d.facts);
    }
    report.devices.sort_by(|a, b| {
        (
            a.facts.switch.as_str(),
            ifname::key(&a.facts.port),
            a.facts.mac.as_str(),
        )
            .cmp(&(
                b.facts.switch.as_str(),
                ifname::key(&b.facts.port),
                b.facts.mac.as_str(),
            ))
    });
    Ok(report)
}

/// The workbook of a report, narrowed to `scope`.
pub fn workbook(report: &Report, scope: &ConnectedScope, include_usernames: bool) -> Vec<u8> {
    let devices: Vec<ConnectedDevice> = report
        .devices
        .iter()
        .filter(|d| {
            ConnectedScope {
                include_gone: true,
                ..scope.clone()
            }
            .holds(d)
        })
        .cloned()
        .collect();
    let ports: Vec<PortRow> = report
        .ports
        .iter()
        .filter(|p| {
            scope.switches.is_empty()
                || scope
                    .switches
                    .iter()
                    .any(|s| s.trim().eq_ignore_ascii_case(&p.switch))
        })
        .cloned()
        .collect();
    let opts = corelens_endpoints::WorkbookOptions {
        include_usernames,
        scope: scope.describe(),
        run: report.run_id.clone(),
        run_ms: report.run_finished_ms.or(Some(report.run_started_ms)),
    };
    corelens_endpoints::xlsx::write(
        &corelens_endpoints::sheets(&devices, &ports, &opts),
        crate::db::now_ms(),
    )
}

/// One page of the listing, and the counts above it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedPage {
    pub run_id: String,
    pub run_started_ms: i64,
    pub run_finished_ms: Option<i64>,
    pub total: usize,
    pub shown: usize,
    pub devices: Vec<ConnectedDevice>,
    pub switches: Vec<String>,
    pub vlans: Vec<String>,
    /// Kind id, label and how many, over the whole run.
    pub kinds: Vec<(String, String, usize)>,
    pub ports: usize,
    pub free_ports: usize,
    pub unplaced: usize,
    pub history: bool,
    pub dns_names: bool,
    pub local_names: bool,
}

const MAX_PAGE: usize = 5_000;

/// The connected devices of the open project's newest collection run.
#[tauri::command]
pub async fn connected_devices(
    state: State<'_, AppState>,
    project_id: String,
    scope: Option<ConnectedScope>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> CmdResult<ConnectedPage> {
    crate::commands::not_another_project(&state, &project_id)?;
    let report = report(&state.db, &project_id).await?;
    let scope = scope.unwrap_or_default();
    let matching: Vec<&ConnectedDevice> =
        report.devices.iter().filter(|d| scope.holds(d)).collect();
    let mut kinds: BTreeMap<&str, (&str, usize)> = BTreeMap::new();
    for d in report
        .devices
        .iter()
        .filter(|d| d.facts.status != Status::Gone)
    {
        kinds
            .entry(d.profile.kind.id())
            .or_insert((d.profile.kind_label, 0))
            .1 += 1;
    }
    let vlans: BTreeSet<(u32, String)> = report
        .devices
        .iter()
        .filter_map(|d| d.facts.vlan.clone())
        .map(|v| (v.parse().unwrap_or(u32::MAX), v))
        .collect();
    let offset = offset.unwrap_or(0);
    let limit = limit.unwrap_or(500).clamp(1, MAX_PAGE);
    Ok(ConnectedPage {
        run_id: report.run_id.clone(),
        run_started_ms: report.run_started_ms,
        run_finished_ms: report.run_finished_ms,
        total: matching.len(),
        shown: matching.len().saturating_sub(offset).min(limit),
        devices: matching
            .iter()
            .skip(offset)
            .take(limit)
            .map(|d| (*d).clone())
            .collect(),
        switches: report.switches.clone(),
        vlans: vlans.into_iter().map(|(_, v)| v).collect(),
        kinds: kinds
            .into_iter()
            .map(|(id, (label, n))| (id.to_string(), label.to_string(), n))
            .collect(),
        ports: report.ports.iter().filter(|p| !p.uplink).count(),
        free_ports: report
            .ports
            .iter()
            .filter(|p| !p.uplink && p.devices == 0)
            .count(),
        unplaced: report.unplaced,
        history: report.history,
        dns_names: report.dns_names,
        local_names: report.local_names,
    })
}

/// The workbook, as bytes for the page to save where the engineer chooses.
#[tauri::command]
pub async fn connected_devices_workbook(
    state: State<'_, AppState>,
    project_id: String,
    scope: Option<ConnectedScope>,
    include_usernames: Option<bool>,
) -> CmdResult<Vec<u8>> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    crate::commands::not_another_project(&state, &project_id)?;
    let report = report(&state.db, &project_id).await?;
    Ok(workbook(
        &report,
        &scope.unwrap_or_default(),
        include_usernames.unwrap_or(false),
    ))
}

/// Keeps the engineer's word about one device: what it is, whose it is,
/// where it is, a note. All four empty forgets it.
#[tauri::command(async)]
pub fn connected_device_note_set(
    state: State<'_, AppState>,
    project_id: String,
    mac: String,
    note: DeviceNote,
) -> CmdResult<()> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    crate::commands::not_another_project(&state, &project_id)?;
    let key = ifname::mac(&mac).ok_or_else(|| format!("{mac} is not a MAC address."))?;
    if !note.kind.trim().is_empty() && corelens_endpoints::Kind::parse(&note.kind).is_none() {
        return Err(format!(
            "{} is not a kind of device Corelens knows.",
            note.kind.trim()
        ));
    }
    for (what, v, most) in [
        ("owner", &note.owner, 200),
        ("location", &note.location, 200),
        ("notes", &note.notes, 2_000),
    ] {
        if v.chars().count() > most {
            return Err(format!("The {what} is longer than {most} characters."));
        }
    }
    let conn = state.db.lock().map_err(db_err)?;
    let mut all = notes(&conn, &project_id);
    let tidy = DeviceNote {
        kind: corelens_endpoints::Kind::parse(&note.kind)
            .map(|k| k.id().to_string())
            .unwrap_or_default(),
        owner: note.owner.trim().to_string(),
        location: note.location.trim().to_string(),
        notes: note.notes.trim().to_string(),
    };
    if tidy == DeviceNote::default() {
        all.remove(&key);
    } else {
        all.insert(key, tidy);
    }
    let value = serde_json::to_string(&all).map_err(|e| e.to_string())?;
    crate::db::set_project_setting(
        &conn,
        &project_id,
        NOTES_KEY,
        if all.is_empty() { None } else { Some(&value) },
    )
    .map_err(db_err)
}

// ------------------------------------------------------------ the AI's tools

/// The app setting that lets the AI read connected devices and write their
/// workbook ("1"); off unless the engineer ticks it in Settings > AI.
pub const AI_TOOLS_KEY: &str = "aiConnectedTools";

/// Why the AI may not use the connected-devices tools now, if it may not.
pub fn ai_refused(conn: &Connection) -> Option<String> {
    let on = crate::db::all_settings(conn)
        .unwrap_or_default()
        .get(AI_TOOLS_KEY)
        .map(String::as_str)
        == Some("1");
    (!on).then(|| {
        "Connected devices are not open to the AI. The engineer can allow it in Settings > AI > \"Let the AI use connected devices\"; until then, tell them to open Inventory > Connected devices themselves.".to_string()
    })
}

fn strings(args: &serde_json::Value, key: &str) -> Vec<String> {
    match args.get(key) {
        Some(serde_json::Value::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(50)
            .collect(),
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => vec![s.trim().to_string()],
        _ => Vec::new(),
    }
}

/// The scope an AI's arguments name.
fn scope_of(args: &serde_json::Value) -> Result<ConnectedScope, String> {
    if !args.is_object() && !args.is_null() {
        return Err(
            "Give the arguments as an object: switches, vlans, kinds, text, needs_review.".into(),
        );
    }
    let kinds = strings(args, "kinds");
    if let Some(bad) = kinds
        .iter()
        .find(|k| corelens_endpoints::Kind::parse(k).is_none())
    {
        return Err(format!(
            "{bad} is not a kind Corelens profiles. Kinds: {}.",
            corelens_endpoints::Kind::ALL
                .iter()
                .map(|k| k.id())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(ConnectedScope {
        switches: strings(args, "switches"),
        vlans: strings(args, "vlans"),
        kinds,
        text: args
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(200)
            .collect(),
        needs_review: args
            .get("needs_review")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        include_gone: args
            .get("include_gone")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    })
}

/// One device as a line the AI reads. The identity a device authenticated
/// as is never given to the AI.
fn line(d: &ConnectedDevice) -> String {
    let f = &d.facts;
    let p = &d.profile;
    let mut parts = vec![
        if d.name.is_empty() {
            "(no name)".to_string()
        } else {
            format!("{} [{}]", d.name, d.name_source)
        },
        f.ip.clone().unwrap_or_else(|| "-".into()),
        f.mac.clone(),
        f.vendor.clone().unwrap_or_else(|| "-".into()),
        format!(
            "{} ({}{})",
            p.kind_label,
            p.confidence.label(),
            if p.os.is_empty() {
                String::new()
            } else {
                format!(", {}", p.os)
            }
        ),
        format!(
            "{} {}",
            f.switch,
            if f.port.is_empty() {
                "(port unknown)"
            } else {
                &f.port
            }
        ),
        format!("VLAN {}", f.vlan.as_deref().unwrap_or("-")),
    ];
    if let Some(w) = f.power.as_ref().and_then(|p| p.watts).filter(|w| *w > 0.0) {
        parts.push(format!("PoE {w} W"));
    }
    if let Some(a) = f
        .auth
        .as_ref()
        .filter(|a| !a.method.is_empty() || !a.status.is_empty())
    {
        parts.push(
            format!("auth {} {} {}", a.method, a.domain, a.status)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    if f.status != Status::Same && f.status != Status::Unknown {
        parts.push(
            format!("{:?}", f.status).to_ascii_lowercase()
                + &if f.was.is_empty() {
                    String::new()
                } else {
                    format!(" (was {})", f.was)
                },
        );
    }
    let why: Vec<&str> = p
        .evidence
        .iter()
        .filter(|e| e.weight > 0)
        .map(|e| e.reason.as_str())
        .take(3)
        .collect();
    if !why.is_empty() {
        parts.push(format!("why: {}", why.join("; ")));
    }
    parts.join(" | ")
}

/// `list_connected_devices`: what is plugged in, narrowed as asked.
pub async fn list_tool(
    db: &Mutex<Connection>,
    project: &str,
    args: &serde_json::Value,
) -> Result<String, String> {
    let refused = {
        let conn = db.lock().map_err(db_err)?;
        ai_refused(&conn)
    };
    if let Some(no) = refused {
        return Err(no);
    }
    let scope = scope_of(args)?;
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(200)
        .clamp(1, 1000) as usize;
    let report = report(db, project).await?;
    let matching: Vec<&ConnectedDevice> =
        report.devices.iter().filter(|d| scope.holds(d)).collect();
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for d in &matching {
        *kinds.entry(d.profile.kind_label).or_default() += 1;
    }
    let mut out = format!(
        "Connected devices in collection run {} ({}): {} match {} (of {} in the run). Switches collected: {}.\n",
        report.run_id,
        corelens_endpoints::workbook::when(report.run_finished_ms.unwrap_or(report.run_started_ms)),
        matching.len(),
        scope.describe(),
        report.devices.iter().filter(|d| d.facts.status != Status::Gone).count(),
        report.switches.join(", "),
    );
    out.push_str(&format!(
        "By kind: {}.\n",
        kinds
            .iter()
            .map(|(k, n)| format!("{k} {n}"))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    if !report.history {
        out.push_str(
            "New, moved and gone are not known: there is no earlier run of the same switches.\n",
        );
    }
    if report.unplaced > 0 {
        out.push_str(&format!(
            "{} MACs were seen only on uplinks; their ports are not known.\n",
            report.unplaced
        ));
    }
    out.push_str("name [from] | address | MAC | maker | kind (confidence) | switch port | VLAN | PoE | auth | change | why\n");
    for d in matching.iter().take(limit) {
        out.push_str(&line(d));
        out.push('\n');
    }
    if matching.len() > limit {
        out.push_str(&format!("... {} more not shown; narrow by switches, vlans, kinds or text, or raise limit (most 1000).\n", matching.len() - limit));
    }
    Ok(out)
}

/// `export_connected_devices`: the workbook, written into the project's
/// reports folder under a name Corelens chooses. Never with usernames: only
/// the engineer can ask for those, when exporting it themselves.
pub async fn export_tool(
    db: &Mutex<Connection>,
    project: &str,
    args: &serde_json::Value,
) -> Result<String, String> {
    let refused = {
        let conn = db.lock().map_err(db_err)?;
        ai_refused(&conn)
    };
    if let Some(no) = refused {
        return Err(no);
    }
    let scope = scope_of(args)?;
    let report = report(db, project).await?;
    let bytes = workbook(&report, &scope, false);
    let n = report.devices.iter().filter(|d| scope.holds(d)).count();
    let dir = crate::asbuilt::reports_dir(project);
    let path =
        crate::asbuilt::write_bytes(&dir, "connected-devices", &report.run_id, "xlsx", &bytes)?;
    Ok(format!(
        "Wrote the connected-devices workbook ({}, {}) to {}. Sheets: Summary, All devices, one per VLAN, Port map, 802.1X and MAB readiness, Needs review, Changes. 802.1X usernames are left out; the engineer can include them by exporting from Inventory > Connected devices with the tick.",
        crate::asbuilt::plural(n, "device", "devices"),
        scope.describe(),
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_collect::tables::Normalised;
    use rusqlite::params;

    fn put(c: &Connection, run: &str, table: &str, cols: &[(&str, &str)]) {
        let row = Normalised {
            table: table.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
        };
        assert!(cdb::write_row(c, run, "dev-acc-1", "step", &row).unwrap());
    }

    /// A finished run of one access switch, ACC-1, at `at`, with `macs` in
    /// its MAC table on (port, VLAN).
    fn run(c: &Connection, id: &str, at: i64, macs: &[(&str, &str, &str)]) {
        cdb::open_run(c, id, "p1", "192.0.2.10", false, None, "live").unwrap();
        cdb::write_device(
            c,
            id,
            "dev-acc-1",
            "192.0.2.10",
            Some("cisco_ios"),
            None,
            &[],
            "",
            "ACC-1#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        put(c, id, "device", &[("hostname", "ACC-1")]);
        for p in [
            "GigabitEthernet1/0/1",
            "GigabitEthernet1/0/2",
            "GigabitEthernet1/0/3",
            "GigabitEthernet1/0/4",
        ] {
            put(
                c,
                id,
                "interface",
                &[
                    ("name", p),
                    ("admin", "up"),
                    ("oper", "up"),
                    ("descr", "TEST-DESK"),
                    ("mode", "access"),
                ],
            );
        }
        for (m, p, v) in macs {
            put(
                c,
                id,
                "mac_table",
                &[
                    ("mac", m),
                    ("interface", p),
                    ("vlan", v),
                    ("type", "dynamic"),
                ],
            );
        }
        cdb::finish_run(c, id, "finished").unwrap();
        c.execute(
            "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
            params![id, at],
        )
        .unwrap();
    }

    /// A computer plugged into a phone is no phone: the port's power is the
    /// phone's, which is the one in the port's voice VLAN.
    #[test]
    fn the_computer_behind_a_phone_and_the_phone_are_told_apart() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        run(
            &c,
            "col-1",
            1_000,
            &[
                ("0000.5e00.5301", "Gi1/0/1", "10"),
                ("0000.5e00.5302", "Gi1/0/1", "10"),
                ("0000.5e00.5302", "Gi1/0/1", "20"),
                ("0000.5e00.5303", "Gi1/0/2", "10"),
            ],
        );
        let mut port = Normalised {
            table: "interface".into(),
            columns: [("name".to_string(), "GigabitEthernet1/0/1".to_string())].into(),
            extra: Default::default(),
        };
        port.extra.insert("voice_vlan".into(), "20".into());
        assert!(cdb::write_row(&c, "col-1", "dev-acc-1", "step", &port).unwrap());
        for p in ["Gi1/0/1", "Gi1/0/2"] {
            put(
                &c,
                "col-1",
                "poe",
                &[("interface", p), ("watts", "6.3"), ("device", "IP Phone")],
            );
        }
        let (r, _) = gather(&c, "p1").unwrap();
        let kind = |tail: &str| {
            let d = r.devices.iter().find(|d| d.facts.mac.ends_with(tail));
            d.unwrap_or_else(|| panic!("{tail}: {:?}", r.devices))
                .profile
                .kind
        };
        use corelens_endpoints::Kind;
        assert_eq!(kind("53:02"), Kind::IpPhone);
        assert_eq!(kind("53:01"), Kind::Workstation);
        // Alone on its port with no voice VLAN known, it is what is powered.
        assert_eq!(kind("53:03"), Kind::IpPhone);
    }

    /// A switch nobody collected is a network device, and is listed once
    /// however many of the run's switches hear it.
    #[test]
    fn a_switch_heard_on_two_ports_is_one_network_device() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        run(&c, "col-1", 1_000, &[]);
        for port in ["Gi1/0/1", "Gi1/0/2"] {
            put(
                &c,
                "col-1",
                "neighbor",
                &[
                    ("local_if", port),
                    ("rem_sysname", "SMB-SW"),
                    ("rem_chassis_id", "0000.5e00.5397"),
                    ("rem_port_id", port),
                    ("rem_platform", "Smart managed switch"),
                    ("rem_caps", "B"),
                    ("proto", "lldp"),
                ],
            );
        }
        let (r, _) = gather(&c, "p1").unwrap();
        let kinds: Vec<_> = r.devices.iter().map(|d| d.profile.kind_label).collect();
        assert_eq!(kinds, vec!["Network device"], "{:?}", r.devices);
    }

    #[test]
    fn a_run_s_tables_make_named_profiled_devices_with_what_changed() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        crate::db::set_setting(&c, DNS_KEY, Some("0")).unwrap();
        run(
            &c,
            "col-1",
            1_000,
            &[
                ("0000.5e00.5301", "Gi1/0/1", "10"),
                ("0000.5e00.5309", "Gi1/0/3", "10"),
            ],
        );
        run(
            &c,
            "col-2",
            2_000,
            &[
                ("0000.5e00.5301", "Gi1/0/1", "10"),
                ("0000.5e00.5302", "Gi1/0/2", "20"),
            ],
        );
        put(
            &c,
            "col-2",
            "arp",
            &[("ip", "192.0.2.101"), ("mac", "0000.5e00.5301")],
        );
        put(
            &c,
            "col-2",
            "endpoint_profile",
            &[
                ("mac", "0000.5e00.5301"),
                ("interface", "Gi1/0/1"),
                ("host_name", "DESKTOP-TEST001"),
                ("vendor_class", "MSFT 5.0"),
            ],
        );
        put(
            &c,
            "col-2",
            "port_auth",
            &[
                ("interface", "Gi1/0/2"),
                ("mac", "0000.5e00.5302"),
                ("method", "mab"),
                ("domain", "VOICE"),
                ("status", "Authz Success"),
            ],
        );
        put(
            &c,
            "col-2",
            "poe",
            &[
                ("interface", "Gi1/0/2"),
                ("watts", "6.3"),
                ("class", "2"),
                ("device", "IP Phone 8845"),
            ],
        );
        let mut all = BTreeMap::new();
        all.insert(
            "00005e005302".to_string(),
            DeviceNote {
                owner: "TEST-OWNER".into(),
                ..DeviceNote::default()
            },
        );
        crate::db::set_project_setting(
            &c,
            "p1",
            NOTES_KEY,
            Some(&serde_json::to_string(&all).unwrap()),
        )
        .unwrap();

        let db = Mutex::new(c);
        let r = tauri::async_runtime::block_on(report(&db, "p1")).unwrap();
        assert_eq!(r.run_id, "col-2");
        assert!(r.history && !r.dns_names);
        let by = |m: &str| {
            r.devices
                .iter()
                .find(|d| d.facts.mac == mac_text(m))
                .unwrap_or_else(|| panic!("{m} in {:?}", r.devices))
        };
        let pc = by("0000.5e00.5301");
        assert_eq!(
            (pc.name.as_str(), pc.name_source.as_str()),
            ("DESKTOP-TEST001", "dhcp")
        );
        assert_eq!(pc.facts.ip.as_deref(), Some("192.0.2.101"));
        assert_eq!(pc.profile.kind, corelens_endpoints::Kind::Workstation);
        assert_eq!(pc.facts.status, Status::Same);
        assert_eq!(
            pc.facts
                .port_config
                .as_ref()
                .map(|p| p.description.as_str()),
            Some("TEST-DESK")
        );
        let phone = by("0000.5e00.5302");
        assert_eq!(phone.profile.kind, corelens_endpoints::Kind::IpPhone);
        assert_eq!(phone.facts.power.as_ref().and_then(|p| p.watts), Some(6.3));
        assert_eq!(phone.facts.status, Status::New);
        assert_eq!(phone.facts.owner, "TEST-OWNER");
        let gone = by("0000.5e00.5309");
        assert_eq!(gone.facts.status, Status::Gone);

        // The port map has every port, and the one nothing is on is free.
        assert_eq!(r.ports.len(), 4);
        assert_eq!(r.ports.iter().filter(|p| p.devices == 0).count(), 2);

        // The workbook leaves the gone device out of every sheet but Changes.
        let book = workbook(&r, &ConnectedScope::default(), false);
        assert_eq!(&book[..2], b"PK");
    }

    /// The way out is no connected device and no neighbour, and the port
    /// a default route leaves by is no access port. A wireless client is
    /// on its network, spelled as the controller wrote it, and on no port:
    /// it takes no port's settings and is not counted on one.
    #[test]
    fn the_way_out_and_a_wireless_network_are_not_ports_devices_plug_into() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        crate::db::set_setting(&c, DNS_KEY, Some("0")).unwrap();
        run(&c, "col-1", 1_000, &[("0000.5e00.5301", "Gi1/0/1", "10")]);
        put(
            &c,
            "col-1",
            "route",
            &[
                ("prefix", "0.0.0.0/0"),
                ("protocol", "static"),
                ("next_hop", "203.0.113.1"),
            ],
        );
        put(
            &c,
            "col-1",
            "arp",
            &[
                ("ip", "203.0.113.1"),
                ("mac", "0000.5e00.53fe"),
                ("interface", "GigabitEthernet1/0/3"),
            ],
        );
        for (mac, network) in [
            ("0000.5e00.5311", "Loopback Cafe"),
            ("0000.5e00.5312", "gi1/0/4"),
        ] {
            put(
                &c,
                "col-1",
                "endpoint",
                &[
                    ("mac", mac),
                    ("switch", "ACC-1"),
                    ("port", network),
                    ("seen_via", "wireless"),
                ],
            );
        }
        let (r, _) = gather(&c, "p1").unwrap();
        assert!(
            r.devices.iter().all(|d| {
                d.facts.ip.as_deref() != Some("203.0.113.1")
                    && d.facts
                        .neighbour
                        .as_ref()
                        .is_none_or(|n| n.name != "203.0.113.1")
            }),
            "the way out is not a connected device: {:#?}",
            r.devices
        );
        let port = |name: &str| {
            r.ports
                .iter()
                .find(|p| p.port == name)
                .unwrap_or_else(|| panic!("{name} in {:?}", r.ports))
        };
        assert!(port("Gi1/0/3").uplink, "it leads to the provider's router");
        assert!(!port("Gi1/0/1").uplink);
        assert_eq!(port("Gi1/0/1").devices, 1);

        let by = |m: &str| {
            r.devices
                .iter()
                .find(|d| d.facts.mac == mac_text(m))
                .unwrap_or_else(|| panic!("{m} in {:?}", r.devices))
        };
        let cafe = by("0000.5e00.5311");
        assert_eq!(cafe.facts.port, "Loopback Cafe");
        let alike = by("0000.5e00.5312");
        assert_eq!(alike.facts.port, "gi1/0/4");
        assert_eq!(
            alike.facts.port_config, None,
            "a network spelled like a port takes none of the port's settings"
        );
        assert_eq!(port("Gi1/0/4").devices, 0);
    }

    #[test]
    fn macs_and_ports_are_written_one_way() {
        assert_eq!(mac_text("0000.5e00.5301"), "00:00:5E:00:53:01");
        assert_eq!(mac_text("00-00-5e-00-53-01"), "00:00:5E:00:53:01");
        assert_eq!(port_text("GigabitEthernet1/0/5"), "Gi1/0/5");
        assert_eq!(port_text(""), "");
    }

    #[test]
    fn ports_that_lead_nowhere_a_device_plugs_in_are_left_out_of_the_map() {
        for name in [
            "Vlan10",
            "Loopback0",
            "Port-channel1",
            "Po1",
            "Tunnel5",
            "mgmt0",
            "ae0",
            "irb",
        ] {
            assert!(!is_access_like(name), "{name}");
        }
        for name in [
            "GigabitEthernet1/0/5",
            "Gi1/0/5",
            "Ethernet1",
            "ge-0/0/1",
            "1/1/5",
            "port1",
            "Te1/1/1",
        ] {
            assert!(is_access_like(name), "{name}");
        }
    }

    #[test]
    fn the_scope_narrows_by_switch_vlan_kind_and_words() {
        let f = Facts {
            switch: "SW-TEST-1".into(),
            switch_address: "192.0.2.2".into(),
            port: "Gi1/0/5".into(),
            mac: "0000.5e00.5301".into(),
            vlan: Some("10".into()),
            dhcp_class: Some("MSFT 5.0".into()),
            ..Facts::default()
        };
        let d = ConnectedDevice {
            profile: corelens_endpoints::profile(&f),
            name: "DESKTOP-TEST001".into(),
            name_source: "dhcp".into(),
            facts: f,
        };
        let s = |s: ConnectedScope| s.holds(&d);
        assert!(s(ConnectedScope::default()));
        assert!(s(ConnectedScope {
            switches: vec!["sw-test-1".into()],
            ..Default::default()
        }));
        assert!(s(ConnectedScope {
            switches: vec!["192.0.2.2".into()],
            ..Default::default()
        }));
        assert!(!s(ConnectedScope {
            switches: vec!["SW-TEST-2".into()],
            ..Default::default()
        }));
        assert!(s(ConnectedScope {
            vlans: vec!["10".into()],
            ..Default::default()
        }));
        assert!(!s(ConnectedScope {
            vlans: vec!["20".into()],
            ..Default::default()
        }));
        assert!(s(ConnectedScope {
            kinds: vec!["workstation".into()],
            ..Default::default()
        }));
        assert!(!s(ConnectedScope {
            kinds: vec!["Printer".into()],
            ..Default::default()
        }));
        assert!(s(ConnectedScope {
            text: "desktop 00005e005301".into(),
            ..Default::default()
        }));
        assert!(!s(ConnectedScope {
            needs_review: true,
            ..Default::default()
        }));
        assert_eq!(
            ConnectedScope {
                switches: vec!["SW-TEST-1".into()],
                vlans: vec!["10".into()],
                ..Default::default()
            }
            .describe(),
            "switches SW-TEST-1; VLANs 10"
        );
    }
}
