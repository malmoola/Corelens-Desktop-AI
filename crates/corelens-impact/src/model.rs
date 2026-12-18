//! What the impact reads and what it says.

use std::collections::{BTreeMap, BTreeSet};

use corelens_topology::diff::FactChange;
use corelens_topology::ifname::key as port_key;
use corelens_topology::Row;
use serde::Serialize;

/// Where a claim comes from: the device whose reply it was read from, the
/// command as it was sent, and when the reply arrived.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cite {
    pub device: String,
    pub command: String,
    /// When the reply arrived, in ms since the epoch, by this computer's
    /// clock: computed by Corelens, not a time the device reported.
    pub ran_at: i64,
}

/// One row of a run's table and the reply it was read from.
#[derive(Debug, Clone)]
pub struct CitedRow {
    pub row: Row,
    pub cite: Cite,
}

/// One device of a run: its name, platform, the tables its platform can
/// fill at all, and its rows by table.
#[derive(Debug, Clone, Default)]
pub struct DeviceRows {
    /// The name the run knows it by, as `d_link` names it.
    pub name: String,
    /// The catalog's platform (`cisco_ios`, `juniper_junos`), when known.
    pub os: Option<String>,
    /// Every table some command of the platform's catalog feeds. A table
    /// missing here is one no run could have filled for this device.
    pub feeds: BTreeSet<String>,
    /// Tables this run did not read whole: a command of the run's plan
    /// that fills one was refused, failed or never answered, so its rows
    /// are not all there is.
    pub incomplete: BTreeSet<String>,
    pub tables: BTreeMap<String, Vec<CitedRow>>,
}

impl DeviceRows {
    pub fn rows(&self, table: &str) -> &[CitedRow] {
        self.tables.get(table).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// One link of the run, as `d_link` keeps it: the two devices by name and
/// the port at each end, where anyone said which.
#[derive(Debug, Clone, PartialEq)]
pub struct Cable {
    pub a_dev: String,
    pub a_if: Option<String>,
    pub b_dev: String,
    pub b_if: Option<String>,
    /// `cdp`, `lldp`, `lacp`, `stp`, …
    pub kind: String,
}

/// A collection run: its devices' rows and its links.
#[derive(Debug, Clone, Default)]
pub struct Run {
    pub id: String,
    pub devices: Vec<DeviceRows>,
    pub links: Vec<Cable>,
}

impl Run {
    /// The device known by `name`, case and domain aside.
    pub fn device(&self, name: &str) -> Option<&DeviceRows> {
        let key = corelens_topology::identity::name_key(name);
        self.devices
            .iter()
            .find(|d| corelens_topology::identity::name_key(&d.name) == key)
    }
}

/// What a change does to the object it touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Shut down: the object stays configured and stops forwarding.
    Down,
    /// Taken out of the configuration.
    Removed,
    /// Added, or one of its settings changed (a cost, a priority, an entry).
    Changed,
}

/// An object of a device's configuration that a change touches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Object {
    Interface {
        name: String,
    },
    InterfaceRange {
        names: Vec<String>,
    },
    Vlan {
        vlan: u16,
    },
    /// One VLAN on one trunk's allowed list.
    TrunkVlan {
        interface: String,
        vlan: u16,
    },
    /// `vrf` is empty for the global table.
    Route {
        vrf: String,
        prefix: String,
        mask: u8,
    },
    /// `ospf`, `bgp`, `eigrp`, … and the process or AS number when one is given.
    RoutingProcess {
        proto: String,
        id: Option<String>,
    },
    Acl {
        name: String,
    },
    Policy {
        name: String,
    },
    NatRule {
        seq: String,
    },
    FhrpGroup {
        interface: String,
        group: String,
    },
    Lag {
        name: String,
    },
    Vrf {
        name: String,
    },
    /// The device's own management plane: its SSH server and the keys it
    /// serves SSH with. Nothing another device holds depends on it in a
    /// collection run, and forwarding does not pass through it; who logs
    /// in to the device is what it reaches.
    ManagementPlane,
}

/// One object of one device that a change touches, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Touched {
    pub device: String,
    pub object: Object,
    pub change: Change,
}

/// Why what depends on an object cannot be said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Unknown {
    /// The device's platform is not one whose tables the joins here are
    /// written for, or its platform is not known.
    NotMapped,
    /// The platform's catalog has no command that fills this table.
    NotCollected { table: String },
    /// The run did not reach the device.
    NotInRun,
    /// There is no collection run to read.
    NoRun,
}

/// What kind of thing depends on the touched object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A CDP or LLDP neighbour on the far end of a cable.
    Neighbor,
    /// A routing protocol's adjacency.
    Adjacency,
    /// A route in a device's routing table.
    Route,
    /// A bundle with the port as a member.
    Bundle,
    /// An FHRP group's other member.
    FhrpPeer,
    /// The far end of a trunk carrying the VLAN.
    TrunkPeer,
    /// An interface an access list or policy is applied to.
    Binding,
    /// An interface in the VRF.
    VrfMember,
}

/// Why it depends on the touched object. A fixed code, so that no text
/// read from a device ever becomes part of a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Because {
    /// It is cabled to the touched port.
    CableOnPort,
    /// The adjacency runs over the touched port.
    AdjacencyOnPort,
    /// The adjacency belongs to the touched process or VRF.
    AdjacencyOfObject,
    /// The route's only next hop is through the touched port.
    NextHopOnPort,
    /// The route has another next hop as well: its equal-cost paths narrow.
    EcmpNarrows,
    /// The prefix is connected on the touched port and learned here.
    ConnectedPrefixWithdrawn,
    /// The same prefix, learned here.
    PrefixLearned,
    /// The prefix is connected on the touched process's device, no other
    /// device has it connected, and it is learned here: it is withdrawn.
    ProcessPrefixWithdrawn,
    /// The port is a member of the bundle.
    BundleMember,
    /// It shares the FHRP group.
    FhrpGroup,
    /// The trunk at the far end carries the VLAN.
    TrunkCarriesVlan,
    /// The access list or policy is applied to the interface.
    AppliedTo,
    /// The interface is in the VRF.
    InVrf,
}

/// One thing that depends on a touched object, cited.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dependent {
    /// The device it is on, as the run names it: data, never a sentence.
    pub device: String,
    pub kind: Kind,
    /// What it is, as read from the device: a port, a neighbour's router
    /// id, a prefix, a group.
    pub subject: String,
    pub because: Because,
    /// The reply it was read from: the device's own where it says so, and
    /// otherwise the reply that names it (the touched end's neighbour row
    /// for a far end that runs no CDP or LLDP, the touched device's FHRP
    /// row for a peer whose own row was not read).
    pub cite: Cite,
}

/// One fact by the name `fact_diff` gives it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactRef {
    pub device: String,
    pub table: String,
    pub key: String,
}

/// Facts that reconverge: compared by what must still hold rather than
/// key by key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "class",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Class {
    /// A prefix connected on a port that goes down leaves every routing
    /// table that learned it. The route may go, or change.
    PrefixWithdrawn {
        vrf: String,
        prefix: String,
        mask: String,
        devices: BTreeSet<String>,
    },
    /// The routing protocol reconverges in this VRF on these devices: a
    /// route's next hops, interfaces and metric may change, and the
    /// prefix is still reachable.
    RoutesReconverge {
        vrf: String,
        devices: BTreeSet<String>,
    },
    /// The spanning tree of the VLAN may move port roles, states and costs
    /// on these devices; the root is unchanged.
    SpanningTree {
        vlan: u16,
        devices: BTreeSet<String>,
    },
    /// MAC addresses in the VLAN may be learned on other ports, or age out.
    MacRelearn {
        vlan: u16,
        devices: BTreeSet<String>,
    },
    /// A trunk's forwarding VLANs may differ by these VLANs and no other.
    /// Its allowed list is configuration, which no reconvergence moves.
    TrunkVlans {
        vlans: BTreeSet<u16>,
        devices: BTreeSet<String>,
    },
    /// Any fact named by the port may move, appear or go: a port that goes
    /// down, or leaves a bundle, is listed and keyed anew.
    Port { device: String, port: String },
}

/// What a change is expected to move: facts by name, and classes of facts
/// that reconverge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Expected {
    pub facts: BTreeSet<FactRef>,
    pub classes: Vec<Class>,
}

/// Route columns a reconvergence may change.
const RECONVERGING: &[&str] = &["next_hop", "interface", "metric", "ad"];
/// Tables whose facts are named by a port among their key columns.
const PORT_KEYED: &[&str] = &["interface", "neighbor", "stp", "trunk"];
/// Trunk columns a spanning tree reconverging moves: the VLANs in
/// forwarding state. The allowed list is configuration, and the active
/// list follows the VLANs that exist on the device.
const VLAN_LISTS: &[&str] = &["forwarding_vlans"];

impl Expected {
    pub fn fact(&mut self, device: &str, table: &str, key: String) {
        self.facts.insert(FactRef {
            device: device.to_string(),
            table: table.to_string(),
            key,
        });
    }

    pub fn class(&mut self, class: Class) {
        if !self.classes.contains(&class) {
            self.classes.push(class);
        }
    }

    pub fn merge(&mut self, other: Expected) {
        self.facts.extend(other.facts);
        for c in other.classes {
            self.class(c);
        }
    }

    /// Whether a fact that moved is one this change was expected to move.
    pub fn covers(&self, f: &FactChange) -> bool {
        if self.facts.contains(&FactRef {
            device: f.device.clone(),
            table: f.table.clone(),
            key: f.key.clone(),
        }) {
            return true;
        }
        self.classes.iter().any(|c| class_covers(c, f))
    }
}

/// A route fact's key as (VRF, prefix, mask); the global table's VRF is empty.
pub(crate) fn route_key(key: &str) -> Option<(String, String, String)> {
    let parts: Vec<&str> = key.split(' ').collect();
    match parts.as_slice() {
        [prefix, mask] => Some((String::new(), prefix.to_string(), mask.to_string())),
        [vrf, prefix, mask] => Some((vrf.to_string(), prefix.to_string(), mask.to_string())),
        _ => None,
    }
}

/// The VLAN a spanning-tree instance or MAC table names: `30`, `VLAN0030`.
pub(crate) fn vlan_of(text: &str) -> Option<u16> {
    let digits = text
        .trim()
        .trim_start_matches(|c: char| c.is_ascii_alphabetic());
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// A trunk's VLAN list as VLANs: `10,20,30-32`; `none` and an empty list are none.
pub(crate) fn vlan_list(text: &str) -> Option<BTreeSet<u16>> {
    let t = text.trim();
    let mut out = BTreeSet::new();
    if t.is_empty() || t.eq_ignore_ascii_case("none") {
        return Some(out);
    }
    if t.eq_ignore_ascii_case("all") {
        return Some((1..=4094).collect());
    }
    for item in t.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        match item.split_once('-') {
            Some((a, b)) => {
                let (a, b): (u16, u16) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
                out.extend(a..=b);
            }
            None => {
                out.insert(item.parse().ok()?);
            }
        }
    }
    Some(out)
}

fn class_covers(c: &Class, f: &FactChange) -> bool {
    match c {
        Class::PrefixWithdrawn {
            vrf,
            prefix,
            mask,
            devices,
        } => {
            f.table == "route"
                && devices.contains(&f.device)
                && route_key(&f.key)
                    .is_some_and(|k| k == (vrf.clone(), prefix.clone(), mask.clone()))
        }
        Class::RoutesReconverge { vrf, devices } => {
            f.table == "route"
                && f.change == "changed"
                && devices.contains(&f.device)
                && route_key(&f.key).is_some_and(|k| &k.0 == vrf)
                && f.columns
                    .iter()
                    .all(|c| RECONVERGING.contains(&c.column.as_str()))
        }
        Class::SpanningTree { vlan, devices } => {
            f.table == "stp"
                && devices.contains(&f.device)
                && f.key.split(' ').next().and_then(vlan_of) == Some(*vlan)
                && f.change == "changed"
                && f.columns.iter().all(|c| c.column != "root_bridge")
        }
        Class::Port { device, port } => {
            &f.device == device
                && PORT_KEYED.contains(&f.table.as_str())
                && f.key.split(' ').any(|k| port_key(k) == port_key(port))
        }
        Class::MacRelearn { vlan, devices } => {
            f.table == "mac_table"
                && devices.contains(&f.device)
                && f.key.split(' ').next().and_then(vlan_of) == Some(*vlan)
        }
        Class::TrunkVlans { vlans, devices } => {
            f.table == "trunk"
                && f.change == "changed"
                && devices.contains(&f.device)
                && f.columns.iter().all(|c| {
                    VLAN_LISTS.contains(&c.column.as_str())
                        && match (vlan_list(&c.before), vlan_list(&c.after)) {
                            (Some(b), Some(a)) => {
                                b.symmetric_difference(&a).all(|v| vlans.contains(v))
                            }
                            _ => false,
                        }
                })
        }
    }
}

/// What depends on one touched object, or why that cannot be said.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Impact {
    Known {
        dependents: Vec<Dependent>,
        expected: Expected,
        /// Every device other than the touched one that a dependent is on.
        reached: Vec<String>,
    },
    Unknown(Unknown),
}

/// One touched object and what depends on it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assessment {
    pub touched: Touched,
    pub impact: Impact,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlans_read_from_instances_and_lists() {
        assert_eq!(vlan_of("VLAN0030"), Some(30));
        assert_eq!(vlan_of("30"), Some(30));
        assert_eq!(vlan_of("MST0"), Some(0));
        assert_eq!(vlan_of("10.0.0.1"), None);
        assert_eq!(
            vlan_list("10,20,30-32"),
            Some([10, 20, 30, 31, 32].into_iter().collect())
        );
        assert_eq!(vlan_list("none"), Some(BTreeSet::new()));
        assert_eq!(vlan_list("ten"), None);
    }

    #[test]
    fn a_route_key_has_its_vrf_only_when_it_has_one() {
        assert_eq!(
            route_key("10.0.1.2 31"),
            Some((String::new(), "10.0.1.2".into(), "31".into()))
        );
        assert_eq!(
            route_key("A 10.0.0.0 8"),
            Some(("A".into(), "10.0.0.0".into(), "8".into()))
        );
    }
}
