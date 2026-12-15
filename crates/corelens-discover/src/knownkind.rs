//! What a neighbour is, where the device that heard it could not say.
//!
//! A neighbour's class is read off what it advertised: its capabilities,
//! its description, its platform. Some reports carry none of those: a
//! UniFi switch's two replies name a neighbour, its port and its address
//! and nothing of what it is. Such a neighbour is `Unknown`, drawn as a
//! plain box and, since a run logs in to the kinds it was told to, never
//! followed.
//!
//! What it is may still be known from elsewhere in the same run. Three
//! places are looked in, the strongest first:
//!
//! 1. it is a device the crawl reached, or one a controller described in
//!    its access point list: that device's class;
//! 2. another device heard the same box, and its report said what it is;
//! 3. a device that identifies what is on its network saw the neighbour's
//!    MAC, or its address where the neighbour gave no MAC, and classed it.
//!
//! A neighbour is tied to what was said elsewhere by a MAC or an address
//! they share. A name ties it only to a reached device that gave that
//! name as its own, or to another report of the same name that nothing
//! tells apart from it: the rules the crawl already keeps one box by.
//! Nothing here reads a class off the words in a name, and where two
//! devices say different things of one name, nothing is said.

use std::collections::HashMap;

use crate::crawl::CrawledDevice;
use crate::types::{DeviceClass, Neighbor};

/// How a class is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    /// The neighbour is a device the crawl reached or had described.
    IsTheDevice,
    /// Another device heard the same box and its report said.
    HeardBy,
    /// A device that identifies what is on its network listed it.
    ListedBy,
}

/// A class, and who said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Said {
    pub class: DeviceClass,
    /// The device that said it, or, for [`How::IsTheDevice`], the device.
    pub by: String,
    pub how: How,
}

impl Said {
    /// The sentence the debug log gives for it.
    pub(crate) fn describe(&self) -> String {
        let kind = crate::filter::with_article(self.class);
        match self.how {
            How::IsTheDevice => format!("it is {}, {kind}", self.by),
            How::HeardBy => format!("{} heard the same device, {kind}", self.by),
            How::ListedBy => format!("{} lists it as {kind}", self.by),
        }
    }
}

#[derive(Default)]
struct Index {
    by_mac: HashMap<String, Said>,
    by_address: HashMap<String, Said>,
}

impl Index {
    /// The first to say of a MAC or an address is kept.
    fn note<'a>(
        &mut self,
        macs: impl IntoIterator<Item = String>,
        addresses: impl IntoIterator<Item = &'a str>,
        said: &Said,
    ) {
        for mac in macs {
            self.by_mac.entry(mac).or_insert_with(|| said.clone());
        }
        for ip in addresses {
            if crate::crawl::can_name_a_box(ip) {
                self.by_address
                    .entry(ip.to_string())
                    .or_insert_with(|| said.clone());
            }
        }
    }
}

fn label(name: &str) -> String {
    name.trim()
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn macs_of(n: &Neighbor) -> impl Iterator<Item = String> + '_ {
    [n.chassis_id.as_deref(), n.peer_mac.as_deref()]
        .into_iter()
        .flatten()
        .filter_map(crate::arp::normalise_mac)
}

fn addresses_of(n: &Neighbor) -> impl Iterator<Item = &str> {
    n.addresses
        .iter()
        .map(|a| a.ip.as_str())
        .filter(|ip| crate::crawl::can_name_a_box(ip))
}

/// What each box is, as far as the devices read so far have said.
#[derive(Default)]
pub(crate) struct Kinds {
    devices: Index,
    /// Each reached device's class under the first label of its name.
    device_names: HashMap<String, Vec<Said>>,
    heard: Index,
    /// The neighbours whose reports said what they are, under their name.
    heard_names: HashMap<String, Vec<(Neighbor, Said)>>,
    listed: Index,
}

impl Kinds {
    /// Takes in a device the crawl reached or had described: what it is,
    /// what it listed on its network with a class, and what it heard.
    pub(crate) fn note_device(&mut self, d: &CrawledDevice) {
        if d.class != DeviceClass::Unknown {
            let said = Said {
                class: d.class,
                by: d.hostname.clone(),
                how: How::IsTheDevice,
            };
            self.devices.note(
                crate::crawl::own_macs(d),
                crate::crawl::own_addresses(d),
                &said,
            );
            for name in [Some(d.hostname.as_str()), d.dns_name.as_deref()]
                .into_iter()
                .flatten()
                .map(label)
                .filter(|l| !l.is_empty())
            {
                self.device_names
                    .entry(name)
                    .or_default()
                    .push(said.clone());
            }
        }
        for a in &d.attached {
            let Some(class) = a.class.filter(|c| *c != DeviceClass::Unknown) else {
                continue;
            };
            let said = Said {
                class,
                by: d.hostname.clone(),
                how: How::ListedBy,
            };
            // A sighting's MAC is kept as twelve digits already.
            let mac = if a.mac.len() == 12 && a.mac.chars().all(|c| c.is_ascii_hexdigit()) {
                Some(a.mac.to_ascii_lowercase())
            } else {
                crate::arp::normalise_mac(&a.mac)
            };
            self.listed.note(mac, a.address.as_deref(), &said);
        }
        for n in d.neighbors.iter().chain(&d.details.managed) {
            self.note_heard(n, &d.hostname);
        }
    }

    /// Takes in one neighbour report, where it said what the neighbour is.
    pub(crate) fn note_heard(&mut self, n: &Neighbor, by: &str) {
        if n.class == DeviceClass::Unknown {
            return;
        }
        let said = Said {
            class: n.class,
            by: by.to_string(),
            how: How::HeardBy,
        };
        self.heard.note(macs_of(n), addresses_of(n), &said);
        let known = self.heard_names.entry(n.short_name.clone()).or_default();
        if !known.iter().any(|(other, s)| {
            *s == said && other.chassis_id == n.chassis_id && other.addresses == n.addresses
        }) {
            known.push((n.clone(), said));
        }
    }

    /// What `n` is, as something other than `heard_by`'s report of it
    /// says, or `None` where nothing does.
    pub(crate) fn kind_of(&self, n: &Neighbor, heard_by: &str) -> Option<Said> {
        let macs: Vec<String> = macs_of(n).collect();
        let addresses: Vec<&str> = addresses_of(n).collect();
        let in_index = |index: &Index, with_addresses: bool| {
            macs.iter()
                .find_map(|m| index.by_mac.get(m))
                .or_else(|| {
                    addresses
                        .iter()
                        .filter(|_| with_addresses)
                        .find_map(|a| index.by_address.get(*a))
                })
                .cloned()
        };
        // One class from everything that matched, or nothing.
        let agreed = |found: Vec<&Said>| {
            let first = found.first()?;
            found
                .iter()
                .all(|s| s.class == first.class)
                .then(|| (*first).clone())
        };

        // A device is not its own neighbour.
        in_index(&self.devices, true)
            .filter(|s| s.by != heard_by)
            .or_else(|| {
                // A reached device of that name, for a neighbour with no
                // address to tell it from another device of the name by.
                let named = self.device_names.get(&label(&n.short_name))?;
                if !addresses.is_empty() {
                    return None;
                }
                agreed(named.iter().filter(|s| s.by != heard_by).collect())
            })
            .or_else(|| in_index(&self.heard, true))
            .or_else(|| {
                let named = self.heard_names.get(&n.short_name)?;
                agreed(
                    named
                        .iter()
                        .filter(|(other, _)| crate::crawl::same_box(other, n))
                        .map(|(_, said)| said)
                        .collect(),
                )
            })
            // An address in such a list is the one some ARP table gave a
            // MAC: it says nothing of a neighbour known by another MAC.
            .or_else(|| in_index(&self.listed, macs.is_empty()))
    }

    /// Gives `n` its class where its own report had none and something
    /// else says what it is. Returns what said so.
    pub(crate) fn settle(&self, n: &mut Neighbor, heard_by: &str) -> Option<Said> {
        if n.class != DeviceClass::Unknown {
            return None;
        }
        let said = self.kind_of(n, heard_by)?;
        n.class = said.class;
        Some(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crawl::{AttachedDevice, PortKind, ReachedBy};
    use crate::types::{DeviceAddress, Protocol};

    fn heard(name: &str, chassis: Option<&str>, address: Option<&str>) -> Neighbor {
        Neighbor {
            device_id: name.into(),
            short_name: name.into(),
            addresses: address.into_iter().map(DeviceAddress::management).collect(),
            local_interface: Some("Port 4".into()),
            remote_interface: None,
            platform: None,
            capabilities: Vec::new(),
            version: None,
            class: DeviceClass::Unknown,
            discovered_by: Protocol::Lldp,
            serial: None,
            chassis_id: chassis.map(str::to_string),
            peer_mac: None,
            address_source: None,
            vendor: None,
        }
    }

    fn device(name: &str, address: &str, class: DeviceClass) -> CrawledDevice {
        CrawledDevice {
            hostname: name.into(),
            address: address.into(),
            addresses: vec![DeviceAddress::management(address)],
            probe_target: address.into(),
            class,
            platform: None,
            serial: None,
            version: None,
            neighbors: Vec::new(),
            hops: 0,
            reached_by: ReachedBy::Ssh,
            attached: Vec::new(),
            port_channels: Vec::new(),
            default_next_hop: None,
            stack: None,
            details: Default::default(),
            dns_name: None,
            location: None,
            evidence: Default::default(),
        }
    }

    fn listed(mac: &str, address: Option<&str>, class: Option<DeviceClass>) -> AttachedDevice {
        AttachedDevice {
            mac: mac.into(),
            port: "lan".into(),
            address: address.map(str::to_string),
            vendor: None,
            hostname: None,
            class,
            port_population: 0,
            vlan: None,
            port_kind: PortKind::L3Interface,
            access_point: None,
        }
    }

    /// A neighbour its hearer could not class is what the device it is
    /// turned out to be, what another hearer's report said, or what a
    /// device list calls its MAC, in that order; and nothing where nothing
    /// says, whatever it is called.
    #[test]
    fn a_neighbour_is_what_the_rest_of_the_run_says_it_is_and_never_what_its_name_suggests() {
        let mut kinds = Kinds::default();
        // An access point a controller described, and a firewall that
        // lists what is on its network.
        let mut ap = device("AP-LOBBY", "192.0.2.22", DeviceClass::AccessPoint);
        ap.reached_by = ReachedBy::Reported;
        kinds.note_device(&ap);
        let mut fw = device("EDGE-FW", "192.0.2.1", DeviceClass::Firewall);
        fw.attached = vec![
            listed(
                "025e00600001",
                Some("192.0.2.60"),
                Some(DeviceClass::Printer),
            ),
            listed("025e00600002", Some("192.0.2.61"), None),
        ];
        // It also heard a switch that advertised no address.
        let mut dist = heard("DIST-SW", Some("025e.0020.0080"), None);
        dist.class = DeviceClass::Switch;
        fw.neighbors = vec![dist];
        kinds.note_device(&fw);

        let of = |n: &Neighbor| kinds.kind_of(n, "LAB-USW").map(|s| (s.class, s.how));
        // By its address, by its name where it gave no address, and not by
        // its name at an address that is not that device's.
        assert_eq!(
            of(&heard(
                "AP-LOBBY",
                Some("02:5e:00:30:02:68"),
                Some("192.0.2.22")
            )),
            Some((DeviceClass::AccessPoint, How::IsTheDevice))
        );
        assert_eq!(
            of(&heard("ap-lobby.lab.example.net", None, None)),
            Some((DeviceClass::AccessPoint, How::IsTheDevice))
        );
        assert_eq!(of(&heard("AP-LOBBY", None, Some("192.0.2.99"))), None);
        // By the chassis another device heard under another spelling.
        assert_eq!(
            of(&heard(
                "02:5e:00:20:00:80",
                Some("02:5E:00:20:00:80"),
                Some("192.0.2.7")
            )),
            Some((DeviceClass::Switch, How::HeardBy))
        );
        // By the name, where nothing tells the two reports apart.
        assert_eq!(
            of(&heard("DIST-SW", None, Some("192.0.2.7"))),
            Some((DeviceClass::Switch, How::HeardBy))
        );
        assert_eq!(of(&heard("DIST-SW", Some("02:5e:00:20:00:99"), None)), None);
        // By its MAC in a device list; an address there is another MAC's.
        assert_eq!(
            of(&heard("PRN-2", Some("02:5e:00:60:00:01"), None)),
            Some((DeviceClass::Printer, How::ListedBy))
        );
        assert_eq!(
            of(&heard(
                "PRN-2",
                Some("02:5e:00:60:00:09"),
                Some("192.0.2.60")
            )),
            None
        );
        assert_eq!(
            of(&heard("PRN-2", None, Some("192.0.2.60"))),
            Some((DeviceClass::Printer, How::ListedBy))
        );
        // Nothing says what these are: not a name, not a list with no class.
        assert_eq!(of(&heard("CORE-SWITCH-AP-ROUTER", None, None)), None);
        assert_eq!(of(&heard("X", Some("02:5e:00:60:00:02"), None)), None);
        // A device is not its own neighbour.
        assert_eq!(
            kinds.kind_of(&heard("EDGE-FW", None, Some("192.0.2.1")), "EDGE-FW"),
            None
        );

        // A class its own report gave is left alone.
        let mut known = heard("AP-LOBBY", None, Some("192.0.2.22"));
        known.class = DeviceClass::Phone;
        assert_eq!(kinds.settle(&mut known, "LAB-USW"), None);
        assert_eq!(known.class, DeviceClass::Phone);
        let mut unknown = heard("AP-LOBBY", None, Some("192.0.2.22"));
        let said = kinds.settle(&mut unknown, "LAB-USW").unwrap();
        assert_eq!(unknown.class, DeviceClass::AccessPoint);
        assert_eq!(said.describe(), "it is AP-LOBBY, an access point");

        // Two devices of one name that are different things say nothing
        // of a neighbour known by that name alone.
        kinds.note_device(&device("AP-LOBBY", "198.51.100.5", DeviceClass::Switch));
        assert_eq!(
            kinds.kind_of(&heard("AP-LOBBY", None, None), "LAB-USW"),
            None
        );
    }
}
