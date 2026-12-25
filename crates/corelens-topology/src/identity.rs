//! One node per box. A collected device is known by several keys: its
//! serials, its base MAC, the addresses it owns (the one a collection
//! reached it on among them) and its interface MACs. Collections that share
//! a key are joined by union-find, strongest key first, unless an anti-key
//! says they are two boxes: two serials neither shares (a stack's members'
//! serials are all its own), another operating system or model family, or
//! the same name in two sites. A virtual router's, a cluster's or a vPC
//! domain's MAC, and a MAC two differently named boxes both carry (a
//! fabric's anycast gateway), never say which box it is. Nor does the
//! serial of a part an inventory lists after the chassis (a fabric
//! extender cabled to both switches of a pair, a cable with one serial at
//! both ends), and a base MAC or an address that two boxes of different
//! host names both give joins neither to the other.
//! A neighbour row names its far end by chassis id, management address and
//! system name, matched in that order — the strongest first; a name used in
//! two sites names neither unless the row says which site. A row seldom
//! gives all three, so what one row leaves out is taken from the rows that
//! agree on it (`Heard`) before any node is chosen: one box heard in two
//! replies is one node, whichever reply is read first.

use std::collections::{BTreeMap, BTreeSet};

use crate::ifname::{key, mac, Dialect};
use crate::model::*;

#[derive(Debug, Default)]
pub struct Identities {
    by_mac: BTreeMap<String, String>,
    by_ip: BTreeMap<String, String>,
    by_name: BTreeMap<String, Vec<String>>,
    by_serial: BTreeMap<String, String>,
    /// The site a node's name places it in, where its name says one.
    site_of: BTreeMap<String, String>,
    /// collected device_id → node id
    pub of_device: BTreeMap<String, String>,
    /// What each node is known to be, so a name match alone cannot
    /// fold a neighbour whose chassis or address says it is another box.
    /// Only chassis MACs: a collected device's base MAC, or the chassis ID
    /// a neighbour advertised. An interface MAC is not what LLDP names a
    /// box by (Junos's chassis ID is a base MAC no interface carries).
    macs_of: BTreeMap<String, BTreeSet<String>>,
    ips_of: BTreeMap<String, BTreeSet<String>>,
    /// MACs that two boxes with different serials both carry (a virtual
    /// MAC of a cluster or of a virtual router): the mark of neither.
    shared_macs: BTreeSet<String>,
    /// The nodes a collection logged into, which a name used by several
    /// boxes still names when only one of them was collected.
    collected: BTreeSet<String>,
    /// A placeholder's MACs that are one of its ports', not its chassis:
    /// they find the node, and contradict no chassis a row names it by.
    port_macs: BTreeMap<String, BTreeSet<String>>,
}

impl Identities {
    pub fn index(&mut self, node: &Node) {
        if node.kind == NodeKind::Collected {
            self.collected.insert(node.id.clone());
        }
        let ports = self.port_macs.get(&node.id);
        let chassis = self.macs_of.entry(node.id.clone()).or_default();
        if node.kind != NodeKind::Collected {
            chassis.extend(
                node.macs
                    .iter()
                    .filter(|m| !ports.is_some_and(|p| p.contains(*m)))
                    .cloned(),
            );
        }
        self.ips_of.entry(node.id.clone()).or_default().extend(
            node.addresses
                .iter()
                .map(|(ip, _, _, _)| ip.clone())
                .chain(node.mgmt_ip.clone()),
        );
        for m in node
            .macs
            .iter()
            .filter(|m| !self.shared_macs.contains(*m) && !never_identifies(m))
        {
            self.by_mac
                .entry(m.clone())
                .or_insert_with(|| node.id.clone());
        }
        for s in &node.serials {
            self.by_serial
                .entry(s.to_ascii_uppercase())
                .or_insert_with(|| node.id.clone());
        }
        for (ip, _, _, _) in &node.addresses {
            self.by_ip
                .entry(ip.clone())
                .or_insert_with(|| node.id.clone());
        }
        if let Some(ip) = &node.mgmt_ip {
            self.by_ip
                .entry(ip.clone())
                .or_insert_with(|| node.id.clone());
        }
        let n = name_key(&node.name);
        if !n.is_empty() {
            let ids = self.by_name.entry(n).or_default();
            if !ids.contains(&node.id) {
                ids.push(node.id.clone());
            }
        }
        if let Some(site) = site_in_name(&node.name) {
            self.site_of.entry(node.id.clone()).or_insert(site);
        }
    }

    /// The node a name alone points at. Where boxes in two sites share the
    /// name, the name's own domain picks one, and without one it names
    /// neither. A name several boxes carry (access points left with their
    /// default name) names none of them, unless only one of them was
    /// collected: a name is the weakest key, and taking the first of
    /// several folded boxes that their own MACs and addresses keep apart.
    fn by_name(&self, name: &str) -> Option<&String> {
        let ids = self.by_name.get(&name_key(name))?;
        let sites: BTreeSet<&String> = ids.iter().filter_map(|i| self.site_of.get(i)).collect();
        let candidates: Vec<&String> = if sites.len() < 2 {
            ids.iter().collect()
        } else {
            let site = site_in_name(name)?;
            ids.iter()
                .filter(|i| self.site_of.get(*i) == Some(&site))
                .collect()
        };
        match candidates[..] {
            [one] => Some(one),
            [] => None,
            _ => {
                let mut collected = candidates.iter().filter(|i| self.collected.contains(**i));
                match (collected.next(), collected.next()) {
                    (Some(one), None) => Some(one),
                    _ => None,
                }
            }
        }
    }

    /// A collected box's own chassis MACs (its base MAC).
    pub fn note_chassis(&mut self, id: &str, macs: &BTreeSet<String>) {
        self.macs_of
            .entry(id.to_string())
            .or_default()
            .extend(macs.iter().cloned());
    }

    /// A placeholder takes the name a row gave it, in place of the MAC or
    /// address it was known by until then.
    pub fn rename(&mut self, node: &mut Node, name: &str) {
        if let Some(ids) = self.by_name.get_mut(&name_key(&node.name)) {
            ids.retain(|i| i != &node.id);
        }
        self.site_of.remove(&node.id);
        node.name = shown_name(name);
        let renamed = node.clone();
        self.index(&renamed);
    }

    /// A placeholder's own port MAC, as its LLDP port ID gave it: the node
    /// is found by it, and it is not the chassis a later row is held to.
    /// A MAC another node has, or one shared by design, is not taken.
    pub fn note_port_mac(&mut self, node: &mut Node, m: &str) {
        if node.kind != NodeKind::Neighbor
            || never_identifies(m)
            || self.by_mac.get(m).is_some_and(|owner| owner != &node.id)
        {
            return;
        }
        if node.macs.insert(m.to_string()) {
            self.port_macs
                .entry(node.id.clone())
                .or_default()
                .insert(m.to_string());
        }
        self.by_mac
            .entry(m.to_string())
            .or_insert_with(|| node.id.clone());
    }

    /// The node a neighbour row points at: chassis id, then management
    /// address, then system name (domain stripped, case folded).
    pub fn find(
        &self,
        chassis: Option<&str>,
        ip: Option<&str>,
        name: Option<&str>,
        serial: Option<&str>,
    ) -> Option<String> {
        if let Some(m) = chassis.and_then(mac) {
            if let Some(id) = self.by_mac.get(&m) {
                return Some(id.clone());
            }
        }
        if let Some(s) = serial {
            if let Some(id) = self.by_serial.get(&s.to_ascii_uppercase()) {
                return Some(id.clone());
            }
        }
        if let Some(ip) = ip {
            if let Some(id) = self.by_ip.get(ip.trim()) {
                return Some(id.clone());
            }
        }
        if let Some(n) = name {
            if let Some(id) = self.by_name(n) {
                // A name match is the weakest; a chassis or address the
                // row gives that this node does not have says it is another box.
                let other_mac = chassis.and_then(mac).is_some_and(|m| {
                    self.macs_of
                        .get(id)
                        .is_some_and(|ms| !ms.is_empty() && !ms.contains(&m))
                });
                let other_ip = ip.map(str::trim).is_some_and(|a| {
                    self.ips_of
                        .get(id)
                        .is_some_and(|is| !is.is_empty() && !is.contains(a))
                });
                if !other_mac && !other_ip {
                    return Some(id.clone());
                }
            }
        }
        None
    }

    pub fn by_mac(&self, m: &str) -> Option<&String> {
        self.by_mac.get(m)
    }

    pub fn by_ip(&self, ip: &str) -> Option<&String> {
        self.by_ip.get(ip)
    }
}

/// What a row says of the box at the far end of a port, with what it left
/// out filled in from the rows that agree on it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    /// The chassis MAC, twelve hex digits.
    pub chassis: Option<String>,
    pub ip: Option<String>,
    pub name: Option<String>,
}

/// What the run's rows say of the boxes they heard, gathered before any
/// node is chosen. One neighbour row gives a chassis and an address, the
/// next the chassis and a name, another device's CDP the name and the
/// address, a controller's access-point list a name for an address: each
/// row is completed from the others, so every row about one box asks for
/// the same node. A fact is lent only where every row agrees on it: a
/// chassis two rows name differently lends no name, an address two chassis
/// give lends no chassis. An access point's own MAC in its controller's
/// list is not the chassis its LLDP sends, so it lends its name and is
/// never lent as a chassis.
#[derive(Debug, Default)]
pub struct Heard {
    /// chassis → name key → the spellings rows gave it
    names_of_mac: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    names_of_ip: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    ips_of_mac: BTreeMap<String, BTreeSet<String>>,
    macs_of_ip: BTreeMap<String, BTreeSet<String>>,
    macs_of_name: BTreeMap<String, BTreeSet<String>>,
    /// (device, index of its neighbour row) → what that device's rows
    /// about the one neighbour say between them.
    on_device: BTreeMap<(String, usize), Told>,
}

/// One neighbour as one device's rows speak of it. A device often
/// answers twice about a neighbour (two commands, or CDP and LLDP), and
/// neither reply need be whole: one gives the chassis and the far port,
/// the next the name and the far port. They are one neighbour where they
/// give the same chassis; or, where one of the two gives no chassis, the
/// same local port and the same name, or, where one gives no name either,
/// the same port at the far end. Two devices behind one port differ in
/// chassis or in name. The collection decides which neighbours to follow
/// by the same rule, so both see one neighbour where there is one.
struct HeardOnce {
    local: Option<String>,
    far_port: Option<String>,
    told: Told,
    rows: Vec<usize>,
}

impl HeardOnce {
    fn same_as(&self, other: &HeardOnce) -> bool {
        match (&self.told.chassis, &other.told.chassis) {
            (Some(a), Some(b)) => a == b,
            _ => {
                self.local.is_some()
                    && self.local == other.local
                    && match (&self.told.name, &other.told.name) {
                        (Some(a), Some(b)) => name_key(a) == name_key(b),
                        _ => self.far_port.is_some() && self.far_port == other.far_port,
                    }
            }
        }
    }

    /// Everything `other` adds: what this one has stands.
    fn take_in(&mut self, other: HeardOnce) {
        self.local = self.local.take().or(other.local);
        self.far_port = self.far_port.take().or(other.far_port);
        self.told.chassis = self.told.chassis.take().or(other.told.chassis);
        self.told.ip = self.told.ip.take().or(other.told.ip);
        self.told.name = self.told.name.take().or(other.told.name);
        self.rows.extend(other.rows);
    }
}

impl Heard {
    pub fn gather(devices: &[&DeviceIn]) -> Heard {
        let reached = reached_on(devices);
        let mut h = Heard::default();
        for d in devices {
            let dialect = Dialect::of(d.os.as_deref());
            let mut neighbours: Vec<HeardOnce> = Vec::new();
            for (i, r) in d.rows("neighbor").iter().enumerate() {
                if r.get("proto") == Some("lacp") {
                    continue;
                }
                let heard = HeardOnce {
                    // One port in any of the device's spellings of it.
                    local: r
                        .get("local_if")
                        .map(|p| crate::ifname::parse(dialect, p).key()),
                    far_port: r.get("rem_port_id").map(|p| p.trim().to_ascii_lowercase()),
                    told: told_by(r, &reached),
                    rows: vec![i],
                };
                match neighbours.iter_mut().find(|known| known.same_as(&heard)) {
                    Some(known) => known.take_in(heard),
                    None => neighbours.push(heard),
                }
            }
            for n in neighbours {
                let t = &n.told;
                h.named(t.chassis.as_ref(), t.ip.as_ref(), t.name.as_deref());
                h.chassis(t.chassis.as_ref(), t.ip.as_ref(), t.name.as_deref());
                for i in n.rows {
                    h.on_device.insert((d.device_id.clone(), i), n.told.clone());
                }
            }
            for r in d.rows("ap") {
                h.named(
                    r.get("ap_mac").and_then(mac).as_ref(),
                    r.get("ap_ip")
                        .and_then(crate::filters::usable_address)
                        .as_ref(),
                    r.get("ap_name"),
                );
                // The switch as the access point's own LLDP heard it.
                let (m, ip) = (
                    r.get("nbr_chassis").and_then(mac),
                    r.get("nbr_ip").and_then(crate::filters::usable_address),
                );
                h.named(m.as_ref(), ip.as_ref(), r.get("nbr_switch"));
                h.chassis(m.as_ref(), ip.as_ref(), r.get("nbr_switch"));
            }
        }
        h
    }

    /// A name that can name a box: not a MAC, not empty.
    fn usable_name(name: Option<&str>) -> Option<&str> {
        name.map(str::trim)
            .filter(|n| mac(n).is_none() && !name_key(n).is_empty())
    }

    /// The name a row gives a MAC and an address.
    fn named(&mut self, m: Option<&String>, ip: Option<&String>, name: Option<&str>) {
        let Some(n) = Self::usable_name(name) else {
            return;
        };
        for (known, key) in [(&mut self.names_of_mac, m), (&mut self.names_of_ip, ip)] {
            if let Some(key) = key {
                known
                    .entry(key.clone())
                    .or_default()
                    .entry(name_key(n))
                    .or_default()
                    .insert(n.to_string());
            }
        }
    }

    /// The chassis a row gives an address and a name.
    fn chassis(&mut self, m: Option<&String>, ip: Option<&String>, name: Option<&str>) {
        let Some(m) = m else { return };
        if let Some(n) = Self::usable_name(name) {
            self.macs_of_name
                .entry(name_key(n))
                .or_default()
                .insert(m.clone());
        }
        if let Some(ip) = ip {
            self.ips_of_mac
                .entry(m.clone())
                .or_default()
                .insert(ip.clone());
            self.macs_of_ip
                .entry(ip.clone())
                .or_default()
                .insert(m.clone());
        }
    }

    /// The one name the rows give, in its fullest spelling: one name key,
    /// and no two spellings that place it in different sites.
    fn one_name(names: Option<&BTreeMap<String, BTreeSet<String>>>) -> Option<String> {
        let mut keys = names?.values();
        let (spellings, None) = (keys.next()?, keys.next()) else {
            return None;
        };
        let sites: BTreeSet<String> = spellings.iter().filter_map(|n| site_in_name(n)).collect();
        if sites.len() > 1 {
            return None;
        }
        spellings
            .iter()
            .max_by_key(|n| (n.len(), std::cmp::Reverse(n.as_str())))
            .cloned()
    }

    fn only(set: Option<&BTreeSet<String>>) -> Option<&String> {
        let mut items = set?.iter();
        match (items.next(), items.next()) {
            (Some(one), None) => Some(one),
            _ => None,
        }
    }

    /// A row's own chassis, address and name, each one it lacks taken from
    /// the rows that agree on it: the chassis by its address, the address
    /// by its chassis, the name by its chassis and then by its address.
    pub fn complete(&self, own: Told) -> Told {
        let chassis = own.chassis.or_else(|| {
            let ip = own.ip.as_ref()?;
            let m = Self::only(self.macs_of_ip.get(ip))?;
            // The address is that chassis's only one, as it is the address's.
            Self::only(self.ips_of_mac.get(m)).map(|_| m.clone())
        });
        let ip = own.ip.or_else(|| {
            let m = chassis.as_ref()?;
            let ip = Self::only(self.ips_of_mac.get(m))?;
            Self::only(self.macs_of_ip.get(ip)).map(|_| ip.clone())
        });
        // The chassis's name where any row names the chassis; names it is
        // given that disagree are not settled by its address.
        let name =
            own.name.or_else(
                || match chassis.as_ref().and_then(|m| self.names_of_mac.get(m)) {
                    Some(names) => Self::one_name(Some(names)),
                    None => ip
                        .as_ref()
                        .and_then(|a| Self::one_name(self.names_of_ip.get(a))),
                },
            );
        Told { chassis, ip, name }
    }

    /// What `device`'s neighbour row `index` says of its far end together
    /// with that device's other rows about the same neighbour, each fact
    /// still lacking taken from the rows of the run that agree on it.
    pub fn told(&self, device: &str, index: usize, own: Told) -> Told {
        let together = self
            .on_device
            .get(&(device.to_string(), index))
            .cloned()
            .unwrap_or(own);
        self.complete(together)
    }

    /// Whether this name and this chassis are one box's in every row: no
    /// row gives the name another chassis, none gives the chassis another name.
    pub fn one_box(&self, name: &str, m: &str) -> bool {
        Self::only(self.macs_of_name.get(&name_key(name))).is_some_and(|one| one == m)
            && self
                .names_of_mac
                .get(m)
                .is_some_and(|names| names.len() == 1)
    }
}

/// The addresses the collections reached their devices on.
pub fn reached_on<'a>(devices: &[&'a DeviceIn]) -> BTreeSet<&'a str> {
    devices.iter().map(|d| d.host.trim()).collect()
}

/// What a neighbour row itself says of its far end. A system name that is
/// a MAC is no name; a chassis ID that is a word rather than a MAC (a
/// host's own name, where it sends no system name) is the name it is known
/// by. 0.0.0.0, the loopback or a link-local address names nobody, unless a
/// collection reached a device on it; the first address in the list that
/// can name one is taken.
pub fn told_by(r: &Row, reached: &BTreeSet<&str>) -> Told {
    let chassis = r.get("rem_chassis_id");
    let word = chassis
        .map(str::trim)
        .filter(|c| mac(c).is_none() && c.parse::<std::net::IpAddr>().is_err());
    Told {
        chassis: chassis.and_then(mac),
        ip: r.get("rem_mgmt_ip").and_then(|s| {
            s.split([',', ' ']).map(str::trim).find_map(|a| {
                crate::filters::usable_address(a)
                    .or_else(|| reached.contains(a).then(|| a.to_string()))
            })
        }),
        name: match r.get("rem_sysname") {
            Some(n) if mac(n).is_some() => None,
            Some(n) => Some(n.to_string()),
            None => word.map(str::to_string),
        },
    }
}

/// A name that stands in for one nobody gave: a MAC or an address.
pub fn stand_in_name(name: &str) -> bool {
    mac(name).is_some() || name.trim().parse::<std::net::IpAddr>().is_ok() || name == UNNAMED
}

/// What a neighbour that gave no name, no address and no chassis is called.
pub const UNNAMED: &str = "unnamed neighbour";

/// A name as a node shows it: without the `(serial)` NX-OS appends.
pub fn shown_name(name: &str) -> String {
    name.split('(').next().unwrap_or(name).trim().to_string()
}

/// A MAC as it is written, `02:00:00:00:a0:48`, from its twelve hex digits.
pub fn written_mac(m: &str) -> String {
    match mac(m) {
        Some(hex) => hex
            .as_bytes()
            .chunks(2)
            .map(|pair| String::from_utf8_lossy(pair).into_owned())
            .collect::<Vec<_>>()
            .join(":"),
        None => m.to_string(),
    }
}

/// A system name reduced to what identifies it: case folded, any
/// `(serial)` NX-OS appends dropped, the domain dropped unless the name is
/// an address.
pub fn name_key(name: &str) -> String {
    let mut n = name.trim().to_ascii_lowercase();
    if let Some(i) = n.find('(') {
        n.truncate(i);
    }
    let n = n.trim().to_string();
    if n.parse::<std::net::IpAddr>().is_ok() {
        return n;
    }
    n.split('.').next().unwrap_or("").to_string()
}

/// The site a fully qualified name places a box in: its domain,
/// `fw1.site-a.example.net` → `site-a.example.net`. `None` for a bare name
/// or an address.
pub fn site_in_name(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_lowercase();
    let n = n.split('(').next().unwrap_or("").trim();
    if n.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }
    n.split_once('.')
        .map(|(_, d)| d.to_string())
        .filter(|d| !d.is_empty())
}

/// A MAC shared by design, which never says which box carries it: a
/// virtual router's (HSRP, VRRP, GLBP), a cluster's virtual MAC, or a vPC
/// domain's system MAC (`00:23:04:ee:be:xx`, Cisco's NX-OS vPC guide).
pub fn never_identifies(m: &str) -> bool {
    crate::filters::is_virtual_router_mac(m)
        || crate::filters::is_cluster_mac(m)
        || mac(m).is_some_and(|m| m.starts_with("002304eebe"))
}

/// A model's family: what it is called before its first digit, so a
/// `WS-C2960X-24TS-L` and a `FortiGate-100F` are two families and two
/// readings of one model are one.
fn model_family(model: &str) -> Option<String> {
    let f: String = model
        .trim()
        .to_ascii_lowercase()
        .chars()
        .take_while(|c| !c.is_ascii_digit())
        .collect();
    let f = f
        .trim_matches(|c: char| c == '-' || c == ' ' || c == '_')
        .to_string();
    (!f.is_empty()).then_some(f)
}

/// The serial NX-OS puts in a CDP device id, `N9K-1(FDO12345678)`.
pub fn serial_in_name(name: &str) -> Option<String> {
    let open = name.find('(')?;
    let close = name[open..].find(')')? + open;
    let s = name[open + 1..close].trim();
    (s.len() >= 6 && s.chars().all(|c| c.is_ascii_alphanumeric())).then(|| s.to_string())
}

fn first<'a>(rows: &'a [Row], col: &str) -> Option<&'a str> {
    rows.iter().find_map(|r| r.get(col))
}

/// The default gateway a switch that does not route is set with, with the
/// command whose reply states it.
pub fn stated_gateway(d: &DeviceIn) -> Option<(std::net::IpAddr, &str)> {
    ["device", "ip_address"]
        .iter()
        .flat_map(|t| d.rows(t))
        .find_map(|r| {
            let ip = r
                .extra
                .get(corelens_discover::defaultroute::STATED_GATEWAY)?
                .as_str()?
                .trim()
                .parse()
                .ok()?;
            Some((ip, r.command.as_str()))
        })
}

/// The name a device's prompt shows, where its own tables give none: enough
/// to tell devices apart before a run's tables are read.
pub fn prompt_name(prompt: &str) -> Option<String> {
    // An unsaved configuration is marked in front of the name (`* name #`).
    let p = prompt.trim().trim_start_matches(['*', '!', ' ']);
    let p = p.trim_end_matches(['#', '>', '$', ' ']);
    let p = p.rsplit('@').next().unwrap_or(p);
    let p = p
        .split([':', '(', ' '])
        .next()
        .unwrap_or("")
        .trim_matches(['[', ']', '<', '>']);
    (!p.is_empty()).then(|| p.to_string())
}

/// The name a prompt shows on a device running `os`. ExtremeXOS counts the
/// commands typed in the session after the name (`name.3 #`): the count is
/// no part of the name and differs with the command the prompt was read
/// at, so it is cut.
pub fn prompt_name_on(os: Option<&str>, prompt: &str) -> Option<String> {
    let name = prompt_name(prompt)?;
    Some(match os {
        Some("extreme_exos") => corelens_discover::cli::without_command_count(&name).to_string(),
        _ => name,
    })
}

/// The role a collection states for a device. `unknown` is the
/// collector's word for a version text none of its catalog's hints read a
/// role out of: no role was concluded, and the device's own tables and
/// model are left to say what it is.
fn stated_role(role: Option<&str>) -> Option<String> {
    role.map(str::trim)
        .filter(|r| !r.is_empty() && !r.eq_ignore_ascii_case("unknown"))
        .map(str::to_string)
}

/// The name a prompt shows, folded as `name_key` folds a host name, for
/// telling two readings apart where a reading's own tables gave no host
/// name. Not every prompt names its box: an ASA's is followed by its
/// failover role and state or its context (`fw/pri/act`), which are cut;
/// an unsaved configuration is marked in front (`* name.3 #`); and IOS
/// XR's begins with the route processor's location, which is the same on
/// every router, so such a prompt names nothing.
fn prompt_key(prompt: &str) -> Option<String> {
    let p = prompt.trim().trim_start_matches(['*', '!', ' ']);
    if p.split(':').next().is_some_and(|head| head.contains('/')) && p.contains(':') {
        return None;
    }
    let name = prompt_name(p)?;
    let name = name_key(name.split('/').next().unwrap_or(""));
    (!name.is_empty()).then_some(name)
}

/// How many characters of a host name the shortest prompt shows: IOS cuts
/// the name in its prompt to twenty.
const PROMPT_SHOWS: usize = 20;

/// Whether two names, each with whether it is the box's own host name
/// (not one its prompt shows), can be one box's. Two host names are one
/// only when they are the same. A name off a prompt is also the same as a
/// longer one it begins: a prompt may show a host name cut short. Only a
/// name long enough to have been cut, or `R1` would be `R10`.
fn names_agree(a: &(String, bool), b: &(String, bool)) -> bool {
    if a.0 == b.0 {
        return true;
    }
    if a.1 && b.1 {
        return false;
    }
    let (short, long) = if a.0.len() <= b.0.len() {
        (a, b)
    } else {
        (b, a)
    };
    // The one cut short is the one off a prompt.
    !short.1 && short.0.len() >= PROMPT_SHOWS && long.0.starts_with(short.0.as_str())
}

/// What one collection read of the box it reached.
struct Reading {
    name: String,
    /// What the reading calls its box, for keeping two boxes apart: its
    /// host name, or the name its prompt shows, and which of the two it
    /// is. Never the address it was dialled at, which names the dial. None
    /// where neither names it.
    called: Option<(String, bool)>,
    site: Option<String>,
    os: Option<String>,
    family: Option<String>,
    /// The serials that say which box it is: its chassis's, and each
    /// member's where it is a stack.
    serials: BTreeSet<String>,
    /// The serials of what is fitted to it or cabled to it, as its
    /// inventory lists them: a power supply, a transceiver, a fabric
    /// extender. A neighbour may name it by one; none says which box it is,
    /// since a part can be listed by two boxes.
    parts: BTreeSet<String>,
    base_macs: BTreeSet<String>,
    macs: BTreeSet<String>,
    /// MACs of its own that are no interface's in its replies: its own in
    /// every table, and no key two collections are joined by.
    other_macs: BTreeSet<String>,
    addresses: Vec<Address>,
    /// Its own addresses that can name it: not a virtual router's address.
    owned: BTreeSet<String>,
}

fn reading(d: &DeviceIn) -> Reading {
    let dev = d.rows("device");
    let named = first(dev, "hostname").is_some();
    let name = first(dev, "hostname")
        .map(str::to_string)
        .or_else(|| prompt_name_on(d.os.as_deref(), &d.prompt))
        .unwrap_or_else(|| d.host.clone());
    let called = if named {
        Some((name_key(&name), true)).filter(|(n, _)| !n.is_empty())
    } else {
        prompt_key(&d.prompt).map(|n| (n, false))
    };
    // An inventory lists the chassis and everything in it and on it. The
    // device's own account of itself (`show version`) and the inventory's
    // chassis say which box this is; the rest are parts. A fabric extender
    // cabled to both switches of a pair is in the inventory of both, and a
    // direct-attach cable gives one serial at both of its ends: read as
    // the device's own, either made two switches one.
    let serials_of = |r: &Row| -> Vec<String> {
        r.list("serial")
            .iter()
            .map(|s| s.trim_matches(['[', ']', '"', '\'']).to_ascii_uppercase())
            .filter(|s| s.len() >= 4)
            .collect()
    };
    let chassis = chassis_row(dev, |r| !serials_of(r).is_empty());
    let mut serials: BTreeSet<String> = BTreeSet::new();
    let mut parts: BTreeSet<String> = BTreeSet::new();
    for (i, r) in dev.iter().enumerate() {
        let listed = serials_of(r);
        if listed.is_empty() {
            continue;
        }
        if is_inventory_command(&r.command) && chassis != Some(i) {
            parts.extend(listed);
        } else {
            serials.extend(listed);
        }
    }
    // A stack's members are one switch, so their serials are its
    // identity; an HA pair's are two boxes, each collected on its own.
    for r in d
        .rows("ha_pair")
        .iter()
        .filter(|r| stack_kind_of(&r.command).is_some())
    {
        if let Some(s) = r.get("serial") {
            serials.insert(s.to_ascii_uppercase());
        }
    }
    serials.retain(|s| s.len() >= 4);
    parts.retain(|s| !serials.contains(s));
    let mut macs: BTreeSet<String> = BTreeSet::new();
    for r in dev {
        if let Some(m) = r.get("base_mac").and_then(mac) {
            macs.insert(m);
        }
    }
    // A stack member's own MAC is the stack's: a neighbour naming it
    // names this box.
    for r in d
        .rows("ha_pair")
        .iter()
        .filter(|r| stack_kind_of(&r.command).is_some())
    {
        if let Some(m) = r.get("mac").and_then(mac) {
            macs.insert(m);
        }
    }
    let base_macs = macs.clone();
    for r in d.rows("interface") {
        if let Some(m) = r.get("mac").and_then(mac) {
            macs.insert(m);
        }
    }
    // A second MAC the box answers on that its replies give no interface
    // for (a UniFi switch's `service_mac`, one above its base MAC, which
    // the switch upstream learns on the port facing it). The collection
    // keeps it beside the device row's columns. It is the box's own, so a
    // table that learned it has learned this box; it joins no collections.
    let other_macs: BTreeSet<String> = dev
        .iter()
        .filter_map(|r| r.extra.get("service_mac"))
        .filter_map(|v| v.as_str())
        .filter_map(mac)
        .collect();
    let dialect = Dialect::of(d.os.as_deref());
    let mut addresses = Vec::new();
    for r in d.rows("ip_address") {
        let Some(ip) = r.get("ip") else { continue };
        let (ip, plen) = split_prefix(ip, r.get("prefixlen"));
        // An interface with no address prints 0.0.0.0, or a word; and an
        // address in the loopback range (an ASA's `Virtual0` has
        // 127.1.0.1) is the same on every box and reaches none.
        if !ip
            .parse::<std::net::IpAddr>()
            .is_ok_and(|a| !a.is_unspecified() && !a.is_loopback())
        {
            continue;
        }
        let mgmt = ip == d.host;
        note_address(
            &mut addresses,
            dialect,
            (ip, r.get("interface").map(str::to_string), plen, mgmt),
        );
    }
    // IOS's brief table and NX-OS's JSON carry no length; where no other
    // command gave it, the connected route over the address says it.
    for (ip, _, plen, _) in addresses.iter_mut() {
        if plen.is_none() {
            *plen = connected_len(d, ip);
        }
    }
    let virtual_ips: BTreeSet<String> = d
        .rows("fhrp")
        .iter()
        .filter_map(|r| r.get("vip"))
        .map(|v| v.trim().to_string())
        .collect();
    let owned = addresses
        .iter()
        .map(|(ip, _, _, _)| ip.clone())
        .filter(|ip| !virtual_ips.contains(ip))
        .collect();
    let site = dev
        .iter()
        .find_map(|r| {
            r.extra
                .get("site")
                .and_then(|v| v.as_str())
                .map(str::to_ascii_lowercase)
        })
        .or_else(|| site_in_name(&name));
    let family = own_model(dev).and_then(model_family);
    Reading {
        name,
        called,
        site,
        os: d.os.as_deref().and_then(os_family),
        family,
        serials,
        parts,
        base_macs,
        macs,
        other_macs,
        addresses,
        owned,
    }
}

/// Whether a `device` row came from a command that lists a device's
/// hardware item by item (`show inventory` and its spellings), by the
/// catalog step it is recorded under.
fn is_inventory_command(command: &str) -> bool {
    command.to_ascii_lowercase().contains("inventory")
}

/// Which of a device's rows is its inventory's chassis, among the
/// inventory rows that `counts`: the first whose item is named the chassis
/// or the rack (`Chassis`, `chassis ASR-9006`, `Rack 0`), and the first
/// listed where none is, or where the rows were kept without their items'
/// names. An inventory usually begins with the chassis; a modular router
/// may list its route processor first and its chassis last.
///
/// By the item's name alone, never its description: a power supply and a
/// fan are described as the chassis's (`… Chassis Power Supply`), and a
/// fabric extender's own chassis is named after the extender (`FEX 101
/// CHASSIS`).
fn chassis_row(dev: &[Row], counts: impl Fn(&Row) -> bool) -> Option<usize> {
    let listed = || {
        dev.iter()
            .enumerate()
            .filter(|(_, r)| is_inventory_command(&r.command) && counts(r))
    };
    let named_so = |r: &Row| {
        r.extra
            .get("inventory_item")
            .and_then(|v| v.as_str())
            .map(|item| {
                item.trim_matches(['[', ']', '"', '\'', ' '])
                    .to_ascii_lowercase()
            })
            .is_some_and(|item| item.starts_with("chassis") || item.starts_with("rack"))
    };
    listed()
        .find(|(_, r)| named_so(r))
        .or_else(|| listed().next())
        .map(|(i, _)| i)
}

/// The device's model among its rows: the first row that gives one, and
/// where that row is an inventory's, the chassis's rather than whatever
/// item the inventory lists first.
fn own_model(dev: &[Row]) -> Option<&str> {
    let (_, first) = dev
        .iter()
        .enumerate()
        .find(|(_, r)| r.get("model").is_some())?;
    if !is_inventory_command(&first.command) {
        return first.get("model");
    }
    chassis_row(dev, |r| r.get("model").is_some())
        .and_then(|i| dev[i].get("model"))
        .or_else(|| first.get("model"))
}

/// The operating system a collection says which kind of box it is by. A
/// collection read through the SNMP fallback, or one whose system was not
/// told, says nothing either way; two catalogs for one system are one.
fn os_family(os: &str) -> Option<String> {
    let os = os.trim().to_ascii_lowercase();
    match os.as_str() {
        "" | "snmp" | "generic" | "unknown" => None,
        "cumulus_nvue" => Some("cumulus".into()),
        _ => Some(os),
    }
}

/// Union-find over the collections of one run, with each set's anti-keys.
struct Sets {
    parent: Vec<usize>,
    serials: Vec<BTreeSet<String>>,
    os: Vec<Option<String>>,
    family: Vec<Option<String>>,
    site: Vec<Option<String>>,
    /// What its collections call their boxes: the host names they gave
    /// themselves, folded as `name_key` folds them, and, for a collection
    /// whose tables gave none, the name its prompt shows. Each with
    /// whether it is a host name.
    names: Vec<BTreeSet<(String, bool)>>,
}

impl Sets {
    fn new(r: &[Reading]) -> Self {
        Sets {
            parent: (0..r.len()).collect(),
            serials: r.iter().map(|x| x.serials.clone()).collect(),
            os: r.iter().map(|x| x.os.clone()).collect(),
            family: r.iter().map(|x| x.family.clone()).collect(),
            site: r.iter().map(|x| x.site.clone()).collect(),
            names: r
                .iter()
                .map(|x| x.called.iter().cloned().collect())
                .collect(),
        }
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    /// Two sets that say they are different boxes.
    fn apart(&self, a: usize, b: usize) -> bool {
        let differ =
            |x: &Option<String>, y: &Option<String>| matches!((x, y), (Some(x), Some(y)) if x != y);
        (!self.serials[a].is_empty()
            && !self.serials[b].is_empty()
            && self.serials[a].is_disjoint(&self.serials[b]))
            || differ(&self.os[a], &self.os[b])
            || differ(&self.family[a], &self.family[b])
            || differ(&self.site[a], &self.site[b])
    }

    /// Joins the sets of `a` and `b` unless an anti-key keeps them apart.
    fn join(&mut self, a: usize, b: usize) -> bool {
        self.join_by(a, b, false)
    }

    /// Joins the sets of `a` and `b` on a key a pair of boxes can share
    /// by design: a base MAC (a pair configured with one system MAC gives
    /// it as its own) or an address (a gateway address both hold). Such a
    /// key does not join two sets that call themselves by different
    /// names, by their own host names or, where no table gave one, by the
    /// names their prompts show: with a serial read on only one of them,
    /// or on neither, nothing else would keep a redundant pair apart.
    fn join_shareable(&mut self, a: usize, b: usize) -> bool {
        self.join_by(a, b, true)
    }

    fn join_by(&mut self, a: usize, b: usize, shareable: bool) -> bool {
        let (ra, rb) = (self.root(a), self.root(b));
        if ra == rb {
            return true;
        }
        if self.apart(ra, rb) {
            return false;
        }
        if shareable
            && !self.names[ra].is_empty()
            && !self.names[rb].is_empty()
            && !self.names[ra]
                .iter()
                .any(|x| self.names[rb].iter().any(|y| names_agree(x, y)))
        {
            return false;
        }
        let (keep, gone) = if ra < rb { (ra, rb) } else { (rb, ra) };
        self.parent[gone] = keep;
        let s = std::mem::take(&mut self.serials[gone]);
        self.serials[keep].extend(s);
        let n = std::mem::take(&mut self.names[gone]);
        self.names[keep].extend(n);
        for v in [&mut self.os, &mut self.family, &mut self.site] {
            if v[keep].is_none() {
                v[keep] = v[gone].take();
            }
        }
        true
    }
}

pub fn collected_nodes(devices: &[&DeviceIn], graph: &mut Graph, ids: &mut Identities) {
    let readings: Vec<Reading> = devices.iter().map(|d| reading(d)).collect();
    let mut sets = Sets::new(&readings);
    // The strongest keys first: a serial, then a base MAC, then the address
    // a collection reached the box on, owned by another collection.
    let mut by_key: BTreeMap<(u8, String), Vec<usize>> = BTreeMap::new();
    for (i, r) in readings.iter().enumerate() {
        for s in &r.serials {
            by_key.entry((0, s.clone())).or_default().push(i);
        }
        for m in r.base_macs.iter().filter(|m| !never_identifies(m)) {
            by_key.entry((1, m.clone())).or_default().push(i);
        }
    }
    for ((strength, _), members) in &by_key {
        for (k, a) in members.iter().enumerate() {
            for b in &members[k + 1..] {
                if *strength == 0 {
                    sets.join(*a, *b);
                } else {
                    sets.join_shareable(*a, *b);
                }
            }
        }
    }
    for (j, d) in devices.iter().enumerate() {
        let host = d.host.trim();
        for (i, r) in readings.iter().enumerate() {
            if i != j && r.owned.contains(host) {
                sets.join_shareable(i, j);
            }
        }
    }
    // Interface MACs last, and not between collections that call
    // themselves by different names, by host name or by prompt: a MAC two
    // differently named boxes carry is a shared one.
    let mut carriers: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, r) in readings.iter().enumerate() {
        for m in r.macs.iter().filter(|m| !never_identifies(m)) {
            carriers.entry(m.clone()).or_default().push(i);
        }
    }
    for members in carriers.values() {
        for (k, a) in members.iter().enumerate() {
            for b in &members[k + 1..] {
                let (x, y) = (&readings[*a], &readings[*b]);
                let two_names =
                    matches!((&x.called, &y.called), (Some(x), Some(y)) if !names_agree(x, y));
                if !two_names {
                    sets.join(*a, *b);
                }
            }
        }
    }
    // A MAC carried by two boxes after all that names neither of them.
    for (m, members) in &carriers {
        let roots: BTreeSet<usize> = members.iter().map(|i| sets.root(*i)).collect();
        if roots.len() > 1 {
            ids.shared_macs.insert(m.clone());
        }
    }
    // A part's serial finds the box that lists it (CDP on a modular
    // switch may name the chassis where `show version` names the
    // supervisor), unless two boxes list it.
    let mut part_roots: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for (i, r) in readings.iter().enumerate() {
        let root = sets.root(i);
        for p in &r.parts {
            part_roots.entry(p.clone()).or_default().insert(root);
        }
    }
    let mut node_of_root: BTreeMap<usize, String> = BTreeMap::new();
    for (i, (d, r)) in devices.iter().zip(readings).enumerate() {
        let root = sets.root(i);
        if let Some(node_id) = node_of_root.get(&root).cloned() {
            if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == node_id) {
                n.device_ids.push(d.device_id.clone());
                n.serials.extend(r.serials);
                n.macs.extend(r.macs);
                n.macs.extend(r.other_macs);
                let dialect = Dialect::of(d.os.as_deref());
                for a in r.addresses {
                    note_address(&mut n.addresses, dialect, a);
                }
                let clone = n.clone();
                ids.index(&clone);
            }
            ids.note_chassis(&node_id, &r.base_macs);
            ids.of_device.insert(d.device_id.clone(), node_id);
            continue;
        }
        let dev = d.rows("device");
        let node = Node {
            id: format!("n-{}", d.device_id),
            name: r.name,
            kind: NodeKind::Collected,
            os: d.os.clone(),
            role: stated_role(d.role.as_deref()),
            // And one form of the model. A controller's version text
            // shortens it, so that is read only where nothing else names it.
            model: own_model(dev)
                .or_else(|| {
                    dev.iter()
                        .find_map(|r| r.extra.get("model_code").and_then(|v| v.as_str()))
                })
                .and_then(corelens_discover::model::written),
            // One form from whichever engine read it, so a run with the
            // other finds no change in the release.
            version: first(dev, "os_version").and_then(corelens_discover::release::normalised),
            serials: r.serials,
            macs: r.macs.into_iter().chain(r.other_macs).collect(),
            addresses: r.addresses,
            mgmt_ip: Some(d.host.clone()).filter(|h| h.parse::<std::net::IpAddr>().is_ok()),
            stack_kind: None,
            members: Vec::new(),
            pair: None,
            device_ids: vec![d.device_id.clone()],
            platform: own_model(dev).map(str::to_string),
            capabilities: Vec::new(),
            routes: routes_of(d),
        };
        node_of_root.insert(root, node.id.clone());
        ids.of_device.insert(d.device_id.clone(), node.id.clone());
        ids.index(&node);
        ids.note_chassis(&node.id, &r.base_macs);
        graph.nodes.push(node);
    }
    for (part, roots) in part_roots {
        let mut roots = roots.into_iter();
        if let (Some(root), None) = (roots.next(), roots.next()) {
            if let Some(id) = node_of_root.get(&root) {
                ids.by_serial.entry(part).or_insert_with(|| id.clone());
            }
        }
    }
}

/// A collected device that names no MAC of its own — a FortiGate's
/// interface replies carry none — takes the MAC a neighbour's ARP table
/// gives for one of its own addresses, so placement can find it.
/// Only an address no other node claims, and a MAC no other node has.
pub fn macs_from_arp(devices: &[&DeviceIn], graph: &mut Graph, ids: &mut Identities) {
    let mut claims: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for n in &graph.nodes {
        for (ip, _, _, _) in &n.addresses {
            claims.entry(ip.as_str()).or_default().insert(n.id.as_str());
        }
    }
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for d in devices {
        let seen_by = ids.of_device.get(&d.device_id);
        for r in d.rows("arp") {
            let (Some(ip), Some(m)) = (r.get("ip"), r.get("mac").and_then(mac)) else {
                continue;
            };
            if crate::filters::is_virtual_router_mac(&m) {
                continue;
            }
            let Some(owners) = claims.get(ip.trim()) else {
                continue;
            };
            let [owner] = owners.iter().collect::<Vec<_>>()[..] else {
                continue;
            };
            if Some(&owner.to_string()) == seen_by || ids.by_mac(&m).is_some() {
                continue;
            }
            found.entry(owner.to_string()).or_default().insert(m);
        }
    }
    for (id, macs) in found {
        let Some(n) = graph
            .nodes
            .iter_mut()
            .find(|n| n.id == id && n.kind == NodeKind::Collected && n.macs.is_empty())
        else {
            continue;
        };
        n.macs = macs;
        let clone = n.clone();
        ids.index(&clone);
    }
}

/// A neighbour that advertised no management address (a Juniper EX over
/// LLDP, a FortiSwitch) takes the address an ARP table has for its chassis
/// MAC, or for the MAC it names its port by (a host that gives a word for
/// its chassis): the ARP table of the device that heard it, and where that
/// has none, every other collected device's. Of several addresses for one
/// MAC (a switch answering on several VLANs), the one on the hearing
/// device's management subnet, then one on a subnet any collection was
/// reached on, then the lowest; the others are kept beside it, not as
/// management. A node whose chosen address another node already has is
/// left alone. Each address taken is recorded in `graph.arp_addresses` with
/// the table that gave it: a switch that lists addresses beside its
/// forwarding table feeds the same rows, and the note says which it was.
/// Where several tables give the chosen address, an ARP table is the one
/// recorded before such a forwarding table, and of two alike the device
/// read first.
pub fn addresses_from_arp(devices: &[&DeviceIn], graph: &mut Graph, ids: &mut Identities) {
    use std::net::IpAddr;
    // (network, prefix) of every collected node's management address.
    let subnet_of = |n: &Node| -> Vec<(IpAddr, u8)> {
        n.addresses
            .iter()
            .filter(|(ip, _, len, _)| len.is_some() && Some(ip) == n.mgmt_ip.as_ref())
            .filter_map(|(ip, _, len, _)| Some((ip.parse().ok()?, (*len)?)))
            .collect()
    };
    let reached_subnets: Vec<(IpAddr, u8)> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Collected)
        .flat_map(subnet_of)
        .collect();
    // MAC → (device, command, address), every ARP table in device order.
    let mut seen: BTreeMap<String, Vec<(&DeviceIn, &str, IpAddr)>> = BTreeMap::new();
    for d in devices {
        for r in d.rows("arp") {
            let (Some(m), Some(ip)) = (
                r.get("mac").and_then(mac),
                r.get("ip").and_then(|i| i.trim().parse::<IpAddr>().ok()),
            ) else {
                continue;
            };
            let list = seen.entry(m).or_default();
            if !list
                .iter()
                .any(|(o, _, a)| o.device_id == d.device_id && *a == ip)
            {
                list.push((d, r.command.as_str(), ip));
            }
        }
    }
    for d in devices {
        let Some(from) = ids.of_device.get(&d.device_id).cloned() else {
            continue;
        };
        let local_subnets = graph.node(&from).map(subnet_of).unwrap_or_default();
        for r in d.rows("neighbor") {
            if r.get("proto") == Some("lacp")
                || r.get("rem_mgmt_ip").is_some_and(|s| {
                    s.split([',', ' '])
                        .any(|a| crate::filters::usable_address(a).is_some())
                })
            {
                continue;
            }
            // The chassis first, then the port's own MAC: the first of
            // them that is a placeholder with no address and is in a table.
            let known = [r.get("rem_chassis_id"), r.get("rem_port_id")]
                .into_iter()
                .flatten()
                .filter_map(mac)
                .find_map(|m| {
                    let id = ids.by_mac(&m)?.clone();
                    let node = graph.node(&id)?;
                    (node.kind == NodeKind::Neighbor
                        && node.mgmt_ip.is_none()
                        && node.addresses.is_empty())
                    .then_some(())?;
                    Some((id, seen.get(&m)?, m))
                });
            let Some((id, all, m)) = known else {
                continue;
            };
            // The hearing device's own table first; the others only where it has none.
            let own: Vec<_> = all
                .iter()
                .filter(|(o, ..)| o.device_id == d.device_id)
                .collect();
            let candidates: Vec<_> = if own.is_empty() {
                all.iter().collect()
            } else {
                own
            };
            // Between tables that give the same address, an ARP table
            // before a forwarding table that lists addresses, and then the
            // device read first.
            let rank = |by: &DeviceIn, command: &str, ip: &IpAddr| {
                (
                    local_subnets.iter().any(|s| within(*ip, *s)),
                    reached_subnets.iter().any(|s| within(*ip, *s)),
                    std::cmp::Reverse(*ip),
                    table_printed_by(by, command) == AddressSource::Arp,
                )
            };
            let Some(&&(by, command, chosen)) = candidates
                .iter()
                .rev()
                .max_by_key(|(by, command, ip)| rank(by, command, ip))
            else {
                continue;
            };
            if ids
                .by_ip(&chosen.to_string())
                .is_some_and(|other| *other != id)
            {
                continue;
            }
            let mut rest: Vec<IpAddr> = candidates
                .iter()
                .map(|(_, _, ip)| *ip)
                .filter(|ip| *ip != chosen)
                .collect();
            rest.sort();
            rest.dedup();
            let by_name = ids
                .of_device
                .get(&by.device_id)
                .and_then(|n| graph.node(n))
                .map(|n| n.name.clone())
                .unwrap_or_else(|| by.device_id.clone());
            let Some(n) = graph.nodes.iter_mut().find(|n| n.id == id) else {
                continue;
            };
            n.mgmt_ip = Some(chosen.to_string());
            n.addresses.push((chosen.to_string(), None, None, true));
            for ip in &rest {
                n.addresses.push((ip.to_string(), None, None, false));
            }
            let source = table_printed_by(by, command);
            let note = format!(
                "{} advertised no address; the {} of {by_name} has its MAC {} at {chosen}{}",
                n.name,
                table_name(source),
                written_mac(&m),
                if rest.is_empty() {
                    String::new()
                } else {
                    format!(
                        " (and {})",
                        rest.iter()
                            .map(IpAddr::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            );
            let clone = n.clone();
            ids.index(&clone);
            graph.arp_addresses.insert(
                id,
                TableAddress {
                    device: by.device_id.clone(),
                    command: command.to_string(),
                    note,
                    source,
                },
            );
        }
    }
}

/// The kind of table an address-and-MAC pair came from: a reply that is
/// also the device's forwarding table (a switch that lists addresses
/// beside the MACs it learned) is its MAC table, not an ARP table.
fn table_printed_by(by: &DeviceIn, command: &str) -> AddressSource {
    if by.rows("mac_table").iter().any(|r| r.command == command) {
        AddressSource::MacTable
    } else {
        AddressSource::Arp
    }
}

/// What a note calls each kind of table.
fn table_name(source: AddressSource) -> &'static str {
    match source {
        AddressSource::MacTable => "MAC table",
        AddressSource::Arp => "ARP table",
    }
}

/// Whether `ip` is inside the network `net`/`len`.
fn within(ip: std::net::IpAddr, (net, len): (std::net::IpAddr, u8)) -> bool {
    use std::net::IpAddr;
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let mask = u32::MAX
                .checked_shl(32 - u32::from(len.min(32)))
                .unwrap_or(0);
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let mask = u128::MAX
                .checked_shl(128 - u32::from(len.min(128)))
                .unwrap_or(0);
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
}

/// The routing table's rows as routes: a prefix in CIDR form, its next hops.
fn routes_of(d: &DeviceIn) -> Vec<NodeRoute> {
    d.rows("route").iter().filter_map(route_of).collect()
}

/// One routing-table row as a route; `None` for a row that names no
/// prefix a route can be read from.
pub(crate) fn route_of(r: &Row) -> Option<NodeRoute> {
    let p = r.get("prefix")?;
    // Iproute2 writes the default route as `default`, as did the esxcli
    // reads of earlier versions, whose rows a stored run keeps.
    let p = if p.eq_ignore_ascii_case("default") {
        if r.get("next_hop").map(|h| h.contains(':')).unwrap_or(false) {
            "::/0"
        } else {
            "0.0.0.0/0"
        }
    } else {
        p
    };
    let (net, plen) = split_prefix(p, r.get("mask"));
    let prefix = match plen {
        Some(l) => format!("{net}/{l}"),
        None if p.contains('/') => p.to_string(),
        // The kernel's route to one host, printed without its length.
        None if r.command.starts_with("ip_j_route")
            && net
                .parse::<std::net::IpAddr>()
                .is_ok_and(|a| !a.is_unspecified()) =>
        {
            format!("{net}/{}", if net.contains(':') { 128 } else { 32 })
        }
        None => return None,
    };
    let num = |c: &str| r.get(c).and_then(|v| v.trim().parse::<u32>().ok());
    Some(NodeRoute {
        vrf: r.get("vrf").map(str::to_string).filter(|v| v != "default"),
        own_context: r
            .extra
            .get("_context")
            .and_then(|v| v.as_str())
            .is_some_and(|c| c.starts_with("vdom:") || c.starts_with("context:")),
        prefix,
        proto: r.get("proto").unwrap_or("").to_string(),
        next_hops: r
            .list("next_hop")
            .into_iter()
            .filter(|h| {
                h.parse::<std::net::IpAddr>()
                    .map(|a| !a.is_unspecified())
                    .unwrap_or(false)
            })
            .collect(),
        interface: r.list("interface").into_iter().next(),
        ad: num("ad"),
        metric: num("metric"),
    })
}

/// One address of a box: the address, its interface, its prefix length,
/// and whether the collection reached the box on it.
type Address = (String, Option<String>, Option<u8>, bool);

/// An address a box owns into its list. One that is there already on the
/// same interface (several commands list a box's addresses, and two
/// collections of one box each list them all) is the same address: the
/// line keeps its place and takes the interface and the prefix length the
/// new row has and it lacked. Interfaces are compared by the OS's own
/// spellings, and a row that names none is of whichever interface another
/// names. The same address on another interface (an unnumbered link
/// borrowing a loopback's) is a line of its own.
fn note_address(list: &mut Vec<Address>, dialect: Dialect, new: Address) {
    let key = |iface: &str| crate::ifname::parse(dialect, iface).key();
    let same_address = |a: &str, b: &str| {
        a == b
            || matches!(
                (a.parse::<std::net::IpAddr>(), b.parse::<std::net::IpAddr>()),
                (Ok(x), Ok(y)) if x == y
            )
    };
    let (ip, iface, plen, mgmt) = new;
    let known = list.iter_mut().find(|(a, i, _, _)| {
        same_address(a, &ip)
            && match (i.as_deref(), iface.as_deref()) {
                (Some(x), Some(y)) => key(x) == key(y),
                _ => true,
            }
    });
    match known {
        Some(line) => {
            if line.1.is_none() {
                line.1 = iface;
            }
            if line.2.is_none() {
                line.2 = plen;
            }
            line.3 |= mgmt;
        }
        None => list.push((ip, iface, plen, mgmt)),
    }
}

/// The length of the connected (directly attached) route that holds `ip`
/// on this device, from its routing or forwarding table: `C`, `connected`,
/// `direct`, `attached`. A host route (`L`, /32) says nothing of the subnet.
fn connected_len(d: &DeviceIn, ip: &str) -> Option<u8> {
    let addr: std::net::Ipv4Addr = ip.parse().ok()?;
    let is_connected = |p: &str| {
        let p = p.trim().to_ascii_lowercase();
        p == "c"
            || p == "connected"
            || p == "direct"
            || p == "attached"
            || p.starts_with("connected")
            || p.starts_with("direct")
    };
    d.rows("route")
        .iter()
        .chain(d.rows("fib"))
        .filter(|r| r.get("proto").is_some_and(is_connected))
        .find_map(|r| {
            let (net, len) = split_prefix(r.get("prefix")?, r.get("mask"));
            let len = len.filter(|l| *l < 32)?;
            let net: std::net::Ipv4Addr = net.parse().ok()?;
            let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
            (u32::from(net) & mask == u32::from(addr) & mask).then_some(len)
        })
}

/// `192.0.2.1/24`, or an address and a prefix length or a dotted mask.
pub fn split_prefix(ip: &str, len: Option<&str>) -> (String, Option<u8>) {
    if let Some((a, p)) = ip.split_once('/') {
        return (a.trim().to_string(), prefix_len(p));
    }
    (ip.trim().to_string(), len.and_then(prefix_len))
}

/// A prefix length as a table writes it: a number (`24`), a number after
/// a slash (`/24`), or a dotted IPv4 mask (`255.255.255.0`). A mask with a
/// hole in it is no length, and neither is a number past an IPv6
/// address's 128 bits. The one reading of the three forms: the builder,
/// the path model and the collection's own subnets go through it.
pub fn prefix_len(text: &str) -> Option<u8> {
    let t = text.trim().trim_start_matches('/').trim();
    if let Ok(n) = t.parse::<u8>() {
        return (n <= 128).then_some(n);
    }
    let bits = u32::from(t.parse::<std::net::Ipv4Addr>().ok()?);
    (bits.leading_ones() + bits.trailing_zeros() == 32).then(|| bits.leading_ones() as u8)
}

/// Stacks (`show switch`, VSS/SVL, VSF, virtual chassis) become members of
/// the one node; vPC, MLAG and VSX pairs are two nodes marked as a pair.
/// The kind of stack an `ha_pair` row from `command` describes — members
/// that make one switch — or `None` for a pair of separate boxes.
fn stack_kind_of(command: &str) -> Option<&'static str> {
    if command.contains("stackwise_virtual") || command.contains("switch_virtual") {
        Some("svl")
    } else if command.starts_with("show_switch") || command.contains("stacking") {
        Some("stack")
    } else if command.contains("vsf") {
        Some("vsf")
    } else if command.contains("virtual_chassis") {
        Some("virtual_chassis")
    } else {
        None
    }
}

/// Whether an `ha_pair` row from `command` is a member of an HA cluster of
/// separate boxes: a FortiGate's HA status, an ASA's or FTD's failover, a
/// Palo Alto's HA state, an SRX chassis cluster, a wireless controller's
/// redundancy pair. A module, a supervisor or a fabric extender carries a
/// serial in the same table and is a part of one box, never its cluster.
fn is_ha_cluster_command(command: &str) -> bool {
    [
        "ha_status",
        "ha_peer",
        "failover",
        "high_availability",
        "chassis_cluster",
        "redundancy_summary",
    ]
    .iter()
    .any(|k| command.contains(k))
}

pub fn stacks_and_pairs(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    for d in devices {
        let Some(node_id) = ids.of_device.get(&d.device_id) else {
            continue;
        };
        let rows = d.rows("ha_pair");
        let mut members = Vec::new();
        let mut stack_kind = None;
        let mut peer_name: Option<String> = None;
        let mut pair_kind = None;
        for r in rows {
            let cmd = r.command.as_str();
            if let Some(k) = stack_kind_of(cmd) {
                // A StackWise Virtual pair is listed by `show switch` as
                // a stack too; the virtual pair is what it is.
                if stack_kind.as_deref() != Some("svl") {
                    stack_kind = Some(k.to_string());
                }
                if let Some(id) = r.get("member") {
                    let m = Member {
                        id: id.to_string(),
                        role: r.get("role").map(str::to_string),
                        model: r.get("model").map(str::to_string),
                        serial: r.get("serial").map(str::to_string),
                        mac: r.get("mac").and_then(mac),
                    };
                    // Two commands naming one member are one member, each
                    // filling in what the other left out.
                    match members.iter_mut().find(|x: &&mut Member| x.id == m.id) {
                        Some(x) => {
                            x.role = x.role.take().or(m.role);
                            x.model = x.model.take().or(m.model);
                            x.serial = x.serial.take().or(m.serial);
                            x.mac = x.mac.take().or(m.mac);
                        }
                        None => members.push(m),
                    }
                }
                continue;
            }
            let pk = if cmd.contains("vpc") {
                Some("vpc")
            } else if cmd.contains("mlag") {
                Some("mlag")
            } else if cmd.contains("vsx") {
                Some("vsx")
            } else if cmd.contains("clag") {
                // Cumulus's MLAG, `net show clag`.
                Some("clag")
            } else {
                None
            };
            if let Some(p) = pk {
                pair_kind = Some(p.to_string());
                if peer_name.is_none() {
                    peer_name = ["peer", "peer_address", "peer_ip", "peer_link", "keepalive"]
                        .iter()
                        .find_map(|k| r.extra.get(*k).and_then(|v| v.as_str()).map(str::to_string))
                        .or_else(|| r.get("peer_link").map(str::to_string));
                }
            }
        }
        if let Some(n) = graph.nodes.iter_mut().find(|n| &n.id == node_id) {
            if members.len() > 1 {
                n.stack_kind = stack_kind;
                n.members = members;
                for m in &n.members {
                    if let Some(s) = &m.serial {
                        n.serials.insert(s.to_ascii_uppercase());
                    }
                }
            }
            if let Some(k) = pair_kind {
                n.pair = Some((k, peer_name.clone().unwrap_or_default()));
            }
        }
    }
    // A pair's peer, where it was collected too: resolve the note to its node.
    let snapshot: Vec<(String, String, String)> = graph
        .nodes
        .iter()
        .filter_map(|n| {
            n.pair
                .as_ref()
                .map(|(k, p)| (n.id.clone(), k.clone(), p.clone()))
        })
        .collect();
    for (id, kind, peer) in snapshot {
        // NX-OS's `show vpc` names no peer address, only the peer link:
        // the peer is the collected switch at that port channel's far end.
        let across = || {
            graph
                .links
                .iter()
                .filter_map(|l| {
                    let on = |e: &End| {
                        e.node == id && e.port.as_deref().is_some_and(|p| key(p) == key(&peer))
                    };
                    if on(&l.a) {
                        Some(l.b.node.clone())
                    } else if on(&l.b) {
                        Some(l.a.node.clone())
                    } else {
                        None
                    }
                })
                .find(|far| {
                    far != &id
                        && graph
                            .node(far)
                            .is_some_and(|n| n.kind == NodeKind::Collected)
                })
        };
        let resolved = ids
            .find(None, Some(&peer), Some(&peer), None)
            .filter(|p| p != &id)
            .or_else(|| (!peer.is_empty()).then(across).flatten());
        if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == id) {
            n.pair = Some((kind, resolved.unwrap_or(peer)));
        }
    }
    groups(devices, graph, ids);
}

/// Stacks, HA clusters and vPC/MLAG pairs, each kept as its own kind of
/// group: a stack is one node with its members, a cluster and a pair are
/// several nodes.
fn groups(devices: &[&DeviceIn], graph: &mut Graph, ids: &Identities) {
    let mut out: Vec<Group> = Vec::new();
    for n in &graph.nodes {
        if n.members.len() > 1 {
            out.push(Group {
                kind: GroupKind::Stack,
                name: n.stack_kind.clone(),
                nodes: vec![n.id.clone()],
                members: n.members.iter().map(|m| m.id.clone()).collect(),
            });
        }
        if let Some((kind, peer)) = &n.pair {
            let mut nodes = vec![n.id.clone()];
            if graph.node(peer).is_some() {
                nodes.push(peer.clone());
            }
            nodes.sort();
            match out
                .iter_mut()
                .find(|g| g.kind == GroupKind::Mlag && g.nodes.iter().any(|x| nodes.contains(x)))
            {
                Some(g) => {
                    for x in nodes {
                        if !g.nodes.contains(&x) {
                            g.nodes.push(x);
                        }
                    }
                    g.nodes.sort();
                }
                None => out.push(Group {
                    kind: GroupKind::Mlag,
                    name: Some(kind.clone()),
                    nodes,
                    members: vec![peer.clone()],
                }),
            }
        }
    }
    // An HA cluster: the serials its members' own HA status lists, each the
    // node that read it.
    for d in devices {
        if !ids.of_device.contains_key(&d.device_id) {
            continue;
        }
        let rows: Vec<&Row> = d
            .rows("ha_pair")
            .iter()
            .filter(|r| is_ha_cluster_command(&r.command) && r.get("kind") != Some("heartbeat"))
            .collect();
        let serials: BTreeSet<String> = rows
            .iter()
            .filter_map(|r| r.get("serial"))
            .map(str::to_ascii_uppercase)
            .collect();
        if serials.len() < 2 {
            // A status that names no serials (PAN-OS's text answer, an ASA
            // before 9.x): each member by the addresses it holds, the
            // peer's node found by one of them where it was collected.
            if let Some(g) = cluster_by_address(d, &rows, graph, ids) {
                if !out
                    .iter()
                    .any(|x| x.kind == GroupKind::HaCluster && x.nodes == g.nodes)
                {
                    out.push(g);
                }
            }
            continue;
        }
        let mut nodes: Vec<String> = graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Collected && !n.serials.is_disjoint(&serials))
            .map(|n| n.id.clone())
            .collect();
        nodes.sort();
        let members: Vec<String> = serials.into_iter().collect();
        if out
            .iter()
            .any(|g| g.kind == GroupKind::HaCluster && g.members == members)
        {
            continue;
        }
        let name = rows.iter().find_map(|r| r.get("kind")).map(str::to_string);
        out.push(Group {
            kind: GroupKind::HaCluster,
            name,
            nodes,
            members,
        });
    }
    graph.groups = out;
}

/// The addresses an HA status row gives its member: PAN-OS's management
/// address, or the interface addresses an ASA's `show failover` lists
/// under each unit.
fn ha_row_addresses(r: &Row) -> Vec<String> {
    let mut out = Vec::new();
    for k in ["mgmt_ip", "addresses"] {
        if let Some(v) = r.extra.get(k).and_then(|v| v.as_str()) {
            out.extend(
                v.split(',')
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                    .map(str::to_string),
            );
        }
    }
    out
}

/// An HA cluster from status rows without serials: two or more members,
/// each named by its first address; the nodes are the box that read the
/// rows and any other collected box holding one of a member's addresses.
fn cluster_by_address(
    d: &DeviceIn,
    rows: &[&Row],
    graph: &Graph,
    ids: &Identities,
) -> Option<Group> {
    let own = ids.of_device.get(&d.device_id)?;
    let per_member: Vec<Vec<String>> = rows
        .iter()
        .map(|r| ha_row_addresses(r))
        .filter(|a| !a.is_empty())
        .collect();
    if per_member.len() < 2 {
        return None;
    }
    let mut nodes = vec![own.clone()];
    for addrs in &per_member {
        let found = addrs.iter().find_map(|a| {
            ids.find(None, Some(a), None, None).filter(|id| {
                graph
                    .node(id)
                    .is_some_and(|n| n.kind == NodeKind::Collected)
            })
        });
        if let Some(id) = found {
            if !nodes.contains(&id) {
                nodes.push(id);
            }
        }
    }
    nodes.sort();
    let mut members: Vec<String> = per_member.iter().map(|a| a[0].clone()).collect();
    members.sort();
    members.dedup();
    Some(Group {
        kind: GroupKind::HaCluster,
        name: rows.iter().find_map(|r| r.get("kind")).map(str::to_string),
        nodes,
        members,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fold_to_what_identifies_them() {
        assert_eq!(name_key("SW2.lab.example.net"), "sw2");
        assert_eq!(name_key("N9K-1(FDO12345678)"), "n9k-1");
        assert_eq!(name_key("192.0.2.1"), "192.0.2.1");
        assert_eq!(
            serial_in_name("N9K-1(FDO12345678)").as_deref(),
            Some("FDO12345678")
        );
        assert_eq!(serial_in_name("SW1"), None);
    }

    #[test]
    fn prefixes_come_as_slash_length_or_mask() {
        assert_eq!(
            split_prefix("192.0.2.1/24", None),
            ("192.0.2.1".into(), Some(24))
        );
        assert_eq!(
            split_prefix("192.0.2.1", Some("255.255.255.0")),
            ("192.0.2.1".into(), Some(24))
        );
        assert_eq!(
            split_prefix("192.0.2.1", Some("30")),
            ("192.0.2.1".into(), Some(30))
        );
        assert_eq!(
            split_prefix("192.0.2.1", Some("255.0.255.0")),
            ("192.0.2.1".into(), None)
        );
    }

    /// An address written with its mask after the slash has that mask's
    /// length, as one with the length in a column of its own has.
    #[test]
    fn an_address_s_length_is_read_in_every_form_it_is_written() {
        for (ip, len) in [
            ("192.0.2.1/24", None),
            ("192.0.2.1/255.255.255.0", None),
            ("192.0.2.1", Some("24")),
            ("192.0.2.1", Some("/24")),
            ("192.0.2.1", Some("255.255.255.0")),
        ] {
            assert_eq!(
                split_prefix(ip, len),
                ("192.0.2.1".to_string(), Some(24)),
                "{ip} {len:?}"
            );
        }
    }

    #[test]
    fn a_prefix_length_is_a_number_a_slash_and_a_number_or_a_mask() {
        for (text, len) in [
            ("24", Some(24)),
            ("/24", Some(24)),
            (" 255.255.255.0 ", Some(24)),
            ("0", Some(0)),
            ("0.0.0.0", Some(0)),
            ("255.255.255.255", Some(32)),
            ("128", Some(128)),
            ("129", None),
            ("255.0.255.0", None),
            ("", None),
            ("up", None),
        ] {
            assert_eq!(prefix_len(text), len, "{text:?}");
        }
    }

    #[test]
    fn a_prompt_names_a_reading_only_as_far_as_it_names_the_box() {
        let key = |p: &str| prompt_key(p);
        assert_eq!(key("SW1#").as_deref(), Some("sw1"));
        assert_eq!(key("[admin@R1] > ").as_deref(), Some("r1"));
        assert_eq!(key("<HUAWEI-CORE>").as_deref(), Some("huawei-core"));
        assert_eq!(key("[H3C-1]").as_deref(), Some("h3c-1"));
        assert_eq!(key("vyos@edge-1:~$ ").as_deref(), Some("edge-1"));
        // An ASA's failover role and state, and a context, are not its name.
        assert_eq!(key("edge-fw/pri/act# ").as_deref(), Some("edge-fw"));
        assert_eq!(key("edge-fw/admin(config)# ").as_deref(), Some("edge-fw"));
        // The mark of unsaved changes is no name.
        assert_eq!(key("* X460-1.3 # ").as_deref(), Some("x460-1"));
        // Nor is ExtremeXOS's count of the commands typed: two readings of
        // one switch, their prompts read a command apart, are one name.
        assert_eq!(key("EXOS-ACC-1.3 # "), key("EXOS-ACC-1.5 # "));
        assert_eq!(key("EXOS-ACC-1.5 # ").as_deref(), Some("exos-acc-1"));
        // IOS XR's prompt begins with the route processor's location, the
        // same on every router; and a prompt with no name gives none.
        assert_eq!(key("RP/0/RSP0/CPU0:pe-1#"), None);
        assert_eq!(key("(Cisco Controller) >"), None);
        assert_eq!(key("> "), None);
        assert_eq!(key(""), None);

        let firm = |n: &str| (n.to_string(), true);
        let shown = |n: &str| (n.to_string(), false);
        assert!(names_agree(&firm("core-1"), &shown("core-1")));
        assert!(!names_agree(&firm("core-1"), &firm("core-2")));
        assert!(!names_agree(&shown("core-1"), &shown("core-2")));
        assert!(!names_agree(&firm("core-1"), &shown("core-2")));
        // A prompt shows the first twenty characters of a long name.
        assert!(names_agree(
            &firm("distribution-switch-building-a"),
            &shown("distribution-switch-")
        ));
        assert!(names_agree(
            &shown("distribution-switch-"),
            &firm("distribution-switch-building-a")
        ));
        // A short name another begins with is another box's: R1 and R10.
        assert!(!names_agree(&shown("r1"), &shown("r10")));
        assert!(!names_agree(&firm("edge"), &shown("edge2")));
        // Two host names are never the same by one beginning with the other.
        assert!(!names_agree(
            &firm("distribution-switch-building-a"),
            &firm("distribution-switch-")
        ));
    }

    #[test]
    fn a_prompt_gives_a_name_when_the_device_table_does_not() {
        assert_eq!(prompt_name("SW1#").as_deref(), Some("SW1"));
        assert_eq!(prompt_name("admin@fw1>").as_deref(), Some("fw1"));
        assert_eq!(prompt_name("FGT60F (root) #").as_deref(), Some("FGT60F"));
        assert_eq!(
            prompt_name("cumulus@leaf1:mgmt:~$").as_deref(),
            Some("leaf1")
        );
        // An unsaved configuration's mark is not the name.
        assert_eq!(prompt_name("* SW2.4 #").as_deref(), Some("SW2.4"));
    }

    #[test]
    fn a_count_of_commands_in_a_prompt_is_cut_only_where_the_prompt_has_one() {
        assert_eq!(
            prompt_name_on(Some("extreme_exos"), "SW2.4 #").as_deref(),
            Some("SW2")
        );
        assert_eq!(
            prompt_name_on(Some("extreme_exos"), "* SW2.11 #").as_deref(),
            Some("SW2")
        );
        // Another system's name may end in a number after a dot.
        assert_eq!(
            prompt_name_on(Some("cisco_ios"), "SW2.4#").as_deref(),
            Some("SW2.4")
        );
        assert_eq!(prompt_name_on(None, "SW2.4#").as_deref(), Some("SW2.4"));
    }

    #[test]
    fn the_collector_s_word_for_no_role_is_no_role() {
        assert_eq!(stated_role(Some("unknown")), None);
        assert_eq!(stated_role(Some("")), None);
        assert_eq!(stated_role(None), None);
        assert_eq!(stated_role(Some("l3_switch")).as_deref(), Some("l3_switch"));
    }
}
