//! Following neighbours: "Discover devices" on the
//! catalog-driven collector. The seeds are collected first; every CDP/LLDP
//! neighbour a collected device names (by management address, or by its
//! chassis MAC in the same device's ARP) and every route's next hop is queued
//! one hop further, within the panel's hop, device and subnet limits. An
//! address a collected device already owns is never visited again — a
//! FortiGate reached on its LAN side is not collected a second time on its
//! DMZ address because a switch there names it.

use std::collections::{BTreeSet, VecDeque};
use std::net::IpAddr;

use crate::run::DeviceRun;
use crate::tables::{rows_for_step, rows_of};

/// How far a collection may follow.
#[derive(Debug, Clone, Default)]
pub struct Limits {
    /// Hops from a seed; a seed is hop 0.
    pub max_hops: u32,
    /// Devices collected in all, seeds included.
    pub max_devices: usize,
    /// Only neighbours inside one of these networks are followed (seeds
    /// always are); none means no limit.
    pub subnets: Vec<(IpAddr, u8)>,
    /// "Discover everything": a private neighbour is followed wherever it
    /// is, and `subnets` then only add public ranges. Off, they are a
    /// boundary.
    pub follow_anywhere: bool,
    /// The kinds of device logged into, as the classic crawler's
    /// "Log in to" chips say; empty means the infrastructure kinds. A
    /// neighbour whose platform and capabilities classify as another kind
    /// is listed, not followed — before any connection is made to it.
    pub login_classes: Vec<corelens_discover::types::DeviceClass>,
}

/// `192.0.2.0/24` → the network and its length.
pub fn parse_subnet(text: &str) -> Result<(IpAddr, u8), String> {
    let (addr, len) = text
        .trim()
        .split_once('/')
        .ok_or_else(|| format!("{} is not a subnet (address/length)", text.trim()))?;
    let addr: IpAddr = addr
        .trim()
        .parse()
        .map_err(|_| format!("{} is not an address", addr.trim()))?;
    let len: u8 = len
        .trim()
        .parse()
        .map_err(|_| format!("{} is not a prefix length", len.trim()))?;
    if len > if addr.is_ipv4() { 32 } else { 128 } {
        return Err(format!("/{len} is too long for {addr}"));
    }
    Ok((addr, len))
}

/// The devices a run reaches through its jump server: subnets, and
/// addresses or host names, as the person gave them. None given is every
/// device of the run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JumpReach {
    subnets: Vec<(IpAddr, u8)>,
    /// Addresses and names, lower case.
    hosts: BTreeSet<String>,
}

impl JumpReach {
    /// Subnets (`198.51.100.0/24`), addresses and host names, separated by
    /// commas, semicolons or white space. Anything else is refused with
    /// its reason, before a run starts.
    pub fn parse(text: &str) -> Result<JumpReach, String> {
        let mut reach = JumpReach::default();
        for word in text
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .filter(|w| !w.is_empty())
        {
            if word.contains('/') {
                reach.subnets.push(parse_subnet(word)?);
            } else if let Ok(ip) = word.parse::<IpAddr>() {
                reach.hosts.insert(ip.to_string());
            } else if is_host_name(word) {
                reach.hosts.insert(word.to_ascii_lowercase());
            } else {
                return Err(format!("{word} is not a subnet, an address or a host name"));
            }
        }
        Ok(reach)
    }

    /// Whether `host` (an address or a name) is reached through the jump server.
    pub fn covers(&self, host: &str) -> bool {
        if self.subnets.is_empty() && self.hosts.is_empty() {
            return true;
        }
        match host.parse::<IpAddr>() {
            Ok(ip) => {
                self.hosts.contains(&ip.to_string()) || self.subnets.iter().any(|s| inside(ip, *s))
            }
            Err(_) => self.hosts.contains(&host.to_ascii_lowercase()),
        }
    }
}

/// A DNS name: letters, digits, hyphens and dots, no label starting or
/// ending with a hyphen, and not only digits and dots (an address that did
/// not parse is not a name).
fn is_host_name(word: &str) -> bool {
    word.len() <= 253
        && !word.chars().all(|c| c.is_ascii_digit() || c == '.')
        && word.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

fn inside(ip: IpAddr, (net, len): (IpAddr, u8)) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let mask = if len == 0 {
                0
            } else {
                u32::MAX << (32 - len as u32)
            };
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let mask = if len == 0 {
                0
            } else {
                u128::MAX << (128 - len as u32)
            };
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
}

/// RFC 1918, the shared range (100.64/10) and IPv6 unique-local: the
/// user's own estate, as far as an address can say.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || (a.octets()[0] == 100 && (a.octets()[1] & 0xc0) == 64),
        IpAddr::V6(a) => (a.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// An address worth following: not unspecified, loopback, link-local or multicast.
fn followable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            !(a.is_unspecified()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_multicast()
                || a.is_broadcast())
        }
        IpAddr::V6(a) => {
            !(a.is_unspecified()
                || a.is_loopback()
                || a.is_multicast()
                || (a.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// The queue of devices still to collect, and everything already seen.
#[derive(Debug)]
pub struct Frontier {
    limits: Limits,
    queue: VecDeque<(String, u32)>,
    seen: BTreeSet<String>,
    /// Neighbours the hop limit set aside. Seen, so not listed twice, and
    /// still to be collected if a ticked subnet's scan finds one answering.
    beyond_hops: BTreeSet<String>,
    /// The device limit ended the run with addresses still to visit.
    cut_short: bool,
    taken: usize,
    /// Neighbours named but not followed, with the reason — for the review's
    /// "not visited" list.
    pub not_followed: Vec<(String, String)>,
    /// Every address each MAC answered for in the ARP tables read so far.
    arp_book: std::collections::BTreeMap<String, Vec<IpAddr>>,
    /// Neighbours heard with no address that no ARP table has yet, with
    /// the hop they were heard at and the hearing device's own subnets.
    waiting: Vec<Heard>,
    /// Every collected device's own subnets.
    subnets_seen: Vec<(IpAddr, u8)>,
}

impl Frontier {
    pub fn new(seeds: &[String], limits: Limits) -> Self {
        let mut f = Frontier {
            limits,
            queue: VecDeque::new(),
            seen: BTreeSet::new(),
            beyond_hops: BTreeSet::new(),
            cut_short: false,
            taken: 0,
            not_followed: Vec::new(),
            arp_book: std::collections::BTreeMap::new(),
            waiting: Vec::new(),
            subnets_seen: Vec::new(),
        };
        for s in seeds {
            if f.seen.insert(s.trim().to_string()) {
                f.queue.push_back((s.trim().to_string(), 0));
            }
        }
        f
    }

    /// The next device to collect and its hop, until the device limit.
    pub fn next_device(&mut self) -> Option<(String, u32)> {
        self.next_device_where(|_| true)
    }

    /// The first device in the queue that `ok` accepts, taken out of it,
    /// and its hop, until the device limit; the ones before it keep their
    /// places. `None` when none is accepted now, and the queue is left
    /// as it was.
    pub fn next_device_where(&mut self, mut ok: impl FnMut(&str) -> bool) -> Option<(String, u32)> {
        if self.limits.max_devices > 0 && self.taken >= self.limits.max_devices {
            while let Some((host, _)) = self.queue.pop_front() {
                self.cut_short = true;
                self.not_followed.push((
                    host,
                    format!(
                        "the limit of {} devices was reached",
                        self.limits.max_devices
                    ),
                ));
            }
            return None;
        }
        let at = self.queue.iter().position(|(host, _)| ok(host))?;
        let next = self.queue.remove(at)?;
        self.taken += 1;
        Some(next)
    }

    /// Addresses a ticked subnet's scan found, queued as seeds once
    /// the neighbours have run out; one already collected or queued is not
    /// queued again. Returns how many were new.
    ///
    /// One that a neighbour named and the hop limit set aside is queued:
    /// the subnet was ticked to be scanned in full, and the address answers.
    /// It comes off the not-visited list, since it is now visited. Anything
    /// set aside for another reason stays so: a kind of device not ticked
    /// under "Log in to" is not logged in to because a scan found its port
    /// open.
    pub fn add_scanned(&mut self, addresses: &[String]) -> usize {
        let mut added = 0;
        for a in addresses {
            let a = a.trim().to_string();
            let fresh = self.seen.insert(a.clone());
            let set_aside = self.beyond_hops.remove(&a);
            if set_aside {
                self.not_followed.retain(|(host, _)| *host != a);
            }
            if fresh || set_aside {
                self.queue.push_back((a, 0));
                added += 1;
            }
        }
        added
    }

    /// The device limit, when it ended the run with addresses still to
    /// visit. A run that collected exactly as many devices as it may, and
    /// had none left, was not cut short.
    pub fn stopped_at_limit(&self) -> Option<usize> {
        self.cut_short.then_some(self.limits.max_devices)
    }

    /// Devices queued and not yet collected.
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// What one collected device, at `hop`, owns and names as neighbours.
    pub fn learn(&mut self, hop: u32, own: &[String], neighbours: &[String]) {
        for a in own {
            self.seen.insert(a.clone());
            self.queue.retain(|(h, _)| h != a);
            // Another address of a device already collected is not one
            // still to visit.
            self.beyond_hops.remove(a);
        }
        for n in neighbours {
            if self.seen.contains(n) {
                continue;
            }
            self.seen.insert(n.clone());
            let Ok(ip) = n.parse::<IpAddr>() else {
                continue;
            };
            if !followable(ip) {
                continue;
            }
            let named = self.limits.subnets.iter().any(|net| inside(ip, *net));
            if hop + 1 > self.limits.max_hops {
                self.beyond_hops.insert(n.clone());
                self.not_followed.push((
                    n.clone(),
                    format!("more than {} hop(s) from a seed", self.limits.max_hops),
                ));
            } else if !self.limits.subnets.is_empty()
                && !named
                && !(self.limits.follow_anywhere && is_private(ip))
            {
                // The subnets are a boundary: a neighbour outside them is
                // listed, never visited. With "Discover everything" on, a
                // private address is followed wherever it is and the list
                // only names public ranges the collection may enter.
                let nets: Vec<String> = self
                    .limits
                    .subnets
                    .iter()
                    .map(|(a, l)| format!("{a}/{l}"))
                    .collect();
                self.not_followed
                    .push((n.clone(), format!("outside {}", nets.join(", "))));
            } else if !is_private(ip) && !named {
                // An edge firewall's default route points at the
                // provider; the login must not be offered there unasked.
                self.not_followed.push((
                    n.clone(),
                    "outside the private ranges; a subnet limit naming it would allow it".into(),
                ));
            } else {
                self.queue.push_back((n.clone(), hop + 1));
            }
        }
    }

    /// Everything one collected device told the frontier (a
    /// neighbour with no address is listed, not dropped). A neighbour heard
    /// with no address that this device's ARP table, or a later one's,
    /// has is followed as if the device that heard it had named that
    /// address; what was said of each such address is returned.
    pub fn learn_found(&mut self, hop: u32, found: &Found) -> Vec<(String, Said)> {
        // A neighbour of a kind not ticked is listed, never reached.
        // One that said nothing of what it is (no platform, no capabilities)
        // is still tried: the fingerprint will say, and the classic crawler
        // never had the chance to ask.
        let mut next = Vec::new();
        for n in &found.next {
            match found
                .classes
                .get(n)
                .filter(|c| **c != corelens_discover::types::DeviceClass::Unknown)
                .and_then(|c| not_logged_into(&self.limits.login_classes, *c))
            {
                Some(why) => {
                    if self.seen.insert(n.clone()) {
                        self.not_followed.push((n.clone(), why));
                    }
                }
                None => next.push(n.clone()),
            }
        }
        self.learn(hop, &found.own, &next);
        for name in &found.unreachable {
            if self.seen.insert(format!("name:{name}")) {
                self.not_followed.push((name.clone(), NO_ADDRESS.into()));
            }
        }
        self.resolve_waiting(hop, found)
    }

    /// The neighbours still waiting for an address, looked up again in
    /// what `found`'s ARP table adds.
    fn resolve_waiting(&mut self, hop: u32, found: &Found) -> Vec<(String, Said)> {
        for s in &found.subnets {
            if !self.subnets_seen.contains(s) {
                self.subnets_seen.push(*s);
            }
        }
        for (mac, ips) in &found.arp {
            let known = self.arp_book.entry(mac.clone()).or_default();
            for ip in ips.iter().filter_map(|i| i.parse::<IpAddr>().ok()) {
                if !known.contains(&ip) {
                    known.push(ip);
                }
            }
        }
        self.waiting.extend(found.waiting.iter().map(|w| Heard {
            neighbour: w.clone(),
            hop,
            subnets: found.subnets.clone(),
        }));
        let mut said = Vec::new();
        for heard in std::mem::take(&mut self.waiting) {
            let Some(ip) = self
                .arp_book
                .get(&heard.neighbour.mac)
                .and_then(|ips| choose_address(ips, &heard.subnets, &self.subnets_seen))
            else {
                self.waiting.push(heard);
                continue;
            };
            let (w, at) = (heard.neighbour, heard.hop);
            let ip = ip.to_string();
            self.not_followed
                .retain(|(n, why)| !(n == &w.name && why == NO_ADDRESS));
            said.push((ip.clone(), w.said.clone()));
            match Some(w.class)
                .filter(|c| *c != corelens_discover::types::DeviceClass::Unknown)
                .and_then(|c| not_logged_into(&self.limits.login_classes, c))
            {
                Some(why) => {
                    if self.seen.insert(ip.clone()) {
                        self.not_followed.push((ip, why));
                    }
                }
                None => self.learn(at, &[], &[ip]),
            }
        }
        said
    }
}

/// The devices a run has a session on right now, as the device itself or
/// as a device a session goes through. A device carries at most one of a
/// run's sessions at a time: two addresses of one switch are not logged in
/// to together, and the devices found by one parent are reached through it
/// one after another, so a run never takes two of a device's login lines
/// or trips its login-rate protection.
///
/// A device is known by the address it is dialled on and, where a
/// neighbour said what it is called, by that name without its domain and
/// case: two addresses a neighbour named alike are taken for one device.
/// Two devices left with one default name are then taken in turn as well,
/// which costs time, never a session too many.
#[derive(Debug, Default)]
pub struct InFlight {
    held: BTreeSet<String>,
}

/// What one device's sessions occupy while it is collected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hold(BTreeSet<String>);

impl InFlight {
    /// What a session to `host` occupies: the device, by its address and
    /// the name a neighbour gave it (`said_name`), and each device in `via`
    /// that it goes through.
    pub fn hold_for(host: &str, said_name: Option<&str>, via: &[String]) -> Hold {
        let mut keys: BTreeSet<String> = BTreeSet::new();
        keys.insert(format!("address:{}", host.trim()));
        if let Some(name) = said_name
            .map(|n| {
                n.trim()
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
            })
            .filter(|n| !n.is_empty())
        {
            keys.insert(format!("name:{name}"));
        }
        for v in via {
            keys.insert(format!("address:{}", v.trim()));
        }
        Hold(keys)
    }

    /// Whether a session holding `hold` can start now: nothing it occupies
    /// is occupied already.
    pub fn is_free(&self, hold: &Hold) -> bool {
        hold.0.is_disjoint(&self.held)
    }

    /// Mark what `hold` occupies as occupied; the hold is what `release`
    /// takes back when the device is done.
    pub fn take(&mut self, hold: Hold) -> Hold {
        self.held.extend(hold.0.iter().cloned());
        hold
    }

    /// The device is done: what it occupied is free again.
    pub fn release(&mut self, hold: &Hold) {
        for k in &hold.0 {
            self.held.remove(k);
        }
    }

    /// Whether nothing is occupied.
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

/// Whether a neighbour of this kind is logged into under `allowed`
/// (empty: the infrastructure kinds), and why not when it is not — the
/// classic crawler's rule, word for word.
pub fn not_logged_into(
    allowed: &[corelens_discover::types::DeviceClass],
    class: corelens_discover::types::DeviceClass,
) -> Option<String> {
    let allowed: Vec<corelens_discover::types::DeviceClass> = if allowed.is_empty() {
        corelens_discover::types::DeviceClass::INFRASTRUCTURE.to_vec()
    } else {
        allowed.to_vec()
    };
    if allowed.contains(&class) {
        None
    } else {
        Some(format!(
            "{} is not a kind this run logs into",
            corelens_discover::filter::with_article(class)
        ))
    }
}

/// What one collected device tells the frontier.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Found {
    /// Its own addresses, the one it was reached on included.
    pub own: Vec<String>,
    /// Addresses to go to next.
    pub next: Vec<String>,
    /// Neighbours named with no address to reach them on.
    pub unreachable: Vec<String>,
    /// What each next address advertised itself as, by its
    /// platform and capabilities, where a neighbour row said.
    pub classes: std::collections::BTreeMap<String, corelens_discover::types::DeviceClass>,
    /// What a neighbour row said each next address is called and is: all
    /// that is known of a device before it is dialled, and what a
    /// saved-login rule by name or by vendor is judged on.
    pub said: std::collections::BTreeMap<String, Said>,
    /// Every address each MAC answered for in its ARP table, as listed.
    pub arp: std::collections::BTreeMap<String, Vec<String>>,
    /// Neighbours with no address its own ARP table had either: another
    /// device's may.
    pub waiting: Vec<Waiting>,
    /// Its own subnets, from its interfaces' addresses and lengths.
    pub subnets: Vec<(IpAddr, u8)>,
}

/// A neighbour heard with no address, by the MAC an ARP table may have.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub name: String,
    /// Its chassis MAC, twelve lower-case hex digits.
    pub mac: String,
    pub class: corelens_discover::types::DeviceClass,
    pub said: Said,
}

/// A neighbour waiting for an address: the hop it was heard at and the
/// hearing device's own subnets.
#[derive(Debug)]
struct Heard {
    neighbour: Waiting,
    hop: u32,
    subnets: Vec<(IpAddr, u8)>,
}

/// Why a neighbour is listed and not followed when nothing gives an address.
const NO_ADDRESS: &str = "no address to reach it on";

/// Of the addresses one MAC answered for, the one to follow: on the
/// hearing device's own subnet, then on any collected device's, then the
/// lowest, so the order a table lists them in decides nothing.
fn choose_address(ips: &[IpAddr], own: &[(IpAddr, u8)], seen: &[(IpAddr, u8)]) -> Option<IpAddr> {
    ips.iter().copied().max_by_key(|ip| {
        (
            own.iter().any(|s| inside(*ip, *s)),
            seen.iter().any(|s| inside(*ip, *s)),
            std::cmp::Reverse(*ip),
        )
    })
}

/// What a neighbour said of a device it names.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Said {
    pub name: Option<String>,
    pub platform: Option<String>,
}

/// A collected device's own addresses and the addresses of what it points
/// at, read from its rows the way the run stores them.
pub fn found_of_run(run: &DeviceRun) -> Found {
    let mut rows = Vec::new();
    for r in &run.results {
        if r.outcome.status == "ok" {
            rows.extend(rows_for_step(&r.step, &rows_of(&r.step.parser, &r.outcome)));
        }
    }
    let mut found = found_in_rows(&rows);
    if !found.own.contains(&run.host) {
        found.own.push(run.host.clone());
    }
    found
}

/// `found_of_run` as (own, next).
pub fn addresses_of_run(run: &DeviceRun) -> (Vec<String>, Vec<String>) {
    let f = found_of_run(run);
    (f.own, f.next)
}

fn mac_key(m: &str) -> String {
    m.chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn addresses_in(v: &str) -> impl Iterator<Item = &str> {
    v.split([',', ' '])
        .map(|a| a.split('/').next().unwrap_or("").trim())
        .filter(|a| a.parse::<IpAddr>().is_ok())
}

/// From one device's rows: its own addresses, and where to go next —
/// each CDP/LLDP neighbour's management address, or, where the neighbour
/// advertises none (a FortiSwitch does not), the address this device's
/// ARP table has for the neighbour's chassis MAC; and every route's next
/// hop, which is how a firewall that sends no LLDP is reached, as the
/// older crawler reached it through the default route.
pub fn addresses_from_rows(rows: &[crate::tables::Normalised]) -> (Vec<String>, Vec<String>) {
    let f = found_in_rows(rows);
    (f.own, f.next)
}

/// `addresses_from_rows`, with the neighbours no address reaches.
pub fn found_in_rows(rows: &[crate::tables::Normalised]) -> Found {
    let mut own = BTreeSet::new();
    let mut next = BTreeSet::new();
    let mut unreachable = BTreeSet::new();
    let mut classes = std::collections::BTreeMap::new();
    let mut said = std::collections::BTreeMap::new();
    // Every address each MAC answered for, in the order listed.
    let mut arp: std::collections::BTreeMap<String, Vec<IpAddr>> = Default::default();
    for (m, ip) in rows
        .iter()
        .filter(|n| n.table == "arp")
        .filter_map(|n| {
            Some((
                mac_key(n.columns.get("mac")?),
                addresses_in(n.columns.get("ip")?)
                    .next()?
                    .parse::<IpAddr>()
                    .ok()?,
            ))
        })
        .filter(|(m, _)| m.len() == 12)
    {
        let ips = arp.entry(m).or_default();
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    // Its own subnets, which say which of a MAC's addresses is on its network.
    let mut subnets: Vec<(IpAddr, u8)> = Vec::new();
    for n in rows.iter().filter(|n| n.table == "ip_address") {
        let len = n
            .columns
            .get("prefixlen")
            .and_then(|l| l.trim().parse::<u8>().ok());
        for v in n.columns.get("ip").into_iter() {
            for a in v.split([',', ' ']).map(str::trim).filter(|a| !a.is_empty()) {
                let (ip, l) = match a.split_once('/') {
                    Some((ip, l)) => (ip, l.parse::<u8>().ok()),
                    None => (a, len),
                };
                if let (Ok(ip), Some(l)) = (ip.parse::<IpAddr>(), l) {
                    if !subnets.contains(&(ip, l)) {
                        subnets.push((ip, l));
                    }
                }
            }
        }
    }
    let mut waiting = Vec::new();
    for n in rows {
        match n.table.as_str() {
            "ip_address" => own.extend(
                n.columns
                    .get("ip")
                    .into_iter()
                    .flat_map(|v| addresses_in(v))
                    .map(str::to_string),
            ),
            "neighbor" => {
                let mut named: Vec<String> = n
                    .columns
                    .get("rem_mgmt_ip")
                    .into_iter()
                    .flat_map(|v| addresses_in(v))
                    .map(str::to_string)
                    .collect();
                let chassis = n
                    .columns
                    .get("rem_chassis_id")
                    .map(|c| mac_key(c))
                    .filter(|m| m.len() == 12);
                if named.is_empty() {
                    named.extend(
                        chassis
                            .as_ref()
                            .and_then(|m| arp.get(m))
                            .and_then(|ips| choose_address(ips, &subnets, &[]))
                            .map(|ip| ip.to_string()),
                    );
                }
                let unnamed = named.is_empty();
                if unnamed {
                    unreachable.extend(
                        n.columns
                            .get("rem_sysname")
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty()),
                    );
                }
                // What the neighbour says it is, from its platform and capabilities.
                let caps: Vec<String> = n
                    .columns
                    .get("rem_caps")
                    .map(|c| {
                        c.split([',', ' ', ';'])
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let class = corelens_discover::classify::classify(
                    n.columns.get("rem_platform").map(String::as_str),
                    &caps,
                    None,
                );
                let text = |column: &str| {
                    n.columns
                        .get(column)
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty())
                };
                for a in &named {
                    classes.entry(a.clone()).or_insert(class);
                    said.entry(a.clone()).or_insert_with(|| Said {
                        name: text("rem_sysname"),
                        platform: text("rem_platform"),
                    });
                }
                if unnamed {
                    if let (Some(mac), Some(name)) = (chassis, text("rem_sysname")) {
                        waiting.push(Waiting {
                            name,
                            mac,
                            class,
                            said: Said {
                                name: text("rem_sysname"),
                                platform: text("rem_platform"),
                            },
                        });
                    }
                }
                next.extend(named);
            }
            "route" => next.extend(
                n.columns
                    .get("next_hop")
                    .into_iter()
                    .flat_map(|v| addresses_in(v))
                    .map(str::to_string),
            ),
            _ => {}
        }
    }
    for a in &own {
        next.remove(a);
    }
    Found {
        own: own.into_iter().collect(),
        next: next.into_iter().collect(),
        unreachable: unreachable.into_iter().collect(),
        classes,
        said,
        arp: arp
            .into_iter()
            .map(|(m, ips)| (m, ips.iter().map(IpAddr::to_string).collect()))
            .collect(),
        waiting,
        subnets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A jump server's reach: every device when nothing is named; else the
    /// subnets and the addresses or names given, and nothing else.
    #[test]
    fn a_jump_server_reaches_what_it_was_given_and_nothing_else() {
        let every = JumpReach::parse("  ").unwrap();
        assert!(every.covers("192.0.2.1") && every.covers("core-1.example.test"));

        let some =
            JumpReach::parse("198.51.100.0/24, 192.0.2.7;edge-1.example.test\n2001:db8::/32")
                .unwrap();
        for host in [
            "198.51.100.1",
            "198.51.100.254",
            "192.0.2.7",
            "EDGE-1.example.test",
            "2001:db8::5",
        ] {
            assert!(some.covers(host), "{host}");
        }
        for host in [
            "198.51.101.1",
            "192.0.2.8",
            "edge-2.example.test",
            "2001:db9::5",
        ] {
            assert!(!some.covers(host), "{host}");
        }

        for bad in ["198.51.100.0/33", "192.0.2.300", "a b/24", "-x"] {
            assert!(JumpReach::parse(bad).is_err(), "{bad}");
        }
    }

    fn limits(hops: u32, devices: usize, subnet: Option<&str>) -> Limits {
        Limits {
            max_hops: hops,
            max_devices: devices,
            subnets: subnet
                .map(|s| parse_subnet(s).unwrap())
                .into_iter()
                .collect(),
            login_classes: Vec::new(),
            follow_anywhere: false,
        }
    }

    /// A neighbour of a kind not ticked is listed, not followed.
    #[test]
    fn a_neighbour_of_a_kind_not_ticked_is_not_logged_into() {
        use corelens_discover::types::DeviceClass;
        let mut l = limits(2, 10, Some("192.0.2.0/24"));
        l.login_classes = vec![DeviceClass::Switch];
        let mut f = Frontier::new(&["192.0.2.7".into()], l);
        f.next_device();
        let mut found = Found {
            own: vec!["192.0.2.7".into()],
            next: vec!["192.0.2.8".into(), "192.0.2.9".into(), "192.0.2.10".into()],
            ..Default::default()
        };
        found
            .classes
            .insert("192.0.2.8".into(), DeviceClass::Switch);
        found.classes.insert("192.0.2.9".into(), DeviceClass::Phone);
        // 192.0.2.10 said nothing of what it is: still tried.
        found
            .classes
            .insert("192.0.2.10".into(), DeviceClass::Unknown);
        f.learn_found(0, &found);
        assert_eq!(f.next_device(), Some(("192.0.2.8".into(), 1)));
        assert_eq!(f.next_device(), Some(("192.0.2.10".into(), 1)));
        assert_eq!(f.next_device(), None);
        assert_eq!(
            f.not_followed,
            vec![(
                "192.0.2.9".into(),
                "a phone is not a kind this run logs into".into()
            )]
        );
        // No list at all: the infrastructure kinds, so a phone is still left alone and a router is not.
        assert!(not_logged_into(&[], DeviceClass::Phone).is_some());
        assert!(not_logged_into(&[], DeviceClass::Router).is_none());
    }

    /// A real SN2010, from its own LLDP detail. Every
    /// neighbour that names a management address is something to log in to,
    /// classed from what it says; the kinds ticked are queued, the others
    /// listed as not followed; the switch's own address is not queued.
    #[test]
    fn a_cumulus_switchs_neighbours_are_queued_by_the_kinds_ticked() {
        use corelens_discover::types::DeviceClass;
        let lldp = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../corelens-discover/fixtures/cumulus5/lldpcli_show_neighbors_details.txt"
        ));
        let ifaces = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../corelens-discover/fixtures/cumulus5/nv_show_interface.txt"
        ));
        let mut rows = crate::tables::normalise_all(
            &["neighbor".into()],
            &crate::readers::read("nvue_lldp", lldp).unwrap(),
        );
        rows.extend(crate::tables::normalise_all(
            &["ip_address".into()],
            &crate::readers::read("nvue_interfaces", ifaces).unwrap(),
        ));
        let found = found_in_rows(&rows);
        for (ip, class) in [
            ("198.51.100.4", DeviceClass::Switch),
            ("198.51.100.23", DeviceClass::Switch),
            ("198.51.100.13", DeviceClass::Switch),
            ("10.77.0.7", DeviceClass::WirelessController),
            ("198.51.100.1", DeviceClass::Firewall),
        ] {
            assert!(
                found.next.contains(&ip.to_string()),
                "{ip} not queued: {:?}",
                found.next
            );
            assert_eq!(found.classes.get(ip), Some(&class), "{ip}");
        }
        assert!(
            !found.next.contains(&"198.51.100.12".to_string()),
            "itself, heard back on its own cable"
        );
        // The fixture's addresses are documentation ranges, which count as
        // public; a real estate's are private. The subnets say they are ours.
        let mut l = limits(2, 20, Some("198.51.100.0/24"));
        l.subnets.push(parse_subnet("10.0.0.0/8").unwrap());
        l.login_classes = vec![
            DeviceClass::Switch,
            DeviceClass::Router,
            DeviceClass::Firewall,
        ];
        let mut f = Frontier::new(&["198.51.100.12".into()], l);
        f.next_device();
        f.learn_found(0, &found);
        let mut queued = Vec::new();
        while let Some((a, _)) = f.next_device() {
            queued.push(a);
        }
        for ip in [
            "198.51.100.4",
            "198.51.100.23",
            "198.51.100.13",
            "198.51.100.1",
        ] {
            assert!(queued.contains(&ip.to_string()), "{ip}: {queued:?}");
        }
        assert!(
            !queued.contains(&"10.77.0.7".to_string()),
            "a controller was not ticked"
        );
        assert!(f.not_followed.iter().any(|(a, _)| a == "10.77.0.7"));
    }

    #[test]
    fn neighbours_are_followed_one_hop_at_a_time_within_the_limits() {
        let mut f = Frontier::new(&["192.0.2.7".into()], limits(1, 10, Some("192.0.2.0/24")));
        assert_eq!(f.next_device(), Some(("192.0.2.7".into(), 0)));
        f.learn(
            0,
            &["192.0.2.7".into()],
            &[
                "192.0.2.203".into(),
                "198.51.100.1".into(),
                "192.0.2.7".into(),
                "169.254.1.1".into(),
            ],
        );
        assert_eq!(f.next_device(), Some(("192.0.2.203".into(), 1)));
        // At hop 1 with a limit of 1, what it names is not followed.
        f.learn(1, &["192.0.2.203".into()], &["192.0.2.50".into()]);
        assert_eq!(f.next_device(), None);
        assert_eq!(
            f.not_followed,
            vec![
                ("198.51.100.1".into(), "outside 192.0.2.0/24".into()),
                ("192.0.2.50".into(), "more than 1 hop(s) from a seed".into())
            ]
        );
    }

    #[test]
    fn a_device_is_not_collected_again_on_another_of_its_addresses() {
        // A switch names the firewall by its DMZ address; the firewall was
        // already collected on its LAN address and owns both.
        let mut f = Frontier::new(
            &["192.0.2.1".into(), "192.0.2.7".into()],
            limits(3, 10, None),
        );
        f.next_device();
        f.learn(0, &["192.0.2.1".into(), "203.0.113.1".into()], &[]);
        f.next_device();
        f.learn(
            0,
            &["192.0.2.7".into()],
            &["203.0.113.1".into(), "192.0.2.1".into()],
        );
        assert_eq!(f.next_device(), None);
        assert!(f.not_followed.is_empty());
    }

    #[test]
    fn the_device_limit_stops_the_queue_and_says_why() {
        // Documentation addresses are public ones; the limit names them.
        let mut f = Frontier::new(&["192.0.2.1".into()], limits(3, 2, Some("192.0.2.0/24")));
        f.next_device();
        f.learn(0, &[], &["192.0.2.2".into(), "192.0.2.3".into()]);
        assert_eq!(f.next_device(), Some(("192.0.2.2".into(), 1)));
        assert_eq!(f.next_device(), None);
        assert_eq!(
            f.not_followed,
            vec![(
                "192.0.2.3".into(),
                "the limit of 2 devices was reached".into()
            )]
        );
    }

    #[test]
    fn a_subnet_is_address_and_length() {
        assert_eq!(parse_subnet("192.0.2.0/24").unwrap().1, 24);
        assert!(parse_subnet("192.0.2.0").is_err());
        assert!(parse_subnet("192.0.2.0/33").is_err());
        assert!(inside(
            "192.0.2.200".parse().unwrap(),
            parse_subnet("192.0.2.0/24").unwrap()
        ));
        assert!(!inside(
            "192.0.3.1".parse().unwrap(),
            parse_subnet("192.0.2.0/24").unwrap()
        ));
    }

    fn row(table: &str, cols: &[(&str, &str)]) -> crate::tables::Normalised {
        crate::tables::Normalised {
            table: table.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
        }
    }

    /// The lab's shape, invented values: a switch whose LLDP neighbour
    /// advertises no management address, whose ARP has that neighbour's
    /// chassis MAC, and whose default route points at a firewall that sends
    /// no LLDP at all.
    #[test]
    fn neighbours_without_an_address_are_found_by_arp_and_routers_by_next_hop() {
        let rows = vec![
            row(
                "ip_address",
                &[
                    ("interface", "Vlan1"),
                    ("ip", "192.0.2.7"),
                    ("prefixlen", "24"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Gi0/1"),
                    ("rem_sysname", "SW2"),
                    ("rem_mgmt_ip", "192.0.2.112"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Gi0/9"),
                    ("rem_sysname", "FSW1"),
                    ("rem_chassis_id", "0000.0000.964b"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Gi0/7"),
                    ("rem_sysname", "PC1"),
                    ("rem_chassis_id", "0000.0000.0bad"),
                ],
            ),
            row(
                "arp",
                &[
                    ("ip", "192.0.2.203"),
                    ("mac", "0000.0000.964b"),
                    ("interface", "Vlan1"),
                ],
            ),
            row(
                "arp",
                &[
                    ("ip", "192.0.2.1"),
                    ("mac", "0000.0000.0fe8"),
                    ("interface", "Vlan1"),
                ],
            ),
            row(
                "route",
                &[
                    ("prefix", "0.0.0.0"),
                    ("mask", "0"),
                    ("proto", "S"),
                    ("next_hop", "192.0.2.1"),
                ],
            ),
            row(
                "route",
                &[
                    ("prefix", "192.0.2.0"),
                    ("mask", "24"),
                    ("proto", "C"),
                    ("interface", "Vlan1"),
                ],
            ),
        ];
        let (own, next) = addresses_from_rows(&rows);
        assert_eq!(own, vec!["192.0.2.7"]);
        assert_eq!(next, vec!["192.0.2.1", "192.0.2.112", "192.0.2.203"]);
    }

    /// A next hop outside the private ranges — an edge firewall's
    /// default route is the provider's router — is followed only when a
    /// subnet limit the operator typed includes it.
    #[test]
    fn a_public_next_hop_is_not_followed_unless_a_subnet_limit_names_it() {
        let mut f = Frontier::new(&["192.0.2.1".into()], limits(3, 10, None));
        f.next_device();
        f.learn(
            0,
            &["192.0.2.1".into()],
            &["198.51.100.1".into(), "10.0.0.2".into()],
        );
        assert_eq!(f.next_device(), Some(("10.0.0.2".into(), 1)));
        assert_eq!(f.next_device(), None);
        assert_eq!(
            f.not_followed,
            vec![(
                "198.51.100.1".into(),
                "outside the private ranges; a subnet limit naming it would allow it".into()
            )]
        );
        let mut f = Frontier::new(
            &["192.0.2.1".into()],
            limits(3, 10, Some("198.51.100.0/24")),
        );
        f.next_device();
        f.learn(0, &[], &["198.51.100.1".into()]);
        assert_eq!(
            f.next_device(),
            Some(("198.51.100.1".into(), 1)),
            "named by the operator, so followed"
        );
    }

    /// The subnets are a boundary: a neighbour outside them, private or
    /// not, is listed and never visited. On a real estate one /24 was
    /// listed and the run walked three hops out of it, because a private
    /// address was let through and every address there is private.
    #[test]
    fn a_private_neighbour_outside_the_named_subnets_is_not_followed() {
        let mut f = Frontier::new(&["10.1.1.1".into()], limits(3, 10, Some("10.1.1.0/24")));
        f.next_device();
        f.learn(
            0,
            &["10.1.1.1".into()],
            &[
                "10.1.1.7".into(),
                "10.200.0.2".into(),
                "172.20.0.1".into(),
                "198.51.100.9".into(),
            ],
        );
        assert_eq!(
            f.next_device(),
            Some(("10.1.1.7".into(), 1)),
            "inside the subnet, followed"
        );
        assert_eq!(f.next_device(), None);
        assert_eq!(
            f.not_followed,
            vec![
                ("10.200.0.2".into(), "outside 10.1.1.0/24".into()),
                ("172.20.0.1".into(), "outside 10.1.1.0/24".into()),
                ("198.51.100.9".into(), "outside 10.1.1.0/24".into()),
            ]
        );
    }

    /// "Discover everything": a private neighbour is followed wherever
    /// it is; the subnets then only name public ranges, so a public address
    /// they do not name is still held back.
    #[test]
    fn a_private_neighbour_beyond_the_subnets_is_followed_when_asked() {
        let mut l = limits(3, 10, Some("10.1.1.0/24"));
        l.follow_anywhere = true;
        let mut f = Frontier::new(&["10.1.1.1".into()], l);
        f.next_device();
        f.learn(
            0,
            &["10.1.1.1".into()],
            &[
                "10.200.0.2".into(),
                "172.20.0.1".into(),
                "198.51.100.9".into(),
            ],
        );
        assert_eq!(f.next_device(), Some(("10.200.0.2".into(), 1)));
        assert_eq!(f.next_device(), Some(("172.20.0.1".into(), 1)));
        assert_eq!(f.next_device(), None);
        assert_eq!(
            f.not_followed,
            vec![("198.51.100.9".into(), "outside 10.1.1.0/24".into())]
        );
    }

    /// What the scan found is queued after the neighbours, at hop 0,
    /// and what a neighbour already led to is not queued twice.
    #[test]
    fn what_a_scan_finds_is_queued_once_after_the_neighbours() {
        let mut f = Frontier::new(&["10.1.1.1".into()], limits(3, 10, None));
        f.next_device();
        f.learn(0, &["10.1.1.1".into()], &["10.1.1.2".into()]);
        assert_eq!(
            f.add_scanned(&["10.1.1.1".into(), "10.1.1.2".into(), "10.1.1.9".into()]),
            1
        );
        assert_eq!(f.next_device(), Some(("10.1.1.2".into(), 1)));
        assert_eq!(f.next_device(), Some(("10.1.1.9".into(), 0)));
        assert_eq!(f.next_device(), None);
    }

    /// A ticked subnet is scanned in full: an address in it that a
    /// neighbour had named and the hop limit had set aside is collected when
    /// the scan finds it answering. It used to be dropped as already seen,
    /// and with nothing added the run ended: every switch more than the
    /// limit's hops from the seed was left out of a subnet the form said
    /// would be scanned all through.
    #[test]
    fn what_the_hop_limit_set_aside_is_collected_when_the_scan_finds_it() {
        let mut f = Frontier::new(&["10.1.1.1".into()], limits(1, 50, None));
        assert_eq!(f.next_device(), Some(("10.1.1.1".into(), 0)));
        f.learn(0, &["10.1.1.1".into()], &["10.1.1.2".into()]);
        assert_eq!(f.next_device(), Some(("10.1.1.2".into(), 1)));
        // The distribution switch names two access switches, one hop too far.
        f.learn(
            1,
            &["10.1.1.2".into()],
            &["10.1.1.11".into(), "10.1.1.12".into()],
        );
        assert_eq!(f.next_device(), None);
        assert_eq!(f.not_followed.len(), 2);
        // The scan finds one of them answering, and an address nobody named.
        assert_eq!(
            f.add_scanned(&[
                "10.1.1.1".into(),
                "10.1.1.2".into(),
                "10.1.1.11".into(),
                "10.1.1.40".into()
            ]),
            2,
            "the scan passed over an address the hop limit had set aside"
        );
        assert_eq!(f.next_device(), Some(("10.1.1.11".into(), 0)));
        assert_eq!(f.next_device(), Some(("10.1.1.40".into(), 0)));
        assert_eq!(f.next_device(), None);
        // Visited, it is no longer listed as not visited; the other still is.
        assert_eq!(
            f.not_followed,
            vec![("10.1.1.12".into(), "more than 1 hop(s) from a seed".into())]
        );
        // And found a second time, it is not queued a second time.
        assert_eq!(f.add_scanned(&["10.1.1.11".into()]), 0);
    }

    /// A run the device limit cut short says so, and one that merely
    /// reached its limit with nothing left to visit does not.
    #[test]
    fn a_run_the_device_limit_cut_short_says_so() {
        let mut f = Frontier::new(
            &["10.1.1.1".into(), "10.1.1.2".into(), "10.1.1.3".into()],
            limits(3, 2, None),
        );
        assert_eq!(f.stopped_at_limit(), None);
        f.next_device();
        f.next_device();
        assert_eq!(f.next_device(), None);
        assert_eq!(f.stopped_at_limit(), Some(2));
        let mut exact = Frontier::new(&["10.1.1.1".into(), "10.1.1.2".into()], limits(3, 2, None));
        exact.next_device();
        exact.next_device();
        assert_eq!(exact.next_device(), None);
        assert_eq!(exact.stopped_at_limit(), None, "nothing was left unvisited");
    }

    /// A kind of device not ticked under "Log in to" is left alone by
    /// the scan as well: the tick is what the run may log in to, and a scan
    /// finding its port open does not change what it is.
    #[test]
    fn a_kind_not_logged_into_is_still_left_alone_by_the_scan() {
        use corelens_discover::types::DeviceClass;
        let mut f = Frontier::new(&["10.1.1.1".into()], limits(3, 50, None));
        f.next_device();
        let mut found = Found {
            own: vec!["10.1.1.1".into()],
            next: vec!["10.1.1.30".into()],
            ..Found::default()
        };
        found.classes.insert("10.1.1.30".into(), DeviceClass::Phone);
        f.learn_found(0, &found);
        assert_eq!(f.not_followed.len(), 1);
        assert_eq!(
            f.add_scanned(&["10.1.1.30".into()]),
            0,
            "the scan logged in to a kind of device that was not ticked"
        );
        assert_eq!(f.next_device(), None);
    }

    /// A neighbour with no address to reach it on is still listed.
    #[test]
    fn a_neighbour_with_no_address_is_listed_as_not_followed() {
        let rows = vec![
            row(
                "neighbor",
                &[
                    ("local_if", "Gi0/7"),
                    ("rem_sysname", "PC1"),
                    ("rem_chassis_id", "0000.0000.0bad"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Gi0/8"),
                    ("rem_sysname", "AP1"),
                    ("rem_mgmt_ip", "10.0.0.23"),
                ],
            ),
        ];
        let found = found_in_rows(&rows);
        assert_eq!(found.next, vec!["10.0.0.23"]);
        assert_eq!(found.unreachable, vec!["PC1"]);
        let mut f = Frontier::new(&["10.0.0.1".into()], limits(3, 10, None));
        f.next_device();
        f.learn_found(0, &found);
        assert_eq!(
            f.not_followed,
            vec![("PC1".into(), "no address to reach it on".into())]
        );
    }

    /// A switch that advertises no management address (a Juniper EX heard
    /// by a Catalyst), whose chassis MAC answers on two VLANs in the ARP
    /// table: the address on the switch's own subnet is followed, however
    /// the table orders them.
    #[test]
    fn of_two_arp_addresses_the_one_on_the_device_s_own_subnet_is_followed() {
        for order in [
            ["198.51.100.31", "192.0.2.32"],
            ["192.0.2.32", "198.51.100.31"],
        ] {
            let mut rows = vec![
                row(
                    "ip_address",
                    &[
                        ("interface", "Vlan110"),
                        ("ip", "192.0.2.10"),
                        ("prefixlen", "24"),
                    ],
                ),
                row(
                    "neighbor",
                    &[
                        ("local_if", "Te1/0/9"),
                        ("rem_sysname", "ex-sw-01"),
                        ("rem_chassis_id", "0200.5e00.532a"),
                        ("rem_caps", "B,R"),
                    ],
                ),
            ];
            for ip in order {
                rows.push(row("arp", &[("ip", ip), ("mac", "0200.5e00.532a")]));
            }
            let (_, next) = addresses_from_rows(&rows);
            assert_eq!(next, vec!["192.0.2.32"], "{order:?}");
        }
    }

    /// The switch that hears a neighbour with no address has no ARP entry
    /// for it; a device collected later has. The neighbour is followed
    /// then, at the hop it was heard at, and is no longer listed as having
    /// no address.
    #[test]
    fn a_neighbour_s_address_from_a_later_device_s_arp_is_followed() {
        let heard = found_in_rows(&[
            row(
                "neighbor",
                &[
                    ("local_if", "Te1/0/9"),
                    ("rem_sysname", "ex-sw-01"),
                    ("rem_chassis_id", "0200.5e00.532a"),
                    ("rem_caps", "B,R"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Gi1/0/1"),
                    ("rem_sysname", "core1"),
                    ("rem_mgmt_ip", "192.0.2.1"),
                ],
            ),
        ]);
        let core = found_in_rows(&[
            row("arp", &[("ip", "198.51.100.31"), ("mac", "0200.5e00.532a")]),
            row("arp", &[("ip", "192.0.2.32"), ("mac", "0200.5e00.532a")]),
        ]);
        let mut f = Frontier::new(&["192.0.2.7".into()], limits(3, 10, Some("192.0.2.0/24")));
        assert_eq!(f.next_device(), Some(("192.0.2.7".into(), 0)));
        f.learn_found(0, &heard);
        assert_eq!(f.next_device(), Some(("192.0.2.1".into(), 1)));
        f.learn_found(1, &core);
        assert_eq!(f.next_device(), Some(("192.0.2.32".into(), 1)));
        assert_eq!(f.next_device(), None);
        assert!(
            !f.not_followed.iter().any(|(n, _)| n == "ex-sw-01"),
            "{:?}",
            f.not_followed
        );
    }
}
