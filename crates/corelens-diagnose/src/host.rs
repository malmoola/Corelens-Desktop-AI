//! Which switch port a host is plugged into, by what the devices of a run
//! answered: the MAC address a router's ARP table has for the host, and the
//! port a switch learned that address on.
//!
//! A switch learns a host's address on every port that leads to it, so the
//! port that counts is one no switch is behind. A port with a switch behind
//! it says only which way the host is, whatever mode the port is in: what
//! is heard on it says what it is ([`crate::neighbour`]). Nothing is
//! concluded from a guess: an address answered for by two MACs, or learned
//! on ports of two switches that both look like the host's own, is not
//! placed. An address a device holds itself is no host's.

use std::collections::BTreeMap;

use crate::analyses::{
    bundle_of, cable_end, canon_port, get, is_trunk, named_among, port_row, rows, DeviceTables,
};
use crate::model::{Cite, Sources, TopoLink};
use crate::neighbour::{kind, Kind};
use crate::report::{answers, when};
use crate::rules::source_of;

/// What a run read: its tables, the answers that filled them, and the
/// links drawn between its devices.
#[derive(Clone, Copy)]
pub struct Read<'a> {
    pub tables: &'a BTreeMap<String, DeviceTables>,
    pub sources: &'a BTreeMap<String, Sources>,
    pub links: &'a [TopoLink],
}

impl Read<'_> {
    /// The answer that gave row `row` of a device's table.
    fn cite(&self, device: &str, table: &str, row: usize) -> Option<Cite> {
        source_of(self.sources.get(device)?, table, row).map(|s| Cite {
            device: device.to_string(),
            table: table.to_string(),
            command: s.command.clone(),
            at_ms: s.asked_ms,
            ..Default::default()
        })
    }

    /// Whether the device's MAC address table was read.
    fn learned(&self, device: &str) -> bool {
        self.tables
            .get(device)
            .is_some_and(|t| !rows(t, "mac_table").is_empty())
    }
}

/// A switch port, as the switch's own tables name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct At {
    pub device: String,
    pub port: String,
    pub vlan: Option<u16>,
    pub mac: String,
    /// The answers that say so: whose ARP table gives the address this MAC,
    /// and the switch's own.
    pub cites: Vec<Cite>,
}

/// What a port that is not the host's own leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Beyond {
    /// A switch, by its name.
    Switch(String),
    /// A router: the address is its own, or beyond it.
    Router(String),
    /// Something that is no switch, on a trunk: a hypervisor, an access
    /// point.
    Through(String),
    /// Something that does not say what it is.
    Unsaid(String),
    /// A trunk on which nothing is heard.
    Unheard,
}

impl Beyond {
    /// What it is called, where it is.
    pub fn name(&self) -> Option<&str> {
        match self {
            Beyond::Switch(n) | Beyond::Router(n) | Beyond::Through(n) | Beyond::Unsaid(n) => {
                Some(n)
            }
            Beyond::Unheard => None,
        }
    }
}

/// Where a host is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Plugged into this port.
    Plugged(At),
    /// Behind this port, which leads on to something that was not read, or
    /// did not say.
    Behind(At, Beyond),
    /// More than one MAC address answers for it: each, with an answer that
    /// says so.
    Several(Vec<(String, Vec<Cite>)>),
    /// No table read says.
    Unknown,
}

fn hex(mac: &str) -> Option<String> {
    let d: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase();
    (d.len() == 12 && d != "000000000000" && d != "ffffffffffff").then_some(d)
}

/// Whether a device read is a switch, by the tables only a switch fills.
fn is_switch(t: &DeviceTables) -> bool {
    ["vlans", "mac_table", "stp_root", "switchport"]
        .iter()
        .any(|table| !rows(t, table).is_empty())
}

/// What is on the far side of a port, by a neighbour table or a link; none
/// where it is the host's own.
fn beyond(read: &Read<'_>, device: &str, port: &str) -> Option<Beyond> {
    let t = read.tables.get(device)?;
    let want = cable_end(device, port);
    // The port itself, or the port-channel it is a member of.
    let same = |p: &str| {
        !p.trim().is_empty()
            && (cable_end(device, p) == want
                || bundle_of(t, p).is_some_and(|b| cable_end(device, b) == want))
    };
    let mut drawn: Vec<&str> = Vec::new();
    for l in read.links {
        for (d, p, far) in [(&l.a, &l.a_port, &l.b), (&l.b, &l.b_port, &l.a)] {
            if d.eq_ignore_ascii_case(device) && same(p) {
                drawn.push(far);
            }
        }
    }
    let heard: Vec<&BTreeMap<String, String>> = rows(t, "neighbors")
        .iter()
        .filter(|n| same(get(n, "local_port")))
        .collect();
    // A device of the run says itself what it is.
    let known: Vec<String> = drawn
        .iter()
        .copied()
        .chain(heard.iter().map(|n| get(n, "remote")))
        .filter_map(|name| named_among(read.tables, name))
        .collect();
    if let Some(d) = known.iter().find(|d| is_switch(&read.tables[*d])) {
        return Some(Beyond::Switch(d.clone()));
    }
    if let Some(d) = known.first() {
        return Some(Beyond::Router(d.clone()));
    }
    let of = |k: Kind| {
        heard.iter().find(|n| kind(n) == k).map(|n| {
            match get(n, "remote").trim() {
                "" => "a neighbour that gives no name",
                name => name,
            }
            .to_string()
        })
    };
    if let Some(n) = of(Kind::Switch) {
        return Some(Beyond::Switch(n));
    }
    if let Some(n) = of(Kind::Router) {
        return Some(Beyond::Router(n));
    }
    let mode = port_row(t, "switchport", "port", port);
    let trunk = mode.is_some_and(is_trunk);
    // A phone or an access point passes the host's frames to the port, and
    // the port is the host's all the same.
    if let Some(n) = of(Kind::Other) {
        return trunk.then_some(Beyond::Through(n));
    }
    if let Some(far) = drawn.first() {
        return Some(Beyond::Unsaid(far.to_string()));
    }
    match of(Kind::Unsaid) {
        // A switch says it bridges: what says nothing on a port for a host
        // is one.
        Some(_) if mode.is_some() && !trunk => None,
        Some(n) => Some(Beyond::Unsaid(n)),
        None => trunk.then_some(Beyond::Unheard),
    }
}

/// The MAC addresses that answer for `ip` in the ARP tables, each with the
/// first answer that says so.
fn answering(read: &Read<'_>, ip: &str) -> Vec<(String, Vec<Cite>)> {
    let mut out: Vec<(String, Vec<Cite>)> = Vec::new();
    for (device, t) in read.tables {
        for (i, r) in rows(t, "arp").iter().enumerate() {
            if get(r, "ip").trim() != ip.trim() {
                continue;
            }
            let Some(mac) = hex(get(r, "mac")) else {
                continue;
            };
            if !out.iter().any(|(m, _)| hex(m).as_ref() == Some(&mac)) {
                let cites = read.cite(device, "arp", i).into_iter().collect();
                out.push((get(r, "mac").trim().to_string(), cites));
            }
        }
    }
    out
}

/// The MAC address that answers for `ip`, where every ARP table that has it
/// says the same one, with an answer that says so.
fn mac_of(read: &Read<'_>, ip: &str) -> Option<(String, Vec<Cite>)> {
    let mut macs = answering(read, ip);
    (macs.len() == 1).then(|| macs.remove(0))
}

/// Where the host at `ip` is, by the ARP and MAC address tables read.
pub fn place(read: &Read<'_>, ip: &str) -> Place {
    let macs = answering(read, ip);
    match macs.as_slice() {
        [] => Place::Unknown,
        [(mac, cites)] => place_mac(read, mac, cites),
        _ => Place::Several(macs),
    }
}

/// Where the host with this MAC address is, by the MAC address tables read.
/// `arp`: the answers that say the address is the host's.
pub fn place_mac(read: &Read<'_>, mac: &str, arp: &[Cite]) -> Place {
    let Some(mac) = hex(mac) else {
        return Place::Unknown;
    };
    let mut plugged: Vec<At> = Vec::new();
    let mut behind: Vec<(At, Beyond)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (device, t) in read.tables {
        for (i, r) in rows(t, "mac_table").iter().enumerate() {
            let port = get(r, "port").trim();
            // The switch's own (`CPU`, `sup-eth1(R)`, a tunnel) is no port
            // its interfaces list.
            if hex(get(r, "mac")).as_deref() != Some(mac.as_str())
                || !rows(t, "interfaces")
                    .iter()
                    .any(|i| cable_end(device, get(i, "port")) == cable_end(device, port))
                || canon_port(port).starts_with("vlan")
                || !seen.insert(cable_end(device, port))
            {
                continue;
            }
            let at = At {
                device: device.clone(),
                port: port.to_string(),
                vlan: get(r, "vlan").trim().parse().ok(),
                mac: get(r, "mac").to_string(),
                cites: arp
                    .iter()
                    .cloned()
                    .chain(read.cite(device, "mac_table", i))
                    .collect(),
            };
            match beyond(read, device, port) {
                None => plugged.push(at),
                Some(far) => behind.push((at, far)),
            }
        }
    }
    match plugged.len() {
        1 => Place::Plugged(plugged.remove(0)),
        0 => behind
            .into_iter()
            // The one that leads to a switch not read here is the last of
            // the way that is known.
            .find(|(_, far)| match far {
                Beyond::Switch(f) => named_among(read.tables, f).is_none_or(|d| !read.learned(&d)),
                _ => true,
            })
            .map_or(Place::Unknown, |(at, far)| Place::Behind(at, far)),
        _ => Place::Unknown,
    }
}

/// A device whose own address one is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub device: String,
    /// The interface it is on, as the device writes it.
    pub interface: String,
    pub cites: Vec<Cite>,
}

/// The device read that holds `ip` itself: on an interface, or as the
/// active router of a virtual gateway address.
pub fn holder(read: &Read<'_>, ip: &str) -> Option<Holder> {
    let ip = ip.trim();
    let has = |r: &BTreeMap<String, String>, field: &str| {
        get(r, field)
            .split(',')
            .any(|a| a.split('/').next().unwrap_or("").trim() == ip)
    };
    let serving = |r: &BTreeMap<String, String>| {
        matches!(
            get(r, "state").trim().to_ascii_lowercase().as_str(),
            "active" | "master"
        )
    };
    for (table, address, name) in [
        ("ip_interfaces", "ip", "interface"),
        ("interfaces", "ip", "port"),
        ("fhrp", "vip", "interface"),
    ] {
        for (device, t) in read.tables {
            for (i, r) in rows(t, table).iter().enumerate() {
                if has(r, address) && (table != "fhrp" || serving(r)) {
                    return Some(Holder {
                        device: device.clone(),
                        interface: get(r, name).trim().to_string(),
                        cites: read.cite(device, table, i).into_iter().collect(),
                    });
                }
            }
        }
    }
    None
}

/// What an earlier diagnosis read of a host, for a run that may read it
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Earlier {
    /// When that run was started.
    pub started_ms: i64,
    /// The one MAC address that answered for the host then.
    pub mac: Option<(String, Vec<Cite>)>,
    pub place: Place,
}

impl Earlier {
    pub fn of(read: &Read<'_>, started_ms: i64, ip: &str) -> Earlier {
        Earlier {
            started_ms,
            mac: mac_of(read, ip),
            place: place(read, ip),
        }
    }

    fn when(&self) -> String {
        when(self.started_ms)
    }
}

/// An end of a path that is a host's address, which the switches the run
/// asks place, or place again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostEnd {
    pub address: String,
    /// The end the packet comes from; the one it goes to otherwise.
    pub source: bool,
    /// What the last diagnosis of the project read of it. Where that placed
    /// it on a port, the path begins, or ends, there.
    pub earlier: Option<Earlier>,
}

/// `said`, with what it was read from.
fn read_in(said: &str, cites: &[Cite]) -> String {
    if cites.is_empty() {
        said.to_string()
    } else {
        format!("{said} Read from {}.", answers(cites))
    }
}

/// The host said to be on a switch port, and what says so. `then`: as an
/// earlier diagnosis has it.
fn plugged_said(address: &str, at: &At, then: Option<&Earlier>) -> String {
    let when = then
        .map(|e| format!(", as the diagnosis of {} read it", e.when()))
        .unwrap_or_default();
    read_in(
        &format!(
            "{address} is plugged into {} {}: the switch learned its MAC address {} there{when}.",
            at.device, at.port, at.mac
        ),
        &at.cites,
    )
}

/// What is not known of where a host is, as a sentence.
fn not_placed(address: &str, place: &Place, then: Option<&Earlier>) -> String {
    let when = then
        .map(|e| format!(" in the diagnosis of {}", e.when()))
        .unwrap_or_default();
    let unknown = format!("Which switch {address} is plugged into is not known");
    match place {
        Place::Behind(at, far) => {
            let far = match far {
                Beyond::Switch(n) => format!("which leads to {n}. That switch was not checked."),
                Beyond::Router(n) => format!("which leads to {n}, and that is no switch: the address is its own, or beyond it. What is past {} was not checked.", at.device),
                Beyond::Through(n) => format!("a trunk to {n}. What is behind that was not checked."),
                Beyond::Unsaid(n) => format!("which leads to {n}. Whether that is a switch is not known, and it was not checked."),
                Beyond::Unheard => "a trunk on which it hears no neighbour. What is behind it was not checked.".into(),
            };
            read_in(
                &format!(
                    "{unknown}: {} learned its MAC address on {}{when}, {far}",
                    at.device, at.port
                ),
                &at.cites,
            )
        }
        Place::Several(macs) => {
            let said: Vec<String> = macs
                .iter()
                .map(|(mac, cites)| match answers(cites) {
                    a if a.is_empty() => mac.clone(),
                    a => format!("{mac} ({a})"),
                })
                .collect();
            format!(
                "{unknown}: more than one MAC address answers for it{when}, {}. That switch was not checked.",
                said.join(" and ")
            )
        }
        _ => format!(
            "{unknown}: no MAC address table that was read places it. That switch was not checked."
        ),
    }
}

/// Puts each host on the switch port the run's own tables have it on, at
/// the end of the paths it belongs to. What is still not known goes to
/// `open_ends`; what is, is returned as sentences. A port only an earlier
/// diagnosis had it on stands where this run did not read that switch's
/// MAC address table, and is said to be of then.
pub fn settle(plan: &mut crate::PathPlan, read: &Read<'_>) -> Vec<String> {
    let mut said = Vec::new();
    for h in std::mem::take(&mut plan.hosts) {
        let address = h.address.as_str();
        // The step each path begins, or ends, with.
        let mut ends: Vec<&mut crate::path::Step> = std::iter::once(&mut plan.chain)
            .chain(&mut plan.others)
            .filter_map(|c| {
                if h.source {
                    c.first_mut()
                } else {
                    c.last_mut()
                }
            })
            .collect();
        let was = h.earlier.as_ref().and_then(|e| match &e.place {
            Place::Plugged(at) => Some((e, at)),
            _ => None,
        });
        if let Some(own) = holder(read, address) {
            let line = read_in(
                &format!(
                    "{address} is {}'s own address, on {}.",
                    own.device, own.interface
                ),
                &own.cites,
            );
            if ends.iter().any(|s| s.device == own.device) {
                said.push(line);
            } else {
                plan.open_ends.push(format!(
                    "{line} That device is not an end of the path as it was followed, so the way between was not checked."
                ));
            }
            continue;
        }
        // This run's ARP tables first. An address none of them has may
        // still be found by the MAC address that answered for it before;
        // one that two answer for may not.
        let mut by_then = None;
        let now = match place(read, address) {
            Place::Unknown if answering(read, address).is_empty() => {
                match h.earlier.as_ref().and_then(|e| Some((e, e.mac.as_ref()?))) {
                    Some((e, (mac, cites))) => {
                        by_then = Some(e);
                        place_mac(read, mac, cites)
                    }
                    None => Place::Unknown,
                }
            }
            p => p,
        };
        if let Place::Plugged(at) = &now {
            let mut line = plugged_said(address, at, None);
            let moved = was
                .filter(|(_, w)| cable_end(&w.device, &w.port) != cable_end(&at.device, &at.port));
            if let Some((e, w)) = moved {
                line = format!(
                    "{line} The diagnosis of {} had it on {} {}.",
                    e.when(),
                    w.device,
                    w.port
                );
            }
            let mut on_path = false;
            for step in ends.iter_mut().filter(|s| s.device == at.device) {
                on_path = true;
                let (port, vlan) = if h.source {
                    (&mut step.in_port, &mut step.in_vlan)
                } else {
                    (&mut step.out_port, &mut step.out_vlan)
                };
                if port.is_empty() {
                    port.clone_from(&at.port);
                    *vlan = vlan.or(at.vlan);
                } else if moved.is_some_and(|(_, w)| w.port == *port) {
                    port.clone_from(&at.port);
                    *vlan = at.vlan;
                }
            }
            if !on_path {
                plan.open_ends.push(format!(
                    "{line} That switch is not an end of the path as it was followed, so the way between was not checked."
                ));
            } else if let Some(e) = by_then {
                plan.open_ends.push(format!(
                    "{line} That this MAC address is {address}'s was read in the diagnosis of {}: no ARP table read now has the address, so it may be another host's.",
                    e.when()
                ));
            } else {
                said.push(line);
            }
            continue;
        }
        let several = matches!(now, Place::Several(_));
        match (&h.earlier, was) {
            // Nothing read now says otherwise.
            (_, Some((e, at))) if !several && !read.learned(&at.device) => {
                said.push(plugged_said(address, at, Some(e)));
            }
            (_, Some((e, at))) => {
                let mut line = format!(
                    "The diagnosis of {} had {address} on {} {}, where the path was followed {}.",
                    e.when(),
                    at.device,
                    at.port,
                    if h.source { "from" } else { "to" }
                );
                if !several {
                    line.push_str(&format!(
                        " {}'s MAC address table, read again, does not have it there now.",
                        at.device
                    ));
                }
                if now != Place::Unknown {
                    line = format!("{line} {}", not_placed(address, &now, None));
                }
                plan.open_ends.push(line);
            }
            (Some(e), None) if now == Place::Unknown && e.place != Place::Unknown => {
                plan.open_ends.push(not_placed(address, &e.place, Some(e)));
            }
            _ => plan.open_ends.push(not_placed(address, &now, None)),
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(fields: &[(&str, &str)]) -> BTreeMap<String, String> {
        fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    const PC: &str = "10.30.0.25";

    /// A gateway whose port-channel leads to an access switch, and a host on
    /// that switch, with a phone heard on the host's port.
    fn network() -> BTreeMap<String, DeviceTables> {
        let gateway: DeviceTables = [
            (
                "arp",
                vec![row(&[
                    ("ip", PC),
                    ("mac", "0230.0305.0001"),
                    ("interface", "Vlan30"),
                ])],
            ),
            (
                "mac_table",
                vec![row(&[
                    ("mac", "0230.0305.0001"),
                    ("vlan", "30"),
                    ("port", "Po13"),
                ])],
            ),
            (
                "interfaces",
                vec![row(&[("port", "Po13")]), row(&[("port", "Twe1/0/5")])],
            ),
            (
                "switchport",
                vec![row(&[("port", "Po13"), ("mode", "trunk")])],
            ),
            (
                "bundles",
                vec![row(&[("bundle", "Po13"), ("members", "Twe1/0/5")])],
            ),
            (
                "neighbors",
                vec![row(&[
                    ("local_port", "TwentyFiveGigE1/0/5"),
                    ("remote", "ACC-3.example.net"),
                    ("remote_port", "Te1/1/1"),
                ])],
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let access: DeviceTables = [
            (
                "mac_table",
                vec![
                    row(&[
                        ("mac", "0230.0305.0001"),
                        ("vlan", "30"),
                        ("port", "Gi1/0/5"),
                    ]),
                    row(&[("mac", "0200.0c23.0040"), ("vlan", "99"), ("port", "CPU")]),
                ],
            ),
            ("interfaces", vec![row(&[("port", "Gi1/0/5")])]),
            (
                "switchport",
                vec![row(&[("port", "Gi1/0/5"), ("mode", "static access")])],
            ),
            (
                "neighbors",
                vec![row(&[
                    ("local_port", "GigabitEthernet1/0/5"),
                    ("remote", "SEP0200AABBCC01"),
                    ("remote_port", "Port 1"),
                ])],
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        [
            ("DIST-1".to_string(), gateway),
            ("ACC-3".to_string(), access),
        ]
        .into()
    }

    /// Each table of `n` answered by a command of its own name.
    fn sources(n: &BTreeMap<String, DeviceTables>) -> BTreeMap<String, Sources> {
        n.iter()
            .map(|(d, t)| {
                let of = |(table, rows): (&String, &Vec<BTreeMap<String, String>>)| {
                    let one = crate::rules::Source {
                        command: format!("show {table}"),
                        asked_ms: 60_000,
                        rows: 0..rows.len(),
                    };
                    (table.clone(), vec![one])
                };
                (d.clone(), t.iter().map(of).collect())
            })
            .collect()
    }

    fn placed(n: &BTreeMap<String, DeviceTables>, links: &[TopoLink], ip: &str) -> Place {
        place(
            &Read {
                tables: n,
                sources: &sources(n),
                links,
            },
            ip,
        )
    }

    /// A path of one step, settled by what `n` read: the step, what is said
    /// and what is left open.
    fn settled(
        n: &BTreeMap<String, DeviceTables>,
        step: (&str, &str),
        earlier: Option<Earlier>,
    ) -> (crate::path::Step, Vec<String>, Vec<String>) {
        let mut plan = crate::PathPlan {
            chain: vec![crate::path::Step {
                device: step.0.into(),
                in_port: step.1.into(),
                ..Default::default()
            }],
            hosts: vec![HostEnd {
                address: PC.into(),
                source: true,
                earlier,
            }],
            ..Default::default()
        };
        let said = settle(
            &mut plan,
            &Read {
                tables: n,
                sources: &sources(n),
                links: &[],
            },
        );
        (plan.chain.remove(0), said, plan.open_ends)
    }

    /// What a diagnosis of `n` ten days in had read of the host.
    fn before(n: &BTreeMap<String, DeviceTables>) -> Option<Earlier> {
        let s = sources(n);
        let read = Read {
            tables: n,
            sources: &s,
            links: &[],
        };
        Some(Earlier::of(&read, 864_000_000, PC))
    }

    fn rows_mut<'n>(
        n: &'n mut BTreeMap<String, DeviceTables>,
        device: &str,
        table: &str,
    ) -> &'n mut Vec<BTreeMap<String, String>> {
        n.entry(device.into())
            .or_default()
            .entry(table.into())
            .or_default()
    }

    #[test]
    fn a_host_is_on_the_port_no_switch_is_behind() {
        let Place::Plugged(at) = placed(&network(), &[], PC) else {
            panic!("{:?}", placed(&network(), &[], PC));
        };
        assert_eq!(
            (at.device.as_str(), at.port.as_str(), at.vlan),
            ("ACC-3", "Gi1/0/5", Some(30))
        );
        // Whose ARP table tied the address to the MAC, and who learned it.
        assert_eq!(
            answers(&at.cites),
            "DIST-1 `show arp` at 1970-01-01 00:01:00 UTC; ACC-3 `show mac_table` at 1970-01-01 00:01:00 UTC"
        );
    }

    /// Without the access switch the gateway's own port is only the way
    /// there: it is never said to be the host's.
    #[test]
    fn a_port_that_leads_to_a_switch_is_only_the_way_to_the_host() {
        let mut n = network();
        n.remove("ACC-3");
        let Place::Behind(at, far) = placed(&n, &[], PC) else {
            panic!("{:?}", placed(&n, &[], PC));
        };
        assert_eq!(
            (at.device.as_str(), at.port.as_str(), far.name()),
            ("DIST-1", "Po13", Some("ACC-3.example.net"))
        );
        // On a trunk nobody is heard on, what is behind it is not known: a
        // server as well as a switch.
        n.get_mut("DIST-1").unwrap().remove("neighbors");
        let p = placed(&n, &[], PC);
        assert!(matches!(p, Place::Behind(_, Beyond::Unheard)));
        let said = not_placed(PC, &p, None);
        assert!(
            said.contains("a trunk on which it hears no neighbour") && !said.contains("switch was"),
            "{said}"
        );
        // And so is a port the diagram links to a device.
        n.get_mut("DIST-1").unwrap().remove("switchport");
        let link = TopoLink {
            a: "ACC-3".into(),
            a_port: "Te1/1/1".into(),
            b: "DIST-1".into(),
            b_port: "Twe1/0/5".into(),
        };
        assert!(
            matches!(placed(&n, std::slice::from_ref(&link), PC), Place::Behind(_, f) if f.name() == Some("ACC-3"))
        );
    }

    /// The host's access port with something else heard on it. A small
    /// switch, whatever the port's mode, is what the host is behind; a phone
    /// passes its frames on, whether the platform says the port's mode or
    /// not; a neighbour that does not say what it is, where nothing else
    /// tells, is not taken for either.
    #[test]
    fn what_is_heard_on_the_port_says_whether_it_is_the_hosts() {
        let hearing = |mode: bool, remote: &str, platform: &str, caps: &str| {
            let mut n = network();
            let port = &mut rows_mut(&mut n, "ACC-3", "neighbors")[0];
            for (k, v) in [
                ("remote", remote),
                ("platform", platform),
                ("capabilities", caps),
            ] {
                port.insert(k.into(), v.into());
            }
            if !mode {
                n.get_mut("ACC-3").unwrap().remove("switchport");
            }
            placed(&n, &[], PC)
        };
        assert!(matches!(
            hearing(true, "SW-MINI", "cisco WS-C2960C-8TC-L", "Switch IGMP"),
            Place::Behind(at, Beyond::Switch(n)) if n == "SW-MINI" && at.port == "Gi1/0/5"
        ));
        for mode in [true, false] {
            assert!(matches!(
                hearing(mode, "SEP0200AABBCC01", "", ""),
                Place::Plugged(_)
            ));
            assert!(matches!(
                hearing(mode, "R-9", "cisco ISR4331/K9", "Router IGMP"),
                Place::Behind(_, Beyond::Router(_))
            ));
        }
        assert!(matches!(
            hearing(true, "room-12", "", ""),
            Place::Plugged(_)
        ));
        let p = hearing(false, "room-12", "", "");
        assert!(matches!(&p, Place::Behind(_, Beyond::Unsaid(n)) if n == "room-12"));
        assert!(
            not_placed(PC, &p, None).contains("Whether that is a switch is not known"),
            "{}",
            not_placed(PC, &p, None)
        );
    }

    #[test]
    fn nothing_is_said_of_a_host_the_tables_do_not_place() {
        assert_eq!(placed(&network(), &[], "10.30.0.26"), Place::Unknown);
        // Two devices answer for the address.
        let mut n = network();
        rows_mut(&mut n, "ACC-3", "arp").push(row(&[("ip", PC), ("mac", "0230.0309.0001")]));
        assert!(matches!(placed(&n, &[], PC), Place::Several(m) if m.len() == 2));
        // No MAC address table was read.
        let mut n = network();
        for t in n.values_mut() {
            t.remove("mac_table");
        }
        assert_eq!(placed(&n, &[], PC), Place::Unknown);
        // Two switches with it on a port of a host's.
        let mut n = network();
        let other = n["ACC-3"].clone();
        n.insert("ACC-4".into(), other);
        assert_eq!(placed(&n, &[], PC), Place::Unknown);
    }

    /// The port is said with what it was read from, and one only an earlier
    /// diagnosis read is said to be of then.
    #[test]
    fn a_host_s_port_is_said_with_what_says_it() {
        let (step, said, open) = settled(&network(), ("ACC-3", ""), None);
        assert_eq!(step.in_port, "Gi1/0/5");
        assert!(open.is_empty(), "{open:?}");
        assert_eq!(said, ["10.30.0.25 is plugged into ACC-3 Gi1/0/5: the switch learned its MAC address 0230.0305.0001 there. Read from DIST-1 `show arp` at 1970-01-01 00:01:00 UTC; ACC-3 `show mac_table` at 1970-01-01 00:01:00 UTC."]);
        // The quick checks read neither table.
        let mut quick = network();
        for t in quick.values_mut() {
            t.remove("arp");
            t.remove("mac_table");
        }
        let (_, said, open) = settled(&quick, ("ACC-3", "Gi1/0/5"), before(&network()));
        assert!(open.is_empty(), "{open:?}");
        assert!(
            said[0].contains("as the diagnosis of 1970-01-11 00:00 UTC read it. Read from DIST-1"),
            "{said:?}"
        );
    }

    /// The MAC address another host has now, or one an earlier diagnosis
    /// had for the address, says nothing sure of where the host is.
    #[test]
    fn an_earlier_mac_address_is_never_passed_off_as_read_now() {
        // Two machines answer for the address now, and one did before.
        let mut n = network();
        rows_mut(&mut n, "ACC-3", "arp").push(row(&[("ip", PC), ("mac", "0230.0309.0001")]));
        let (_, said, open) = settled(&n, ("ACC-3", "Gi1/0/5"), before(&network()));
        assert!(said.is_empty(), "{said:?}");
        assert!(
            open.len() == 1
                && open[0].contains("more than one MAC address answers for it")
                && open[0].contains("0230.0309.0001"),
            "{open:?}"
        );
        // No ARP table has it now: its MAC address of then is still on the
        // port, and the path is not said to be known for it.
        let mut n = network();
        n.get_mut("DIST-1").unwrap().remove("arp");
        let (_, said, open) = settled(&n, ("ACC-3", "Gi1/0/5"), before(&network()));
        assert!(said.is_empty(), "{said:?}");
        assert!(
            open.len() == 1
                && open[0].contains("was read in the diagnosis of 1970-01-11 00:00 UTC"),
            "{open:?}"
        );
    }

    /// A run that reads the MAC address tables checks the port an earlier
    /// one had the host on.
    #[test]
    fn a_host_that_moved_since_is_said_to_have() {
        let moved = |port: &str| {
            let mut n = network();
            rows_mut(&mut n, "ACC-3", "interfaces").push(row(&[("port", "Gi1/0/9")]));
            rows_mut(&mut n, "ACC-3", "mac_table")[0].insert("port".into(), port.into());
            n
        };
        // To another port of the switch: the path begins there.
        let (step, said, open) =
            settled(&moved("Gi1/0/9"), ("ACC-3", "Gi1/0/5"), before(&network()));
        assert_eq!(step.in_port, "Gi1/0/9");
        assert!(open.is_empty(), "{open:?}");
        assert!(
            said[0].contains("plugged into ACC-3 Gi1/0/9")
                && said[0].contains("had it on ACC-3 Gi1/0/5"),
            "{said:?}"
        );
        // To another switch: the way from there was not checked.
        let mut n = network();
        let there = n.remove("ACC-3").unwrap();
        n.insert("ACC-4".into(), there);
        let (_, said, open) = settled(&n, ("ACC-3", "Gi1/0/5"), before(&network()));
        assert!(said.is_empty(), "{said:?}");
        assert!(
            open[0].contains("plugged into ACC-4 Gi1/0/5")
                && open[0].contains("had it on ACC-3 Gi1/0/5")
                && open[0].contains("the way between was not checked"),
            "{open:?}"
        );
        // Nowhere: the switch no longer has it.
        let mut n = network();
        rows_mut(&mut n, "ACC-3", "mac_table").remove(0);
        let (_, said, open) = settled(&n, ("ACC-3", "Gi1/0/5"), before(&network()));
        assert!(said.is_empty(), "{said:?}");
        assert!(
            open[0].contains("read again, does not have it there now"),
            "{open:?}"
        );
    }

    /// A router's own address is on the switch port the router is on, by
    /// the tables, and is the router's.
    #[test]
    fn an_address_a_device_holds_is_no_hosts() {
        let mut n = network();
        rows_mut(&mut n, "R-1", "ip_interfaces").push(row(&[
            ("interface", "GigabitEthernet0/1"),
            ("ip", "192.0.2.1,10.30.0.25/24"),
        ]));
        let (step, said, open) = settled(&n, ("R-1", ""), None);
        assert_eq!((step.in_port.as_str(), open.len()), ("", 0), "{open:?}");
        assert!(
            said[0].starts_with(
                "10.30.0.25 is R-1's own address, on GigabitEthernet0/1. Read from R-1 "
            ),
            "{said:?}"
        );
        // A virtual gateway's address is the active router's.
        let mut n = network();
        for (d, state) in [("DIST-1", "Standby"), ("DIST-2", "Active")] {
            rows_mut(&mut n, d, "fhrp").push(row(&[
                ("interface", "Vl30"),
                ("vip", PC),
                ("state", state),
            ]));
        }
        let s = sources(&n);
        let read = Read {
            tables: &n,
            sources: &s,
            links: &[],
        };
        assert_eq!(holder(&read, PC).unwrap().device, "DIST-2");
    }
}
