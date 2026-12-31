//! Following neighbours: "Discover devices" on the
//! catalog-driven collector. The seeds are collected first; every CDP/LLDP
//! neighbour a collected device names (by management address, or by its
//! chassis MAC in the same device's ARP) and every route's next hop is queued
//! one hop further, within the panel's hop, device and subnet limits. An
//! address a collected device already owns is never visited again — a
//! FortiGate reached on its LAN side is not collected a second time on its
//! DMZ address because a switch there names it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::IpAddr;

use corelens_discover::types::DeviceClass;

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
    /// Nothing is followed from a target: no subnet was listed and
    /// "Discover everything" was not ticked. Neighbours are listed.
    pub targets_only: bool,
    /// The kinds of device logged into, as the classic crawler's
    /// "Log in to" chips say; empty means the infrastructure kinds. A
    /// neighbour whose platform and capabilities classify as another kind
    /// is listed, not followed — before any connection is made to it.
    pub login_classes: Vec<DeviceClass>,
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

/// Whether `host` is an address outside the private ranges. A name is
/// not: nothing can be said of where it is.
pub fn is_public_address(host: &str) -> bool {
    host.trim()
        .parse::<IpAddr>()
        .is_ok_and(|ip| !is_private(ip))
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

/// How an address came to be in a run's queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    /// The person named this address as a target.
    Named,
    /// It answered a sweep, of a range among the targets or of a ticked subnet.
    Swept,
    /// A collected device named it: a neighbour, or a route's next hop.
    #[default]
    Followed,
}

/// Who said what kind of device an address is, the weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SaidBy {
    /// A device list's guess from the traffic it saw: an OS, a type.
    DeviceList,
    /// The device itself, in what it advertises to a neighbour.
    Neighbour,
    /// The controller that manages it.
    Controller,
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
    /// Addresses set aside for where they are: a neighbour outside the
    /// subnet limit, or public and unasked for, and a public address that
    /// answered a ticked subnet's scan. Still to be collected if a range
    /// the person named among the targets holds one and finds it answering.
    outside: BTreeSet<String>,
    /// Every address handed out to be collected.
    dialled: BTreeSet<String>,
    /// Every address a collected device said is its own.
    owned: BTreeSet<String>,
    /// Every address a collected device named as a neighbour's or as a
    /// route's next hop.
    pointed_at: BTreeSet<String>,
    /// The device limit ended the run with addresses still to visit.
    cut_short: bool,
    taken: usize,
    /// Neighbours named but not followed, with the reason — for the review's
    /// "not visited" list.
    pub not_followed: Vec<(String, String)>,
    /// Every address each MAC answered for in the ARP tables read so far.
    arp_book: BTreeMap<String, Vec<IpAddr>>,
    /// The same book read the other way: the MACs each address answered with.
    macs_of: BTreeMap<IpAddr, Vec<String>>,
    /// Neighbours heard with no address that no ARP table has yet, with
    /// the hop they were heard at and the hearing device's own subnets.
    waiting: Vec<Heard>,
    /// Every collected device's own subnets.
    subnets_seen: Vec<(IpAddr, u8)>,
    /// The addresses the person named and the ones a sweep found; any
    /// other was followed.
    origin: BTreeMap<String, Origin>,
    /// What the devices collected so far say each address (`192.0.2.1`)
    /// or MAC (`mac:` and twelve hex digits) is, and who said it.
    kinds: BTreeMap<String, (DeviceClass, SaidBy)>,
    /// The addresses of every device that answered, each with the address
    /// that device was dialled on.
    answered: BTreeMap<String, String>,
    /// The gateway addresses devices share among themselves (a first-hop
    /// redundancy group's), each with the address the first collected
    /// device that has it was dialled on.
    shared: BTreeMap<String, String>,
    /// The subnets of each device that answered, by the address it was
    /// dialled on.
    nets_of: BTreeMap<String, Vec<(IpAddr, u8)>>,
    /// Every address a neighbour row gave a device.
    neighbours: BTreeSet<String>,
}

impl Frontier {
    pub fn new(seeds: &[String], limits: Limits) -> Self {
        let mut f = Frontier {
            limits,
            queue: VecDeque::new(),
            seen: BTreeSet::new(),
            beyond_hops: BTreeSet::new(),
            outside: BTreeSet::new(),
            dialled: BTreeSet::new(),
            owned: BTreeSet::new(),
            pointed_at: BTreeSet::new(),
            cut_short: false,
            taken: 0,
            not_followed: Vec::new(),
            arp_book: BTreeMap::new(),
            macs_of: BTreeMap::new(),
            waiting: Vec::new(),
            subnets_seen: Vec::new(),
            origin: BTreeMap::new(),
            kinds: BTreeMap::new(),
            answered: BTreeMap::new(),
            shared: BTreeMap::new(),
            nets_of: BTreeMap::new(),
            neighbours: BTreeSet::new(),
        };
        for s in seeds {
            if f.seen.insert(s.trim().to_string()) {
                f.origin.insert(s.trim().to_string(), Origin::Named);
                f.queue.push_back((s.trim().to_string(), 0));
            }
        }
        f
    }

    /// The next device to collect and its hop, until the device limit.
    pub fn next_device(&mut self) -> Option<(String, u32)> {
        self.next_device_where(|_, _| true)
    }

    /// How `host` came into the queue. A sweep's answers are hop 0 like
    /// the targets, and are not targets: nobody named them.
    pub fn origin_of(&self, host: &str) -> Origin {
        self.origin.get(host.trim()).copied().unwrap_or_default()
    }

    /// The kind of device the devices collected so far say `host` is;
    /// `Unknown` when none says.
    pub fn class_of(&self, host: &str) -> DeviceClass {
        self.kind_of(host)
            .map_or(DeviceClass::Unknown, |(class, _)| class)
    }

    /// The other addresses of the device at `host`, as far as an ARP table
    /// says: every address answered for by a MAC that answers for this one.
    /// One MAC is one device, except a virtual router's, which every pair
    /// using the same group number shares.
    pub fn aliases_of(&self, host: &str) -> Vec<String> {
        let Ok(ip) = host.trim().parse::<IpAddr>() else {
            return Vec::new();
        };
        let mut out = BTreeSet::new();
        for mac in self.macs_of.get(&ip).into_iter().flatten() {
            for other in self.arp_book.get(mac).into_iter().flatten() {
                if *other != ip {
                    out.insert(*other);
                }
            }
        }
        out.iter().map(IpAddr::to_string).collect()
    }

    /// Whether `host` lies in a subnet of the device dialled on `first`;
    /// `None` where that device's subnets were not read. A router answers
    /// with its own MAC for addresses beyond it as well (proxy ARP, or a
    /// route that points at an interface), and those are other devices.
    fn in_a_subnet_of(&self, host: &str, first: &str) -> Option<bool> {
        let nets = self.nets_of.get(first)?;
        let ip = host.trim().parse::<IpAddr>().ok()?;
        Some(nets.iter().any(|net| inside(ip, *net)))
    }

    /// The device `host` turned out to be an address of, by the address that
    /// device was dialled on: one it says is its own, or the gateway address
    /// it shares with another. An address is often dialled before the device
    /// it belongs to has been read, and says nothing of its own when nothing
    /// answers on it. That one MAC answers for both is taken as well where
    /// the address is in a subnet of that device and no neighbour names a
    /// device at it: otherwise it may be another device, which is down.
    /// None for the address a device was read on, and where no device that
    /// answered has it.
    pub fn also_of(&self, host: &str) -> Option<&str> {
        let host = host.trim();
        self.answered
            .get(host)
            .or_else(|| self.shared.get(host))
            .or_else(|| {
                if self.neighbours.contains(host) {
                    return None;
                }
                self.aliases_of(host)
                    .iter()
                    .filter_map(|a| self.answered.get(a))
                    .find(|first| self.in_a_subnet_of(host, first) == Some(true))
            })
            .map(String::as_str)
            .filter(|first| *first != host)
    }

    /// What an ARP table says, as (MAC, address) pairs: a collected
    /// device's, or this machine's own for the addresses a sweep reached.
    /// A MAC that stands for no one device is not kept.
    pub fn learn_arp(&mut self, pairs: &[(String, String)]) {
        for (mac, ip) in pairs {
            let mac = mac_key(mac);
            let Ok(ip) = ip.trim().parse::<IpAddr>() else {
                continue;
            };
            if !one_device(&mac) {
                continue;
            }
            let ips = self.arp_book.entry(mac.clone()).or_default();
            if !ips.contains(&ip) {
                ips.push(ip);
            }
            let macs = self.macs_of.entry(ip).or_default();
            if !macs.contains(&mac) {
                macs.push(mac);
            }
        }
    }

    /// What is said of `host`, by its address or by a MAC it answers
    /// with; the strongest word where two differ.
    fn kind_of(&self, host: &str) -> Option<(DeviceClass, SaidBy)> {
        let host = host.trim();
        let by_mac = host
            .parse::<IpAddr>()
            .ok()
            .and_then(|ip| self.macs_of.get(&ip))
            .into_iter()
            .flatten()
            .filter_map(|mac| self.kinds.get(&format!("mac:{mac}")));
        self.kinds
            .get(host)
            .into_iter()
            .chain(by_mac)
            .copied()
            .max_by_key(|(_, by)| *by)
    }

    fn note_kind(&mut self, key: String, class: DeviceClass, by: SaidBy) {
        if class == DeviceClass::Unknown {
            return;
        }
        // The first word of a rank stands; only a stronger one replaces it.
        if self.kinds.get(&key).is_none_or(|(_, had)| *had < by) {
            self.kinds.insert(key, (class, by));
        }
    }

    /// Why `host` is not logged in to, from what is said of it: a kind not
    /// ticked under "Log in to". A target the person named is never set
    /// aside. A device list's guess decides only a sweep's answer that no
    /// device names: a route or a neighbour naming the address is better
    /// evidence that it is a network device than a guess at its operating
    /// system is that it is not.
    fn set_aside(&self, host: &str, origin: Origin) -> Option<String> {
        if origin == Origin::Named {
            return None;
        }
        let (class, by) = self.kind_of(host)?;
        if by == SaidBy::DeviceList && (origin != Origin::Swept || self.pointed_at.contains(host)) {
            return None;
        }
        not_logged_into(&self.limits.login_classes, class)
    }

    /// Why `host` is not dialled, if it is not: a kind not logged in to
    /// (`set_aside`), or another address (`aliases`) of a device that has
    /// already answered. That holds for a target the person named as
    /// well: the same device would be sent the same logins again, and the
    /// not-visited list says which address it was taken for.
    fn why_not(&self, host: &str, origin: Origin, aliases: &[String]) -> Option<String> {
        self.set_aside(host, origin).or_else(|| {
            aliases
                .iter()
                .filter_map(|a| self.answered.get(a))
                .find(|first| self.in_a_subnet_of(host, first) != Some(false))
                .map(|first| format!("another address of {first}: one MAC answers for both"))
        })
    }

    /// The first device in the queue that `ok` accepts, taken out of it,
    /// and its hop, until the device limit; the ones before it keep their
    /// places. `ok` is given the address and the device's other addresses
    /// (`aliases_of`), so a device with a session on it can be told from
    /// one that is free. `None` when none is accepted now.
    ///
    /// What was learned since an address was queued is applied first: one
    /// a device has since described as a kind not logged in to, and one
    /// that is another address of a device that has answered, leave the
    /// queue for the not-visited list instead of being dialled.
    pub fn next_device_where(
        &mut self,
        mut ok: impl FnMut(&str, &[String]) -> bool,
    ) -> Option<(String, u32)> {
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
        let mut at = 0;
        while at < self.queue.len() {
            let host = self.queue[at].0.clone();
            let aliases = self.aliases_of(&host);
            if let Some(why) = self.why_not(&host, self.origin_of(&host), &aliases) {
                self.queue.remove(at);
                self.not_followed.push((host, why));
                continue;
            }
            if ok(&host, &aliases) {
                let next = self.queue.remove(at)?;
                self.dialled.insert(next.0.clone());
                self.taken += 1;
                return Some(next);
            }
            at += 1;
        }
        None
    }

    /// Addresses a sweep found answering on the login port, queued at hop
    /// 0 behind what is already waiting; one already collected or queued is
    /// not queued again. Returns how many were new. An address a device
    /// named that was never one to follow (a loopback, say) answered all
    /// the same, and is queued.
    ///
    /// One that a neighbour named and the hop limit set aside is queued:
    /// the subnet was ticked to be scanned in full, and the address answers.
    /// It comes off the not-visited list, since it is now visited. Anything
    /// set aside for another reason stays so, and an answer a collected
    /// device describes as a kind not ticked under "Log in to" is listed,
    /// not queued: such a device is not logged in to because a scan found
    /// its port open.
    ///
    /// Nor is a public address: a ticked subnet that holds one is not the
    /// person naming that address, and a login is offered to a public
    /// address only where it was named as a target, singly or inside a
    /// range among the targets. It is listed with that reason and not
    /// dialled for having answered, so nothing is sent to it; a collected
    /// device that names it later has it judged as its neighbour.
    pub fn add_scanned(&mut self, addresses: &[String]) -> usize {
        self.add_swept(addresses, false)
    }

    /// What answered in a range the person named among the targets,
    /// queued as `add_scanned` queues a ticked subnet's answers. The range
    /// is named, so an answer in it that a neighbour had named and the
    /// subnet limit (or its being a public address) had set aside is queued
    /// as well, as an address named singly would be. A kind not logged in
    /// to stays set aside here too.
    pub fn add_range_answers(&mut self, addresses: &[String]) -> usize {
        self.add_swept(addresses, true)
    }

    fn add_swept(&mut self, addresses: &[String], named_range: bool) -> usize {
        let mut added = 0;
        for a in addresses {
            let a = a.trim().to_string();
            // Collected, being collected or waiting its turn already.
            if self.dialled.contains(&a)
                || self.owned.contains(&a)
                || self.queue.iter().any(|(host, _)| *host == a)
            {
                continue;
            }
            // Set aside and listed: only what this sweep overrides comes back.
            let listed = self.not_followed.iter().any(|(host, _)| *host == a);
            // A ticked subnet's scan names no address. This machine's own
            // loopback and a link-local address are not public ones.
            let unasked = !named_range
                && a.parse::<IpAddr>()
                    .is_ok_and(|ip| followable(ip) && !is_private(ip));
            let revived = !unasked
                && (self.beyond_hops.contains(&a) || (named_range && self.outside.contains(&a)));
            if listed && !revived {
                continue;
            }
            if unasked {
                // Not marked as seen: a collected device that names it later
                // judges it as its neighbour. A range among the targets
                // that holds it still collects it.
                self.outside.insert(a.clone());
                self.not_followed.push((a, SCANNED_PUBLIC.into()));
                continue;
            }
            let aliases = self.aliases_of(&a);
            if let Some(why) = self.why_not(&a, Origin::Swept, &aliases) {
                self.seen.insert(a.clone());
                if !listed {
                    self.not_followed.push((a, why));
                }
                continue;
            }
            self.seen.insert(a.clone());
            if revived {
                self.beyond_hops.remove(&a);
                self.outside.remove(&a);
                self.not_followed.retain(|(host, _)| *host != a);
            }
            self.origin.insert(a.clone(), Origin::Swept);
            self.queue.push_back((a, 0));
            added += 1;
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
            self.owned.insert(a.clone());
            self.queue.retain(|(h, _)| h != a);
            // Another address of a device already collected is not one
            // still to visit.
            self.beyond_hops.remove(a);
            self.outside.remove(a);
        }
        for n in neighbours {
            if self.seen.contains(n) {
                continue;
            }
            self.named_since_scanned(n);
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
            } else if self.limits.targets_only {
                self.outside.insert(n.clone());
                self.not_followed.push((
                    n.clone(),
                    corelens_discover::filter::NO_BOUNDARY_GIVEN.into(),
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
                self.outside.insert(n.clone());
                self.not_followed
                    .push((n.clone(), format!("outside {}", nets.join(", "))));
            } else if !is_private(ip) && !named {
                self.outside.insert(n.clone());
                // A public address is the estate's own only where the
                // person says so; the login must not be offered there unasked.
                self.not_followed.push((
                    n.clone(),
                    "outside the private ranges; a subnet limit naming it would allow it".into(),
                ));
            } else {
                self.queue.push_back((n.clone(), hop + 1));
            }
        }
    }

    /// A collected device names `host`, which a ticked subnet's scan had
    /// listed as a public address nobody named: it is judged afresh, as
    /// any neighbour is, and listed again only for what is then found.
    fn named_since_scanned(&mut self, host: &str) {
        if self.outside.contains(host) {
            let before = self.not_followed.len();
            self.not_followed
                .retain(|(h, why)| !(h == host && why == SCANNED_PUBLIC));
            if self.not_followed.len() != before {
                self.outside.remove(host);
            }
        }
    }

    /// Whether this run logs in to devices of `class`: ticked under "Log
    /// in to", or an infrastructure kind where nothing was ticked.
    pub fn logs_into(&self, class: DeviceClass) -> bool {
        not_logged_into(&self.limits.login_classes, class).is_none()
    }

    /// Whether what was collected says `host` is a device this run logs
    /// in to: a collected device names it as its neighbour or as a
    /// route's next hop and nothing describes it as another kind, or a
    /// device describes it as a kind that is ticked. An address nothing
    /// names and nothing describes is not known to be one.
    pub fn known_to_be_logged_into(&self, host: &str) -> bool {
        let host = host.trim();
        if self.pointed_at.contains(host) {
            return self.set_aside(host, Origin::Followed).is_none();
        }
        let class = self.class_of(host);
        class != DeviceClass::Unknown
            && not_logged_into(&self.limits.login_classes, class).is_none()
    }

    /// What one collected device knows, for a run that does not follow
    /// its neighbours: its own addresses, which are not dialled again;
    /// what it says other devices are; and which MAC answers for which
    /// address. A sweep's answers are judged by these as a followed
    /// neighbour is.
    pub fn learn_known(&mut self, found: &Found) {
        self.note(found);
        self.learn(0, &found.own, &[]);
    }

    /// What `found` says other devices are, which MAC answers for which
    /// address, and that its device answered.
    fn note(&mut self, found: &Found) {
        self.neighbours.extend(found.said.keys().cloned());
        for (address, class) in &found.classes {
            self.note_kind(address.clone(), *class, SaidBy::Neighbour);
        }
        for w in &found.waiting {
            self.note_kind(format!("mac:{}", w.mac), w.class, SaidBy::Neighbour);
        }
        for d in &found.described {
            if let Some(address) = &d.address {
                self.note_kind(address.clone(), d.class, d.by);
            }
            if let Some(mac) = &d.mac {
                self.note_kind(format!("mac:{mac}"), d.class, d.by);
            }
        }
        for (mac, ips) in &found.arp {
            let pairs: Vec<(String, String)> =
                ips.iter().map(|ip| (mac.clone(), ip.clone())).collect();
            self.learn_arp(&pairs);
        }
        // A device that answered is known by the address it was dialled on
        // and by every address it says is its own.
        if let (Some(host), true) = (&found.host, found.answered) {
            if !found.subnets.is_empty() {
                self.nets_of
                    .entry(host.clone())
                    .or_insert_with(|| found.subnets.clone());
            }
            for a in found.own.iter().chain(std::iter::once(host)) {
                self.answered
                    .entry(a.clone())
                    .or_insert_with(|| host.clone());
            }
            for a in &found.shared {
                self.shared.entry(a.clone()).or_insert_with(|| host.clone());
            }
        }
    }

    /// Everything one collected device told the frontier (a
    /// neighbour with no address is listed, not dropped). A neighbour heard
    /// with no address that this device's ARP table, or a later one's,
    /// has is followed as if the device that heard it had named that
    /// address; what was said of each such address is returned.
    pub fn learn_found(&mut self, hop: u32, found: &Found) -> Vec<(String, Said)> {
        // What it knows first, so that what it names is judged by it.
        self.note(found);
        self.pointed_at.extend(found.next.iter().cloned());
        // A neighbour of a kind not ticked is listed, never reached.
        // One that said nothing of what it is (no platform, no capabilities)
        // is still tried: the fingerprint will say, and the classic crawler
        // never had the chance to ask.
        let mut next = Vec::new();
        for n in &found.next {
            if self.seen.contains(n) {
                continue;
            }
            self.named_since_scanned(n);
            let public = n.parse::<IpAddr>().is_ok_and(|ip| !is_private(ip));
            let why = if public && found.default_hops.contains(n) {
                // An edge device's default route points at the provider.
                // A subnet limit that happens to hold the address (a WAN
                // subnet) is not a request to offer a login there.
                Some(DEFAULT_HOP.to_string())
            } else {
                self.set_aside(n, Origin::Followed)
            };
            match why {
                Some(why) => {
                    self.seen.insert(n.clone());
                    if why == DEFAULT_HOP {
                        self.outside.insert(n.clone());
                    }
                    self.not_followed.push((n.clone(), why));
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
            if !self.seen.contains(&ip) {
                self.named_since_scanned(&ip);
            }
            match self.set_aside(&ip, Origin::Followed) {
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

/// Whether a MAC stands for one device: not the empty entry of an address
/// nobody answered for, not a group address, and not a virtual router's
/// (VRRP's 00:00:5e:00:01 and :02, HSRP's 00:00:0c:07:ac, 00:00:0c:9f:f
/// and 00:05:73:a0:0, GLBP's 00:07:b4:00), which is the same on every pair
/// of routers that uses the group number.
fn one_device(mac: &str) -> bool {
    const VIRTUAL: [&str; 6] = [
        "00005e0001",
        "00005e0002",
        "00000c07ac",
        "00000c9ff",
        "000573a00",
        "0007b400",
    ];
    let group = u8::from_str_radix(mac.get(..2).unwrap_or("01"), 16).map_or(true, |b| b & 1 == 1);
    mac.len() == 12
        && !group
        && mac.chars().any(|c| c != '0')
        && !VIRTUAL.iter().any(|v| mac.starts_with(v))
}

/// The devices a run has a session on right now, as the device itself or
/// as a device a session goes through. A device carries at most one of a
/// run's sessions at a time: two addresses of one switch are not logged in
/// to together, and the devices found by one parent are reached through it
/// one after another, so a run never takes two of a device's login lines
/// or trips its login-rate protection.
///
/// A device is known by the address it is dialled on, by every other
/// address its MAC answers for in an ARP table read so far, and, where a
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

impl Hold {
    /// The same hold over the device's other addresses as well
    /// (`Frontier::aliases_of`), so none of them is dialled meanwhile.
    pub fn with_addresses(mut self, addresses: &[String]) -> Hold {
        for a in addresses {
            self.0.insert(format!("address:{}", a.trim()));
        }
        self
    }
}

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
pub fn not_logged_into(allowed: &[DeviceClass], class: DeviceClass) -> Option<String> {
    let allowed: Vec<DeviceClass> = if allowed.is_empty() {
        DeviceClass::INFRASTRUCTURE.to_vec()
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
    /// The gateway addresses it shares with other devices: its first-hop
    /// redundancy groups'.
    pub shared: Vec<String>,
    /// Addresses to go to next.
    pub next: Vec<String>,
    /// Neighbours named with no address to reach them on.
    pub unreachable: Vec<String>,
    /// What each next address advertised itself as, by its
    /// platform and capabilities, where a neighbour row said.
    pub classes: BTreeMap<String, DeviceClass>,
    /// What a neighbour row said each next address is called and is: all
    /// that is known of a device before it is dialled, and what a
    /// saved-login rule by name or by vendor is judged on.
    pub said: BTreeMap<String, Said>,
    /// Every address each MAC answered for in its ARP table, as listed.
    pub arp: BTreeMap<String, Vec<String>>,
    /// Neighbours with no address its own ARP table had either: another
    /// device's may.
    pub waiting: Vec<Waiting>,
    /// Its own subnets, from its interfaces' addresses and lengths.
    pub subnets: Vec<(IpAddr, u8)>,
    /// The next addresses that are a default route's next hop and that
    /// no neighbour names.
    pub default_hops: Vec<String>,
    /// What its own tables say other devices are: the access points it
    /// manages, and the devices its device list has identified.
    pub described: Vec<Described>,
    /// The address it was dialled on, when this is a run's account of a
    /// device and not only rows.
    pub host: Option<String>,
    /// Whether it answered: it was collected, or its server took a login
    /// or otherwise spoke. A device that answered is not opened again on
    /// another address its MAC answers for; one whose port stayed silent
    /// was sent nothing, and may be reached on another.
    pub answered: bool,
}

/// What a collected device's own tables say another device is.
#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    pub address: Option<String>,
    /// Twelve lower-case hex digits.
    pub mac: Option<String>,
    pub class: DeviceClass,
    pub by: SaidBy,
}

/// A neighbour heard with no address, by the MAC an ARP table may have.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub name: String,
    /// Its chassis MAC, twelve lower-case hex digits.
    pub mac: String,
    pub class: DeviceClass,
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

/// Why a public address that answered a ticked subnet's scan is listed and
/// not dialled.
pub const SCANNED_PUBLIC: &str =
    "answered a scan of a listed subnet and is outside the private ranges; a login is offered there only to an address named as a target, singly or inside a range among the targets";

/// Why a default route's public next hop is listed and not followed.
const DEFAULT_HOP: &str =
    "the next hop of a default route, outside the private ranges; naming it as a target would collect it";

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
    found.host = Some(run.host.clone());
    // It answered when it was identified, when its server showed a key,
    // or when the session ended on something only a device that is there
    // can say. A port that stayed silent was sent no login.
    found.answered = run.os.is_some()
        || run.host_key.is_some()
        || matches!(run.failure.as_deref(), Some("host_key" | "unrecognised"))
        || run
            .failure
            .as_deref()
            .is_some_and(crate::failure::login_refused);
    found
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

/// A prefix length as a table writes it: `24`, `/24`, or a dotted mask
/// (`255.255.255.0`), which FortiOS and a UniFi switch give. A mask with
/// a hole in it is no length.
fn prefix_len(text: &str) -> Option<u8> {
    let t = text.trim().trim_start_matches('/');
    if let Ok(n) = t.parse::<u8>() {
        return Some(n);
    }
    let mask = u32::from(t.parse::<std::net::Ipv4Addr>().ok()?);
    (mask.leading_ones() + mask.trailing_zeros() == 32).then(|| mask.leading_ones() as u8)
}

/// Whether a route row is a default route: `0.0.0.0/0`, `::/0`, the
/// unspecified address with a length or mask of zero or none beside it,
/// or the word.
fn is_default_route(n: &crate::tables::Normalised) -> bool {
    let prefix = n.columns.get("prefix").map_or("", |p| p.trim());
    let (net, len) = match prefix.split_once('/') {
        Some((net, len)) => (net, Some(len)),
        None => (prefix, n.columns.get("mask").map(String::as_str)),
    };
    net.eq_ignore_ascii_case("default")
        || (net.parse::<IpAddr>().is_ok_and(|ip| ip.is_unspecified())
            && len
                .filter(|l| !l.trim().is_empty())
                .is_none_or(|l| prefix_len(l) == Some(0)))
}

/// What a device list's row says a device is: the judgment every engine
/// that reads such a list shares, over this row's columns.
fn class_from_device_list(n: &crate::tables::Normalised) -> DeviceClass {
    let text = |column: &str| n.columns.get(column).map(String::as_str);
    corelens_discover::classify::class_from_device_list(
        text("platform"),
        text("capabilities"),
        text("system_description"),
    )
}

/// One neighbour, from every row that speaks of it. Two commands on one
/// device describe a neighbour between them (one gives its chassis and
/// management address, another the same chassis and its name), and a row
/// taken alone is then an address with no name and a name with no address.
#[derive(Debug, Default)]
struct Neighbour {
    local_if: Option<String>,
    port_id: Option<String>,
    /// Twelve lower-case hex digits.
    chassis: Option<String>,
    addresses: Vec<String>,
    name: Option<String>,
    platform: Option<String>,
    caps: Vec<String>,
}

impl Neighbour {
    fn of(n: &crate::tables::Normalised) -> Neighbour {
        let text = |column: &str| {
            n.columns
                .get(column)
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
        };
        Neighbour {
            local_if: text("local_if"),
            port_id: text("rem_port_id"),
            chassis: n
                .columns
                .get("rem_chassis_id")
                .map(|c| mac_key(c))
                .filter(|m| m.len() == 12),
            addresses: n
                .columns
                .get("rem_mgmt_ip")
                .into_iter()
                .flat_map(|v| addresses_in(v))
                .map(str::to_string)
                .collect(),
            name: text("rem_sysname"),
            platform: text("rem_platform"),
            caps: n
                .columns
                .get("rem_caps")
                .map(|c| {
                    c.split([',', ' ', ';'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// Whether `other` speaks of the same neighbour: the same chassis; or,
    /// where one of the two gives no chassis, the same local port and the
    /// same name, or, where one gives no name either, the same port at the
    /// far end. Two devices behind one port differ in chassis or in name.
    fn same_as(&self, other: &Neighbour) -> bool {
        let short = |name: &str| name.split('.').next().unwrap_or("").to_ascii_lowercase();
        match (&self.chassis, &other.chassis) {
            (Some(a), Some(b)) => a == b,
            _ => {
                self.local_if.is_some()
                    && self.local_if == other.local_if
                    && match (&self.name, &other.name) {
                        (Some(a), Some(b)) => short(a) == short(b),
                        _ => self.port_id.is_some() && self.port_id == other.port_id,
                    }
            }
        }
    }

    /// Everything `other` adds: what this one has stands.
    fn take_in(&mut self, other: Neighbour) {
        self.local_if = self.local_if.take().or(other.local_if);
        self.port_id = self.port_id.take().or(other.port_id);
        self.chassis = self.chassis.take().or(other.chassis);
        self.name = self.name.take().or(other.name);
        self.platform = self.platform.take().or(other.platform);
        for a in other.addresses {
            if !self.addresses.contains(&a) {
                self.addresses.push(a);
            }
        }
        for c in other.caps {
            if !self.caps.contains(&c) {
                self.caps.push(c);
            }
        }
    }
}

/// From one device's rows: its own addresses, and where to go next —
/// each CDP/LLDP neighbour's management address, or, where the neighbour
/// advertises none (a FortiSwitch does not), the address this device's
/// ARP table has for the neighbour's chassis MAC; and every route's next
/// hop, which is how a firewall that sends no LLDP is reached, as the
/// older crawler reached it through the default route. With the
/// neighbours no address reaches.
pub fn found_in_rows(rows: &[crate::tables::Normalised]) -> Found {
    let mut own = BTreeSet::new();
    let mut shared = BTreeSet::new();
    let mut next = BTreeSet::new();
    let mut unreachable = BTreeSet::new();
    let mut classes = BTreeMap::new();
    let mut said = BTreeMap::new();
    // Every address each MAC answered for, in the order listed.
    let mut arp: BTreeMap<String, Vec<IpAddr>> = Default::default();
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
    // Its own subnets, which say which of a MAC's addresses is on its
    // network. A port with no address (0.0.0.0 and a mask of 0.0.0.0, as
    // FortiOS lists one) is no subnet: every address would be inside it.
    let mut subnets: Vec<(IpAddr, u8)> = Vec::new();
    for n in rows.iter().filter(|n| n.table == "ip_address") {
        let len = n.columns.get("prefixlen").and_then(|l| prefix_len(l));
        for v in n.columns.get("ip").into_iter() {
            for a in v.split([',', ' ']).map(str::trim).filter(|a| !a.is_empty()) {
                let (ip, l) = match a.split_once('/') {
                    Some((ip, l)) => (ip, prefix_len(l)),
                    None => (a, len),
                };
                let (Ok(ip), Some(l)) = (ip.parse::<IpAddr>(), l) else {
                    continue;
                };
                let longest = if ip.is_ipv4() { 32 } else { 128 };
                if ip.is_unspecified() || l == 0 || l > longest {
                    continue;
                }
                if !subnets.contains(&(ip, l)) {
                    subnets.push((ip, l));
                }
            }
        }
    }
    // Its neighbours, each from every row that speaks of it.
    let mut neighbours: Vec<Neighbour> = Vec::new();
    for n in rows.iter().filter(|n| n.table == "neighbor") {
        let heard = Neighbour::of(n);
        match neighbours.iter_mut().find(|known| known.same_as(&heard)) {
            Some(known) => known.take_in(heard),
            None => neighbours.push(heard),
        }
    }
    let mut waiting = Vec::new();
    for n in neighbours {
        let mut named = n.addresses.clone();
        if named.is_empty() {
            named.extend(
                n.chassis
                    .as_ref()
                    .and_then(|m| arp.get(m))
                    .and_then(|ips| choose_address(ips, &subnets, &[]))
                    .map(|ip| ip.to_string()),
            );
        }
        // What the neighbour says it is, from its platform and capabilities.
        let class = corelens_discover::classify::classify(n.platform.as_deref(), &n.caps, None);
        let what = Said {
            name: n.name.clone(),
            platform: n.platform.clone(),
        };
        if named.is_empty() {
            if let Some(name) = n.name {
                unreachable.insert(name.clone());
                if let Some(mac) = n.chassis {
                    waiting.push(Waiting {
                        name,
                        mac,
                        class,
                        said: what,
                    });
                }
            }
            continue;
        }
        for a in &named {
            classes.entry(a.clone()).or_insert(class);
            said.entry(a.clone()).or_insert_with(|| what.clone());
        }
        next.extend(named);
    }
    // Next hops by the routes that name them: a default route's is where
    // the device sends everything it has no route for.
    let mut default_hops = BTreeSet::new();
    let mut other_hops = BTreeSet::new();
    let mut described = Vec::new();
    for n in rows {
        match n.table.as_str() {
            "ip_address" => own.extend(
                n.columns
                    .get("ip")
                    .into_iter()
                    .flat_map(|v| addresses_in(v))
                    .filter(|a| a.parse::<IpAddr>().is_ok_and(|ip| !ip.is_unspecified()))
                    .map(str::to_string),
            ),
            "fhrp" => shared.extend(
                n.columns
                    .get("vip")
                    .into_iter()
                    .flat_map(|v| addresses_in(v))
                    .filter(|a| a.parse::<IpAddr>().is_ok_and(|ip| !ip.is_unspecified()))
                    .map(str::to_string),
            ),
            "route" => {
                let hops = n
                    .columns
                    .get("next_hop")
                    .into_iter()
                    .flat_map(|v| addresses_in(v))
                    .map(str::to_string);
                if is_default_route(n) {
                    default_hops.extend(hops);
                } else {
                    other_hops.extend(hops);
                }
            }
            // The access points a controller manages are its own to
            // describe, whatever else names their addresses.
            "ap" => {
                let address = n
                    .columns
                    .get("ap_ip")
                    .and_then(|v| addresses_in(v).next())
                    .map(str::to_string);
                let mac = n
                    .columns
                    .get("ap_mac")
                    .map(|m| mac_key(m))
                    .filter(|m| m.len() == 12);
                if address.is_some() || mac.is_some() {
                    described.push(Described {
                        address,
                        mac,
                        class: DeviceClass::AccessPoint,
                        by: SaidBy::Controller,
                    });
                }
            }
            "endpoint_profile" => {
                let mac = n
                    .columns
                    .get("mac")
                    .map(|m| mac_key(m))
                    .filter(|m| m.len() == 12);
                let class = class_from_device_list(n);
                if mac.is_some() && class != DeviceClass::Unknown {
                    described.push(Described {
                        address: None,
                        mac,
                        class,
                        by: SaidBy::DeviceList,
                    });
                }
            }
            _ => {}
        }
    }
    // A neighbour that names the address itself is evidence of its own;
    // another route through the same next hop is not.
    default_hops.retain(|a| !next.contains(a));
    next.extend(default_hops.iter().cloned());
    next.extend(other_hops);
    for a in &own {
        next.remove(a);
    }
    Found {
        own: own.into_iter().collect(),
        shared: shared.into_iter().collect(),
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
        default_hops: default_hops.into_iter().collect(),
        described,
        host: None,
        answered: false,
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
            targets_only: false,
        }
    }

    /// Servers are logged in to only where they are ticked: not by a run
    /// that ticked nothing, nor by one that ticked other kinds.
    #[test]
    fn a_run_logs_in_to_servers_only_where_they_are_ticked() {
        use corelens_discover::types::DeviceClass;
        let frontier = |classes: Vec<DeviceClass>| {
            let mut l = limits(2, 10, None);
            l.login_classes = classes;
            Frontier::new(&["192.0.2.7".into()], l)
        };
        assert!(!frontier(Vec::new()).logs_into(DeviceClass::Server));
        assert!(frontier(Vec::new()).logs_into(DeviceClass::Switch));
        let unclassified = frontier(vec![DeviceClass::Switch, DeviceClass::Unknown]);
        assert!(!unclassified.logs_into(DeviceClass::Server));
        assert!(unclassified.logs_into(DeviceClass::Unknown));
        assert!(frontier(vec![DeviceClass::Server]).logs_into(DeviceClass::Server));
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
        let Found { own, next, .. } = found_in_rows(&rows);
        assert_eq!(own, vec!["192.0.2.7"]);
        assert_eq!(next, vec!["192.0.2.1", "192.0.2.112", "192.0.2.203"]);
    }

    /// A neighbour outside the private ranges is followed only when a
    /// subnet limit includes it. (A default route's next hop there is
    /// not followed even then: see the test of that name.)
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

    /// With no subnet listed and "Discover everything" not ticked, the
    /// targets alone are collected and their neighbours are listed.
    #[test]
    fn targets_alone_when_no_boundary_was_given() {
        let mut f = Frontier::new(
            &["10.0.0.1".to_string()],
            Limits {
                max_hops: 5,
                max_devices: 50,
                targets_only: true,
                ..Default::default()
            },
        );
        assert_eq!(f.next_device(), Some(("10.0.0.1".to_string(), 0)));
        f.learn(0, &["10.0.0.1".to_string()], &["10.0.0.2".to_string()]);
        assert_eq!(f.next_device(), None);
        assert_eq!(f.not_followed.len(), 1);
        assert_eq!(
            f.not_followed[0].1,
            corelens_discover::filter::NO_BOUNDARY_GIVEN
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
            let next = found_in_rows(&rows).next;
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
    /// A FortiGate and a UniFi switch give an interface's mask dotted, and
    /// a port with no address as 0.0.0.0 with a mask of 0.0.0.0. The mask
    /// is the subnet's length all the same, and the empty port is neither
    /// an address of the device nor a subnet every address is inside.
    #[test]
    fn a_dotted_mask_says_which_of_a_macs_addresses_is_on_the_hearing_devices_subnet() {
        let found = found_in_rows(&[
            row(
                "ip_address",
                &[
                    ("interface", "vlan1"),
                    ("ip", "198.51.100.112"),
                    ("prefixlen", "255.255.255.0"),
                ],
            ),
            row(
                "ip_address",
                &[
                    ("interface", "port9"),
                    ("ip", "0.0.0.0"),
                    ("prefixlen", "0.0.0.0"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Port 8"),
                    ("rem_chassis_id", "02:5e:00:00:00:01"),
                    ("rem_sysname", "edge-fw.example.test"),
                ],
            ),
            row("arp", &[("ip", "192.0.2.1"), ("mac", "02:5e:00:00:00:01")]),
            row(
                "arp",
                &[("ip", "198.51.100.1"), ("mac", "02:5e:00:00:00:01")],
            ),
        ]);
        assert_eq!(found.subnets, vec![("198.51.100.112".parse().unwrap(), 24)]);
        assert_eq!(found.own, vec!["198.51.100.112"]);
        assert_eq!(found.next, vec!["198.51.100.1"]);
    }

    /// One command gives a neighbour's chassis and management address, a
    /// second the same chassis and its name: one neighbour, with its
    /// address and its name, and not also a name with no address.
    #[test]
    fn a_neighbour_heard_twice_is_one_neighbour_with_its_address_and_its_name() {
        let found = found_in_rows(&[
            row(
                "ip_address",
                &[("ip", "198.51.100.112"), ("prefixlen", "24")],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Port 4"),
                    ("rem_chassis_id", "02:5e:00:00:00:80"),
                    ("rem_mgmt_ip", "198.51.100.7"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Port 4"),
                    ("rem_chassis_id", "02:5e:00:00:00:80"),
                    ("rem_sysname", "core-sw.example.test"),
                    ("rem_caps", "Bridge"),
                ],
            ),
            // The address answers ARP with another of the switch's MACs.
            row(
                "arp",
                &[("ip", "198.51.100.7"), ("mac", "02:5e:00:00:00:c0")],
            ),
            // A neighbour with no chassis, heard by CDP with its address
            // and by LLDP with its name, on one port under one port id.
            row(
                "neighbor",
                &[
                    ("local_if", "Port 5"),
                    ("rem_port_id", "Gi0/1"),
                    ("rem_mgmt_ip", "198.51.100.8"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Port 5"),
                    ("rem_port_id", "Gi0/1"),
                    ("rem_sysname", "acc-sw"),
                ],
            ),
            // Two devices behind one port are two neighbours.
            row(
                "neighbor",
                &[
                    ("local_if", "Port 6"),
                    ("rem_port_id", "eth0"),
                    ("rem_sysname", "desk-a"),
                    ("rem_mgmt_ip", "198.51.100.20"),
                ],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Port 6"),
                    ("rem_port_id", "eth0"),
                    ("rem_sysname", "desk-b"),
                ],
            ),
        ]);
        assert_eq!(
            found.next,
            vec!["198.51.100.20", "198.51.100.7", "198.51.100.8"]
        );
        assert_eq!(found.unreachable, vec!["desk-b"]);
        assert!(found.waiting.is_empty(), "{:?}", found.waiting);
        assert_eq!(
            found.said["198.51.100.7"].name.as_deref(),
            Some("core-sw.example.test")
        );
        assert_eq!(found.said["198.51.100.8"].name.as_deref(), Some("acc-sw"));
        assert_eq!(found.said["198.51.100.20"].name.as_deref(), Some("desk-a"));
        assert_eq!(
            found.classes.get("198.51.100.7"),
            Some(&corelens_discover::types::DeviceClass::Switch),
            "what the second reply said it is"
        );
    }

    /// An edge firewall's default route points at the provider's router.
    /// A subnet limit that happens to hold that address (a WAN subnet) is
    /// not the person asking for a login to be offered there: only naming
    /// the address as a target is. Another route's next hop, and a private
    /// one, are followed as before.
    #[test]
    fn a_public_next_hop_of_a_default_route_is_followed_only_as_a_named_target() {
        let why = "the next hop of a default route, outside the private ranges; naming it as a target would collect it";
        for default in [
            vec![("prefix", "0.0.0.0/0")],
            vec![("prefix", "0.0.0.0"), ("mask", "0")],
            vec![("prefix", "0.0.0.0"), ("mask", "0.0.0.0")],
            vec![("prefix", "default")],
        ] {
            let mut route = default.clone();
            route.push(("next_hop", "203.0.113.1"));
            let found = found_in_rows(&[
                row("ip_address", &[("ip", "10.0.0.1"), ("prefixlen", "24")]),
                row(
                    "ip_address",
                    &[("ip", "203.0.113.2"), ("prefixlen", "255.255.255.0")],
                ),
                row("route", &route),
                row(
                    "route",
                    &[("prefix", "198.51.100.0/24"), ("next_hop", "10.0.0.2")],
                ),
                row(
                    "route",
                    &[("prefix", "192.0.2.0/24"), ("next_hop", "203.0.113.9")],
                ),
            ]);
            let mut l = limits(3, 10, Some("10.0.0.0/24"));
            l.subnets.push(parse_subnet("203.0.113.0/24").unwrap());
            let mut f = Frontier::new(&["10.0.0.1".into()], l.clone());
            f.next_device();
            f.learn_found(0, &found);
            assert_eq!(f.next_device(), Some(("10.0.0.2".into(), 1)), "{default:?}");
            assert_eq!(
                f.next_device(),
                Some(("203.0.113.9".into(), 1)),
                "another route's next hop, inside a subnet the limit names"
            );
            assert_eq!(f.next_device(), None, "{default:?}");
            assert_eq!(
                f.not_followed,
                vec![("203.0.113.1".into(), why.into())],
                "{default:?}"
            );
            // Named as a target, it is collected.
            let mut f = Frontier::new(&["10.0.0.1".into(), "203.0.113.1".into()], l);
            f.next_device();
            f.learn_found(0, &found);
            assert_eq!(f.next_device(), Some(("203.0.113.1".into(), 0)));
            assert!(f.not_followed.is_empty());
        }
        // A private next hop of a default route is the estate's own router.
        let found = found_in_rows(&[
            row("ip_address", &[("ip", "10.0.0.7"), ("prefixlen", "24")]),
            row(
                "route",
                &[("prefix", "0.0.0.0/0"), ("next_hop", "10.0.0.1")],
            ),
        ]);
        let mut f = Frontier::new(&["10.0.0.7".into()], limits(3, 10, None));
        f.next_device();
        f.learn_found(0, &found);
        assert_eq!(f.next_device(), Some(("10.0.0.1".into(), 1)));
    }

    /// The next device no session is on, as a run takes it: held by its
    /// address and by every other address its MAC answers for.
    fn take(f: &mut Frontier, flying: &mut InFlight) -> Option<(String, Hold)> {
        let (host, _) = f.next_device_where(|h, same| {
            flying.is_free(&InFlight::hold_for(h, None, &[]).with_addresses(same))
        })?;
        let hold =
            flying.take(InFlight::hold_for(&host, None, &[]).with_addresses(&f.aliases_of(&host)));
        Some((host, hold))
    }

    /// What a device that was dialled on `host` tells the frontier.
    fn finished(host: &str, answered: bool, rows: &[crate::tables::Normalised]) -> Found {
        let mut found = found_in_rows(rows);
        if !found.own.iter().any(|a| a == host) {
            found.own.push(host.to_string());
        }
        found.host = Some(host.to_string());
        found.answered = answered;
        found
    }

    /// A switch that finishes first names the firewall by its chassis,
    /// and its ARP table has that MAC on two addresses: the one the firewall
    /// is being collected on and the one on the switch's own subnet.
    fn switch_that_hears_the_firewall() -> Vec<crate::tables::Normalised> {
        vec![
            row(
                "ip_address",
                &[("ip", "198.51.100.112"), ("prefixlen", "24")],
            ),
            row(
                "neighbor",
                &[
                    ("local_if", "Port 8"),
                    ("rem_chassis_id", "02:5e:00:00:00:01"),
                    ("rem_sysname", "edge-fw"),
                ],
            ),
            row(
                "arp",
                &[("ip", "198.51.100.1"), ("mac", "02:5e:00:00:00:01")],
            ),
            row("arp", &[("ip", "192.0.2.1"), ("mac", "02:5e:00:00:00:01")]),
        ]
    }

    fn two_subnets() -> Limits {
        let mut l = limits(3, 10, Some("198.51.100.0/24"));
        l.subnets.push(parse_subnet("192.0.2.0/24").unwrap());
        l
    }

    /// A device with a session on it is not opened again on another of its
    /// addresses: the other address waits, and is gone from the queue once
    /// the device has said the address is its own.
    #[test]
    fn another_address_of_a_device_in_flight_waits_and_is_then_dropped() {
        let mut f = Frontier::new(
            &["192.0.2.1".into(), "198.51.100.112".into()],
            two_subnets(),
        );
        let mut flying = InFlight::default();
        let (firewall, firewall_hold) = take(&mut f, &mut flying).unwrap();
        let (switch, switch_hold) = take(&mut f, &mut flying).unwrap();
        assert_eq!(
            (firewall.as_str(), switch.as_str()),
            ("192.0.2.1", "198.51.100.112")
        );
        flying.release(&switch_hold);
        f.learn_found(
            0,
            &finished(&switch, true, &switch_that_hears_the_firewall()),
        );
        assert_eq!(f.waiting(), 1, "the firewall's other address is queued");
        assert_eq!(
            take(&mut f, &mut flying),
            None,
            "a second session on the firewall while its first is open"
        );
        flying.release(&firewall_hold);
        f.learn_found(
            0,
            &finished(
                &firewall,
                true,
                &[
                    row("ip_address", &[("ip", "192.0.2.1"), ("prefixlen", "24")]),
                    row("ip_address", &[("ip", "198.51.100.1"), ("prefixlen", "24")]),
                ],
            ),
        );
        assert_eq!(take(&mut f, &mut flying), None);
        assert!(f.not_followed.is_empty(), "{:?}", f.not_followed);
    }

    /// A device that answered and did not list the other address (its
    /// logins were refused, or its own table is short) is still one device
    /// by its MAC: the other address is listed, not dialled. One whose port
    /// never answered was sent no login, and may answer on the other.
    #[test]
    fn another_address_of_a_device_that_answered_is_listed_and_not_dialled() {
        for answered in [true, false] {
            let mut f = Frontier::new(
                &["192.0.2.1".into(), "198.51.100.112".into()],
                two_subnets(),
            );
            let mut flying = InFlight::default();
            let (firewall, firewall_hold) = take(&mut f, &mut flying).unwrap();
            let (switch, switch_hold) = take(&mut f, &mut flying).unwrap();
            flying.release(&switch_hold);
            f.learn_found(
                0,
                &finished(&switch, true, &switch_that_hears_the_firewall()),
            );
            flying.release(&firewall_hold);
            f.learn_found(0, &finished(&firewall, answered, &[]));
            if answered {
                assert_eq!(take(&mut f, &mut flying), None);
                assert_eq!(
                    f.not_followed,
                    vec![(
                        "198.51.100.1".into(),
                        "another address of 192.0.2.1: one MAC answers for both".into()
                    )]
                );
            } else {
                assert_eq!(
                    take(&mut f, &mut flying).map(|(h, _)| h).as_deref(),
                    Some("198.51.100.1")
                );
            }
        }
    }

    /// Two addresses that answered a sweep with one MAC, as this machine's
    /// own neighbour table has them, are one device: one session, then the
    /// other address listed. A virtual router's MAC (the same on every pair
    /// that uses the group number) ties nothing together.
    #[test]
    fn two_sweep_answers_with_one_mac_are_one_device() {
        let mut f = Frontier::new(&[], limits(3, 10, None));
        f.learn_arp(&[
            ("02:5e:00:00:00:01".into(), "10.1.1.1".into()),
            ("02:5e:00:00:00:01".into(), "10.1.1.129".into()),
            ("00:00:5e:00:01:01".into(), "10.1.2.1".into()),
            ("00:00:5e:00:01:01".into(), "10.1.3.1".into()),
            ("00:00:0c:07:ac:01".into(), "10.1.4.1".into()),
            ("00:00:0c:07:ac:01".into(), "10.1.5.1".into()),
            ("00:00:00:00:00:00".into(), "10.1.6.1".into()),
            ("00:00:00:00:00:00".into(), "10.1.7.1".into()),
        ]);
        assert_eq!(f.aliases_of("10.1.1.1"), vec!["10.1.1.129"]);
        for other in ["10.1.2.1", "10.1.4.1", "10.1.6.1"] {
            assert!(f.aliases_of(other).is_empty(), "{other}");
        }
        assert_eq!(f.add_scanned(&["10.1.1.1".into(), "10.1.1.129".into()]), 2);
        let mut flying = InFlight::default();
        let (first, hold) = take(&mut f, &mut flying).unwrap();
        assert_eq!(first, "10.1.1.1");
        assert_eq!(take(&mut f, &mut flying), None);
        flying.release(&hold);
        f.learn_found(0, &finished(&first, true, &[]));
        assert_eq!(take(&mut f, &mut flying), None);
        assert_eq!(f.not_followed.len(), 1);
        assert_eq!(f.not_followed[0].0, "10.1.1.129");

        // Named as targets, the two are one device all the same.
        let named = ["10.1.1.1".to_string(), "10.1.1.129".to_string()];
        let mut f = Frontier::new(&named, limits(3, 10, None));
        f.learn_arp(&[
            ("02:5e:00:00:00:01".into(), "10.1.1.1".into()),
            ("02:5e:00:00:00:01".into(), "10.1.1.129".into()),
        ]);
        let mut flying = InFlight::default();
        let (first, hold) = take(&mut f, &mut flying).unwrap();
        assert_eq!(take(&mut f, &mut flying), None, "not both at once");
        flying.release(&hold);
        f.learn_found(0, &finished(&first, true, &[]));
        assert_eq!(take(&mut f, &mut flying), None);
        assert_eq!(
            f.not_followed,
            vec![(
                "10.1.1.129".into(),
                "another address of 10.1.1.1: one MAC answers for both".into()
            )]
        );
    }

    /// A router with proxy ARP answers with its own MAC for the devices
    /// beyond it. A silent one of those is a device that is down, and no
    /// other address of the router; one waiting to be visited is visited.
    /// What the router says is its own, and an address on its subnet that
    /// its MAC answers for and nobody names a device at, are its addresses.
    #[test]
    fn an_address_a_router_answers_for_by_proxy_is_another_device() {
        let mut f = Frontier::new(&["192.0.2.1".into()], limits(3, 10, Some("10.20.0.0/24")));
        let core = [
            row("ip_address", &[("ip", "192.0.2.1"), ("prefixlen", "30")]),
            row("ip_address", &[("ip", "198.51.100.1"), ("prefixlen", "24")]),
        ];
        let mac = "02:5e:00:00:00:01";
        let branch = [
            row("ip_address", &[("ip", "192.0.2.2"), ("prefixlen", "30")]),
            row("arp", &[("ip", "192.0.2.1"), ("mac", mac)]),
            // By proxy: another site's switch.
            row("arp", &[("ip", "10.20.0.5"), ("mac", mac)]),
            // On the router's own subnet, and in no table of its own.
            row("arp", &[("ip", "198.51.100.9"), ("mac", mac)]),
            // The same, where a neighbour names a device at the address.
            row("arp", &[("ip", "198.51.100.7"), ("mac", mac)]),
            row(
                "neighbor",
                &[("rem_sysname", "ACC-7"), ("rem_mgmt_ip", "198.51.100.7")],
            ),
        ];
        f.learn_found(0, &finished("192.0.2.1", true, &core));
        f.learn_found(0, &finished("192.0.2.2", true, &branch));
        assert_eq!(f.also_of("198.51.100.1"), Some("192.0.2.1"));
        assert_eq!(f.also_of("198.51.100.9"), Some("192.0.2.1"));
        assert_eq!(f.also_of("198.51.100.7"), None);
        assert_eq!(f.also_of("10.20.0.5"), None);
        assert_eq!(f.also_of("192.0.2.1"), None);
        // Nor is the switch beyond the router left out as its address.
        assert_eq!(
            f.add_scanned(&["10.20.0.5".into(), "198.51.100.9".into()]),
            1
        );
        assert!(f.not_followed.iter().any(|(a, _)| a == "198.51.100.9"));
        assert!(!f.not_followed.iter().any(|(a, _)| a == "10.20.0.5"));
    }

    /// What a collected device already says of an address decides whether
    /// it is logged in to, under the kinds ticked: the controller's own
    /// access points, however they were come by, and a sweep answer its
    /// device list calls a workstation. A device list's guess does not hold
    /// back an address a route names, and nothing holds back a target.
    #[test]
    fn a_scan_answer_a_collected_device_calls_a_workstation_is_listed_not_dialled() {
        use corelens_discover::types::DeviceClass;
        let mut l = limits(3, 20, Some("10.20.0.0/24"));
        l.login_classes = vec![
            DeviceClass::Switch,
            DeviceClass::Router,
            DeviceClass::Firewall,
        ];
        let mut f = Frontier::new(&["10.20.0.1".into(), "10.20.0.130".into()], l);
        f.next_device();
        let found = finished(
            "10.20.0.1",
            true,
            &[
                row("ip_address", &[("ip", "10.20.0.1"), ("prefixlen", "24")]),
                row(
                    "arp",
                    &[("ip", "10.20.0.129"), ("mac", "02:5e:00:00:00:81")],
                ),
                row(
                    "arp",
                    &[("ip", "10.20.0.130"), ("mac", "02:5e:00:00:00:82")],
                ),
                row("arp", &[("ip", "10.20.0.2"), ("mac", "02:5e:00:00:00:02")]),
                row("arp", &[("ip", "10.20.0.22"), ("mac", "02:5e:00:00:00:16")]),
                row(
                    "endpoint_profile",
                    &[
                        ("mac", "02:5e:00:00:00:81"),
                        ("system_description", "Windows 11 Pro"),
                    ],
                ),
                row(
                    "endpoint_profile",
                    &[("mac", "02:5e:00:00:00:82"), ("capabilities", "Computer")],
                ),
                // The device list's guess at a small router a route goes through.
                row(
                    "endpoint_profile",
                    &[
                        ("mac", "02:5e:00:00:00:02"),
                        ("system_description", "Windows"),
                    ],
                ),
                row(
                    "ap",
                    &[
                        ("ap_name", "ap-hall"),
                        ("ap_ip", "10.20.0.21"),
                        ("ap_mac", "02:5e:00:00:00:15"),
                    ],
                ),
                // An access point the controller lists by its MAC alone.
                row(
                    "ap",
                    &[("ap_name", "ap-yard"), ("ap_mac", "02:5e:00:00:00:16")],
                ),
                row(
                    "route",
                    &[("prefix", "198.51.100.0/24"), ("next_hop", "10.20.0.21")],
                ),
                row(
                    "route",
                    &[("prefix", "203.0.113.0/24"), ("next_hop", "10.20.0.2")],
                ),
            ],
        );
        f.learn_found(0, &found);
        assert_eq!(
            f.add_scanned(&[
                "10.20.0.129".into(),
                "10.20.0.22".into(),
                "10.20.0.50".into()
            ]),
            1,
            "only the answer nothing describes is queued"
        );
        let mut dialled = Vec::new();
        while let Some((host, _)) = f.next_device() {
            dialled.push(host);
        }
        assert_eq!(
            dialled,
            vec!["10.20.0.130", "10.20.0.2", "10.20.0.50"],
            "the named target, the route's next hop and the unknown answer"
        );
        let listed = |address: &str| {
            f.not_followed
                .iter()
                .find(|(a, _)| a == address)
                .map(|(_, why)| why.as_str())
        };
        assert_eq!(
            listed("10.20.0.129"),
            Some("an endpoint is not a kind this run logs into")
        );
        for ap in ["10.20.0.21", "10.20.0.22"] {
            assert_eq!(
                listed(ap),
                Some("an access point is not a kind this run logs into"),
                "{ap}"
            );
        }
        assert_eq!(f.not_followed.len(), 3, "{:?}", f.not_followed);
    }

    /// What a later device says of an address already queued is heard
    /// before the address is dialled.
    #[test]
    fn a_queued_address_a_later_device_describes_is_not_dialled() {
        let mut f = Frontier::new(
            &["192.0.2.7".into(), "192.0.2.1".into()],
            limits(3, 20, Some("192.0.2.0/24")),
        );
        f.next_device();
        f.next_device();
        f.learn_found(
            0,
            &finished(
                "192.0.2.7",
                true,
                &[row(
                    "route",
                    &[("prefix", "198.51.100.0/24"), ("next_hop", "192.0.2.21")],
                )],
            ),
        );
        assert_eq!(f.waiting(), 1);
        f.learn_found(
            0,
            &finished(
                "192.0.2.1",
                true,
                &[row(
                    "ap",
                    &[("ap_name", "ap-hall"), ("ap_ip", "192.0.2.21")],
                )],
            ),
        );
        assert_eq!(f.next_device(), None);
        assert_eq!(
            f.not_followed,
            vec![(
                "192.0.2.21".into(),
                "an access point is not a kind this run logs into".into()
            )]
        );
    }

    /// A target the person named, an address that answered a sweep and a
    /// neighbour a device named are told apart, whatever their hop.
    #[test]
    fn a_sweep_answer_is_not_a_named_target() {
        let mut f = Frontier::new(&["10.20.0.1".into()], limits(3, 10, None));
        f.add_scanned(&["10.20.0.1".into(), "10.20.0.50".into()]);
        f.learn(0, &[], &["10.0.0.60".into()]);
        assert_eq!(f.origin_of("10.20.0.1"), Origin::Named);
        assert_eq!(f.origin_of("10.20.0.50"), Origin::Swept);
        assert_eq!(f.origin_of("10.0.0.60"), Origin::Followed);
        assert_eq!(f.next_device(), Some(("10.20.0.1".into(), 0)));
        assert_eq!(f.next_device(), Some(("10.20.0.50".into(), 0)));
    }
    /// A run that follows no neighbours still hears what its devices know:
    /// a sweep's answer one of them owns or describes is not dialled, and
    /// nothing a device names is queued or listed.
    #[test]
    fn a_run_that_does_not_follow_still_judges_a_sweep_by_what_is_known() {
        let mut f = Frontier::new(&["10.20.0.1".into()], limits(0, 50, None));
        f.next_device();
        f.learn_known(&finished(
            "10.20.0.1",
            true,
            &[
                row("ip_address", &[("ip", "10.20.0.1"), ("prefixlen", "24")]),
                row("ip_address", &[("ip", "10.20.0.129"), ("prefixlen", "25")]),
                row("ap", &[("ap_name", "ap-hall"), ("ap_ip", "10.20.0.21")]),
                row(
                    "neighbor",
                    &[("rem_sysname", "sw-2"), ("rem_mgmt_ip", "10.20.0.7")],
                ),
            ],
        ));
        assert!(f.not_followed.is_empty(), "{:?}", f.not_followed);
        assert_eq!(
            f.add_scanned(&[
                "10.20.0.129".into(),
                "10.20.0.21".into(),
                "10.20.0.7".into()
            ]),
            1
        );
        assert_eq!(f.next_device(), Some(("10.20.0.7".into(), 0)));
        assert_eq!(f.next_device(), None);
        assert!(!f.known_to_be_logged_into("10.20.0.21"));
        assert!(!f.known_to_be_logged_into("10.20.0.7"), "nothing says");
    }

    /// A sweep's answer is known to be a device the run logs in to when a
    /// collected device describes it as a kind ticked, or names it as its
    /// neighbour or a route's next hop with nothing describing it as
    /// another kind; a device list's guess at an operating system does not
    /// outweigh a route through it.
    #[test]
    fn a_sweep_answer_a_device_names_or_describes_is_known_for_what_it_is() {
        let mut f = Frontier::new(&["10.20.0.1".into()], limits(3, 50, None));
        f.next_device();
        f.add_scanned(&[
            "10.20.0.7".into(),
            "10.20.0.8".into(),
            "10.20.0.9".into(),
            "10.20.0.2".into(),
            "10.20.0.50".into(),
        ]);
        f.learn_found(
            0,
            &finished(
                "10.20.0.1",
                true,
                &[
                    row(
                        "neighbor",
                        &[("rem_sysname", "sw-7"), ("rem_mgmt_ip", "10.20.0.7")],
                    ),
                    row(
                        "neighbor",
                        &[
                            ("rem_sysname", "phone-8"),
                            ("rem_mgmt_ip", "10.20.0.8"),
                            ("rem_caps", "Telephone"),
                        ],
                    ),
                    row("arp", &[("ip", "10.20.0.9"), ("mac", "02:5e:00:00:00:09")]),
                    row("arp", &[("ip", "10.20.0.2"), ("mac", "02:5e:00:00:00:02")]),
                    row(
                        "endpoint_profile",
                        &[("mac", "02:5e:00:00:00:09"), ("capabilities", "Switch")],
                    ),
                    row(
                        "endpoint_profile",
                        &[("mac", "02:5e:00:00:00:02"), ("capabilities", "Computer")],
                    ),
                    row(
                        "route",
                        &[("prefix", "198.51.100.0/24"), ("next_hop", "10.20.0.2")],
                    ),
                ],
            ),
        );
        for (host, known) in [
            ("10.20.0.7", true),
            ("10.20.0.8", false),
            ("10.20.0.9", true),
            ("10.20.0.2", true),
            ("10.20.0.50", false),
        ] {
            assert_eq!(f.known_to_be_logged_into(host), known, "{host}");
        }
    }
    /// A ticked subnet's scan that finds the login port open on a public
    /// address does not have it dialled, so no login is offered there, and
    /// the not-visited list says why. The same address named as a target,
    /// or answering in a range typed among the targets, is collected; a
    /// private answer, and this machine's own loopback, are queued as before.
    #[test]
    fn a_public_address_that_answered_a_ticked_subnets_scan_is_not_dialled() {
        let mut f = Frontier::new(
            &["10.1.1.1".into(), "203.0.113.9".into()],
            limits(3, 50, Some("203.0.113.0/24")),
        );
        assert_eq!(
            f.add_scanned(&[
                "10.1.1.40".into(),
                "127.0.0.9".into(),
                "203.0.113.9".into(),
                "203.0.113.20".into(),
                "203.0.113.21".into(),
            ]),
            2,
            "{:?}",
            f.not_followed
        );
        assert_eq!(
            f.not_followed,
            vec![
                ("203.0.113.20".to_string(), SCANNED_PUBLIC.to_string()),
                ("203.0.113.21".to_string(), SCANNED_PUBLIC.to_string()),
            ]
        );
        assert!(SCANNED_PUBLIC.contains("outside the private ranges"));
        // A second scan finding it again lists it once.
        assert_eq!(f.add_scanned(&["203.0.113.20".into()]), 0);
        assert_eq!(f.not_followed.len(), 2);
        // A range typed among the targets names what answers in it.
        assert_eq!(f.add_range_answers(&["203.0.113.20".into()]), 1);
        let mut dialled = Vec::new();
        while let Some((host, _)) = f.next_device() {
            dialled.push(host);
        }
        assert_eq!(
            dialled,
            [
                "10.1.1.1",
                "203.0.113.9",
                "10.1.1.40",
                "127.0.0.9",
                "203.0.113.20"
            ]
        );
        assert_eq!(
            f.not_followed,
            vec![("203.0.113.21".to_string(), SCANNED_PUBLIC.to_string())]
        );
        // A collected device that names it as its neighbour, inside a
        // public range the subnet limit lists, has it followed as any such
        // neighbour is; one outside every listed range is listed for that.
        f.add_scanned(&["198.51.100.7".into()]);
        f.learn(0, &[], &["203.0.113.21".into(), "198.51.100.7".into()]);
        assert_eq!(f.next_device(), Some(("203.0.113.21".into(), 1)));
        assert_eq!(f.origin_of("203.0.113.21"), Origin::Followed);
        assert_eq!(
            f.not_followed,
            vec![(
                "198.51.100.7".to_string(),
                "outside 203.0.113.0/24".to_string()
            )]
        );
    }

    /// A range named among the targets is named: an answer in it that a
    /// neighbour had named and the subnet limit had set aside is collected,
    /// where a ticked subnet's scan leaves it set aside. An access point
    /// the controller describes is left alone by both.
    #[test]
    fn a_named_range_s_answer_the_subnet_limit_set_aside_is_collected() {
        let mut f = Frontier::new(&["10.1.1.1".into()], limits(3, 50, Some("192.0.2.0/24")));
        f.next_device();
        f.learn_found(
            0,
            &finished(
                "10.1.1.1",
                true,
                &[
                    row(
                        "neighbor",
                        &[("rem_sysname", "dist-1"), ("rem_mgmt_ip", "10.1.1.11")],
                    ),
                    row(
                        "neighbor",
                        &[("rem_sysname", "dist-2"), ("rem_mgmt_ip", "10.1.1.12")],
                    ),
                    row("ap", &[("ap_name", "ap-hall"), ("ap_ip", "10.1.1.21")]),
                ],
            ),
        );
        assert_eq!(f.next_device(), None);
        assert_eq!(f.not_followed.len(), 2);
        assert_eq!(f.add_scanned(&["10.1.1.11".into()]), 0);
        assert_eq!(
            f.add_range_answers(&["10.1.1.11".into(), "10.1.1.21".into(), "10.1.1.1".into()]),
            1
        );
        assert_eq!(f.next_device(), Some(("10.1.1.11".into(), 0)));
        assert_eq!(f.origin_of("10.1.1.11"), Origin::Swept);
        assert_eq!(f.next_device(), None);
        let listed: Vec<&str> = f.not_followed.iter().map(|(a, _)| a.as_str()).collect();
        assert_eq!(listed, ["10.1.1.12", "10.1.1.21"]);
    }
}
