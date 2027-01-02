//! Walking a network from one seed address.
//!
//! Log in, ask what the device can see, decide which of those are worth
//! visiting, repeat. The shape is the same as the Python crawler this replaces,
//! with three differences that matter on a real estate:
//!
//! * It does not recurse. A recursive crawl of a large network is a stack of
//!   open SSH sessions, and a failure deep in it takes the whole run with it.
//!   This is a queue.
//! * A device that fails is recorded and the crawl continues. One unreachable
//!   switch must not end a survey of two hundred.
//! * Devices are identified by name, not address. The same switch is reached
//!   at one address and advertised at another, and an address-keyed visited set
//!   crawls it twice and draws it twice.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, Mutex};
use tokio_util::sync::CancellationToken;

use crate::filter::DiscoveryFilter;
use crate::hostkeys::HostKeyStore;
use crate::interfaces::addresses_from;
use crate::snmp::{classify_identity, SnmpAuth};
use crate::ssh::{Credentials, Device, Secret, SshError, SshOptions, SshProgress};
use crate::types::{AddressPreference, DeviceAddress, DeviceClass, Evidence, Neighbor, Protocol};

#[derive(Clone, Debug)]
pub struct CrawlOptions {
    /// Which devices the crawl may log into. Only `should_crawl` is consulted:
    /// the presentation half of the filter belongs to the UI, after the crawl
    /// has collected everything it can see.
    pub filter: DiscoveryFilter,
    /// How many hops from the seed. A guard against a crawl that walks out of
    /// the estate through a link nobody remembered.
    pub max_hops: usize,
    /// Ceiling on devices visited, whatever the topology says.
    pub max_devices: usize,
    /// How many devices to work on at once. Forced to 1 when a second factor
    /// is in play — nobody can approve sixty-four Duo pushes at the same time.
    pub concurrency: usize,
    /// The estate uses Duo or another push factor. Setting this up front avoids
    /// the first few devices racing before it is detected.
    pub second_factor: bool,
    /// Which of a device's addresses a probe should target afterwards.
    pub address_preference: AddressPreference,
    pub ssh: SshOptions,
    /// Credential sets to try when the first one is rejected.
    ///
    /// A single estate rarely has a single login: sites migrate between TACACS
    /// realms, and appliances from a different vendor keep their own local
    /// account. On the network this was built against the Cisco and the
    /// FortiSwitch take different passwords, so one crawl could reach one or
    /// the other and never both.
    pub fallback_credentials: Vec<Credentials>,
    /// How to reach a command line. Telnet is never chosen on its own — a run
    /// has to ask for it.
    pub transport: Transport,
    /// Which VDOM to enter on a FortiGate that has them enabled. Almost always
    /// `root`; a management VDOM under another name is common enough that it
    /// has to be settable.
    pub vdom: String,
    /// When set, a device that refuses SSH is still identified over SNMP.
    ///
    /// Worth having because the two are not interchangeable and not equally
    /// available: a read-only community is far easier to get approved than
    /// shell access, and on the network this was built against a neighbouring
    /// switch rejected SSH credentials while answering SNMP quite happily.
    /// Without this it would appear as an unreachable address and nothing else.
    /// Every SNMP credential to try, in order. A real estate is not
    /// one credential: a Catalyst answers v3 with SHA and AES-256 while older
    /// kit answers v2c with a community, and one of each is common. Empty
    /// means SNMP is off, which is the default — see
    /// `snmp_is_off_unless_asked_for`.
    pub snmp: Vec<SnmpAuth>,
    pub snmp_timeout: Duration,
    /// The UDP port SNMP is asked on: 161, unless an agent listens elsewhere.
    pub snmp_port: u16,
    /// The extra tables to read from each command line.
    pub details: DetailOptions,
    /// How long one device may take, login and every command, before
    /// the crawl gives up on it and moves on.
    pub per_host_timeout: Duration,
    /// How many more times to try a device that did not answer at all.
    /// A rejected login is never retried.
    pub retries: u32,
    /// Credentials bound to a device, a subnet or a vendor,
    /// tried before the run's own on the devices they match.
    pub bindings: Vec<crate::bindings::Binding>,
    /// How each device past the seeds is reached — straight from this
    /// machine, or by logging in to the device that found it and running that
    /// device's own `ssh` to the next, hop by hop from the seed.
    pub reach: ReachMode,
    /// Subnets whose scan box is ticked. Every address in one that
    /// accepts a connection on the login port is logged into as well as what
    /// the neighbours lead to — after them, so CDP and LLDP keep priority and
    /// a device a neighbour names is still reached through that neighbour.
    pub scan_subnets: Vec<corelens_probe::sweep::Cidr>,
    /// The login each host accepted on an earlier run, offered to it ahead
    /// of the others, and where this run says which each accepts now.
    pub remembered_logins: crate::ssh::RememberedLogins,
}

/// How a crawl reaches a device beyond a seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReachMode {
    /// A fresh SSH session to every address, straight from this machine.
    #[default]
    Direct,
    /// Log in to the seed, then from its own prompt `ssh` to the next device,
    /// and on down the chain — the way an engineer reaches a switch only the
    /// core can see. A direct session is not opened to anything but a seed.
    ThroughParent,
    /// Hop through the parent, and only when that does not land, reach the
    /// device directly from this machine.
    ThroughParentThenDirect,
}

impl ReachMode {
    pub fn parse(s: &str) -> ReachMode {
        match s {
            "throughParent" | "through" => ReachMode::ThroughParent,
            "throughParentThenDirect" | "throughThenDirect" => ReachMode::ThroughParentThenDirect,
            _ => ReachMode::Direct,
        }
    }
    fn hops_through_devices(self) -> bool {
        matches!(
            self,
            ReachMode::ThroughParent | ReachMode::ThroughParentThenDirect
        )
    }
}

/// One device on the way to a target: the address to log in at and the
/// `ssh` dialect it runs to reach the next one.
#[derive(Debug, Clone)]
pub(crate) struct HopLink {
    pub address: String,
    pub dialect: crate::hop::HopDialect,
    /// Whose ssh client it is, for whether it takes the run's port.
    pub client: crate::hop::SshClient,
}

impl HopLink {
    /// The command typed on this device to reach `next` on the port the run
    /// logs in to every device on. Where this device's client is not known
    /// to take a port the command names none, and the run's log says so.
    fn command_to(&self, user: &str, next: &str, port: u16) -> String {
        let (command, named) = self
            .dialect
            .ssh_command_in_run(user, next, port, self.client);
        if !named {
            crate::say!(
                crate::debuglog::Area::Crawl,
                "{next}: the ssh client of {} is not known to take a port, so the hop goes to port 22 and not to this run's {port}",
                self.address
            );
        }
        command
    }
}

/// One finished visit off the join set: which dispatch, its address and hop
/// count, the chain it was reached by, and what came of it.
type Dispatched = (usize, String, usize, Arc<Vec<HopLink>>, Outcome);

impl Default for CrawlOptions {
    fn default() -> Self {
        Self {
            filter: DiscoveryFilter::default(),
            max_hops: 8,
            max_devices: 500,
            concurrency: 4,
            second_factor: false,
            address_preference: AddressPreference::default(),
            ssh: SshOptions::default(),
            fallback_credentials: Vec::new(),
            transport: Transport::default(),
            vdom: "root".to_string(),
            snmp: Vec::new(),
            snmp_timeout: Duration::from_secs(5),
            snmp_port: 161,
            details: DetailOptions::default(),
            bindings: Vec::new(),
            per_host_timeout: Duration::from_secs(300),
            retries: 1,
            reach: ReachMode::default(),
            scan_subnets: Vec::new(),
            remembered_logins: Default::default(),
        }
    }
}

/// How much a device was willing to tell us.
///
/// Kept on the record because the difference matters: an SSH device reported
/// its own neighbours and its interface table, while an SNMP one only said what
/// it is. Presenting them identically would imply the map is more complete than
/// it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReachedBy {
    Ssh,
    Snmp,
    /// Never logged into, but described in full by a device that was —
    /// including that device's own neighbours. A FortiAP is the case this
    /// exists for: the FortiGate knows its name, address, serial and what its
    /// wired port is plugged into. Presenting it as reached would claim we
    /// verified it ourselves.
    Reported,
}

/// A device the crawl identified.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrawledDevice {
    /// The device's own name, from its prompt. The identity everything else
    /// keys on.
    pub hostname: String,
    /// The address it was actually reached on.
    pub address: String,
    /// Every address it reports, with interface names where known.
    pub addresses: Vec<DeviceAddress>,
    /// The address a probe should aim at, under the chosen preference.
    pub probe_target: String,
    pub class: DeviceClass,
    pub platform: Option<String>,
    /// Every chassis serial this device reports, comma-separated.
    ///
    /// A list rather than one value because a stack is one device with several
    /// boxes in it: one hostname, one management address, one node on a
    /// diagram, and four switches that can each be RMA'd separately.
    #[serde(default)]
    pub serial: Option<String>,
    pub version: Option<String>,
    pub neighbors: Vec<Neighbor>,
    pub hops: usize,
    pub reached_by: ReachedBy,
    /// Addresses this device has learned on its ports, with the maker of each
    /// where the registry knows it. Everything plugged in that says nothing
    /// for itself is in here.
    pub attached: Vec<AttachedDevice>,
    /// What this device says it has aggregated: the bundles from
    /// `show etherchannel summary`, so two cables in a LAG draw as one link.
    pub port_channels: Vec<crate::etherchannel::PortChannel>,
    /// Where this device sends traffic it has no other route for.
    /// Resolved to a device by the topology builder, which is what turns it
    /// into a direction on a link. `None` where it has no default route, or
    /// where nothing answered — never a guess.
    #[serde(default)]
    pub default_next_hop: Option<String>,
    /// Whether this is one switch or several. `None` means nothing
    /// reported a stack, which for most devices is the truth.
    #[serde(default)]
    pub stack: Option<crate::stacking::StackInfo>,
    /// Routes, spanning tree, VLANs, ports and uptime.
    /// Empty for a device reached any way but a command line, and for any
    /// part the run did not ask for.
    #[serde(flatten)]
    pub details: DeviceDetails,
    /// What reverse DNS calls the address it was reached on, where the
    /// estate has a PTR record for it.
    #[serde(default)]
    pub dns_name: Option<String>,
    /// Where the device says it is: SNMP's sysLocation, free text exactly as
    /// somebody typed it on the device. Never parsed into a rack or a U; the
    /// review offers it and a person decides what it means. `None` where the
    /// device was not read over SNMP or left it empty.
    #[serde(default)]
    pub location: Option<String>,
    /// Where each of the fields above came from, by field name —
    /// `hostname`, `class`, `platform`, `uptime`, `addresses`, `serial` — so
    /// the inspector can say why it says what it says.
    #[serde(default)]
    pub evidence: crate::types::EvidenceMap,
}

/// Why a device's reading did not finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum IncompleteReason {
    /// The run was stopped while the device was being read.
    Stopped,
    /// The time one device may take ran out.
    TimeLimit,
    /// The session failed part-way: the connection was lost, or a command
    /// never came back.
    Failed,
    /// The device took the login and refused the enable password: what its
    /// user level may not see was not read.
    EnableRefused,
    /// The device asks for an enable password and the run was given none:
    /// what its user level may not see was not read.
    EnableMissing,
}

/// What a device refused of what it was given to log in with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoginRefused {
    /// The login itself.
    Login,
    /// The login was taken, and the enable password was not.
    Enable,
    /// The login was taken, and an enable password was asked for that the
    /// run was not given.
    EnableMissing,
}

/// A device kept from a reading that did not finish: why it ended, and
/// what was not read by then. A table named here that is empty on the
/// device may only not have been read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Incomplete {
    pub reason: IncompleteReason,
    /// What was not read, in the words a person reads: `MAC table`,
    /// `neighbours`, `model and serial`, `ARP table`.
    pub not_read: Vec<String>,
}

/// How far the reading of a device over SNMP has come.
#[derive(Debug, Default, Clone, Copy)]
struct SnmpRead {
    /// The inventory walks that follow the device's name: its model and
    /// its serials.
    inventory: bool,
    /// The forwarding tables.
    mac_table: bool,
    /// The LLDP tables.
    neighbors: bool,
    /// Whether the ARP table is asked for at all: it gives addresses to
    /// what the forwarding tables learned, and is not read for none.
    arp_wanted: bool,
    /// The ARP table.
    arp: bool,
}

impl SnmpRead {
    /// What has not been read, as [`Incomplete::not_read`] names it.
    fn not_read(self) -> Vec<String> {
        [
            (!self.inventory, "model and serial"),
            (!self.mac_table, "MAC table"),
            (!self.neighbors, "neighbours"),
            (self.arp_wanted && !self.arp, "ARP table"),
        ]
        .into_iter()
        .filter(|(missing, _)| *missing)
        .map(|(_, what)| what.to_string())
        .collect()
    }

    /// The reading as a device kept from it says it, or `None` where
    /// everything was read.
    fn incomplete(self, reason: IncompleteReason) -> Option<Incomplete> {
        let not_read = self.not_read();
        (!not_read.is_empty()).then_some(Incomplete { reason, not_read })
    }
}

/// What a command line says about a device beyond its identity and
/// neighbours, each part asked for only when the run wants it.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDetails {
    /// The IPv4 and IPv6 routing tables.
    pub routes: Vec<crate::routes::Route>,
    /// One entry per spanning-tree instance.
    pub spanning_tree: Vec<crate::stp::StpInstance>,
    /// The device was asked and says it runs no spanning tree, so nothing
    /// on it blocks a port. Not said where it did not answer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spanning_tree_off: bool,
    /// The tables the device was asked for, every command of them, and
    /// holds nothing in: `vlans`, `routes`. One that is empty and not named
    /// here may only not have been read. Said by a collection.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub empty_tables: Vec<String>,
    /// The VLANs the device has, and each port's mode.
    pub vlans: Vec<crate::vlans::Vlan>,
    pub port_vlans: Vec<crate::vlans::PortVlans>,
    /// Every port with its status, speed and duplex.
    pub ports: Vec<crate::vlans::PortStatus>,
    /// Seconds since the device last started.
    pub uptime_seconds: Option<u64>,
    /// Set where the device is kept from a reading that did not finish:
    /// the run was stopped under it, or the time one device may take ran
    /// out. Its tables are then partial. Absent for a device read in full.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<Incomplete>,
    /// Set where the device refused the run's login: it is there, and
    /// nothing it holds is its own word. Such a device is `Reported`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<LoginRefused>,
    /// Each port's error counters.
    pub counters: Vec<crate::counters::PortCounters>,
    /// Each VRF's own routing table, by VRF name. Empty unless the run
    /// asked for it. The global table stays in `routes` and is unaffected.
    pub vrf_routes: std::collections::BTreeMap<String, Vec<crate::routes::Route>>,
    /// Where policy routing is applied, read with the routing table.
    /// A trace through this device says it was not evaluated.
    pub policy_routes: Vec<crate::policyroutes::PolicyRoute>,
    /// This device as a VXLAN tunnel endpoint. `None` when the run did
    /// not ask, or when the device does not speak it.
    pub overlay: Option<crate::overlay::Overlay>,
    /// OTV on a Nexus 7000, read with the overlay. `None` where the
    /// platform has no OTV or the run did not ask.
    pub otv: Option<crate::otv::Otv>,
    /// Tunnels this device is one end of (VXLAN, IPsec, GRE, DMVPN,
    /// SD-WAN, MPLS), for overlay edges on the diagram. Filled from a
    /// collection's P2 graph; a crawl leaves it empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<crate::overlay::Tunnel>,
    /// The HA cluster or vPC, MLAG or VSX pair this box is one of, where
    /// it is. Filled from a collection's P2 graph; a crawl leaves it empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ha: Option<HaMembership>,
    /// Devices this one administers over the network: a FortiGate's
    /// FortiLink switches and access points, a wireless controller's
    /// access points. Every one it manages is listed, whether or not a
    /// cable to it is known as well. A relation, not a cable: the device
    /// may be plugged in anywhere, and where it is plugged in is said by
    /// a neighbour entry, its own or another device's.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub managed: Vec<Neighbor>,
    /// Which neighbour tables the device answered for, whether or not they
    /// listed any: a device that is not in a table that was read is one the
    /// device does not see. Empty for a platform that has no such table
    /// here, or that refused every command. `None` where the reading does
    /// not say, as over SNMP.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub neighbor_tables: Option<Vec<Protocol>>,
    /// Every next hop of the default route, each with the interface the
    /// device says it leaves by: two providers at equal cost are two.
    /// Where the device has a `default_next_hop`, that one is first. Empty
    /// where it has no default route, or where nothing read named one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub default_next_hops: Vec<crate::defaultroute::DefaultNextHop>,
    /// The device itself named nothing over CDP or LLDP, and what
    /// `neighbors` lists of it other devices said: what it does not name
    /// is then no sign that it is not there. A crawl lists only what each
    /// device said, and never sets this.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub names_no_neighbour: bool,
    /// Who made the platform the device was recognised as: its dialect's
    /// maker over a command line, its `sysObjectID`'s over SNMP, its
    /// catalog's in a collection. `None` where nothing recognised one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// The MAC each of the device's own ports answers with, where it was
    /// asked port by port: a FortiGate's NICs. A switch the device is
    /// plugged into learns one of these, not the address its neighbours
    /// hear it named by, so a sighting under one of them anywhere in the
    /// run is this device and never a host attached to something.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub own_macs: Vec<crate::ifmacs::OwnMac>,
    /// The interfaces made of several ports, each with its ports: a
    /// FortiGate's hardware switches (a port of one is on that
    /// interface's network) and its aggregates with their link states.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub port_groups: Vec<crate::fortigate_ports::PortGroup>,
    /// Addresses in use that no one device owns, as this one's tables have
    /// them. A crawl reads the virtual routers of its ARP table; a
    /// collection the redundancy and translation tables as well.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub virtual_addresses: Vec<crate::virtual_address::VirtualAddress>,
    /// Which of the tables those come from were read to their end: `arp`,
    /// `fhrp`, `nat_rule`, `tunnel`. One of theirs that an earlier run read
    /// is gone only where its table is among these; with none named, the
    /// run does not say. A crawl reads `arp` alone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub virtual_tables_read: Vec<String>,
    /// The port its own command line was logged in to over SSH, where it
    /// was dialled there. Absent for a device reached through another's
    /// `ssh`, over SNMP, or not at all: nothing then says which port it
    /// answers on from here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_port: Option<u16>,
    /// The same over telnet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_port: Option<u16>,
}

/// The pair or cluster a box is one of, as two or more boxes drawn apart.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HaMembership {
    /// `ha_cluster` (a firewall's HA or failover) or `mlag` (vPC, MLAG, VSX).
    pub kind: String,
    /// What the device calls it: the HA mode, or `vpc`, `mlag`, `vsx`.
    pub name: Option<String>,
    /// The other boxes, by name; where two share a name, with the serial.
    pub peers: Vec<String>,
}

/// Which of the extra tables a crawl collects. Each costs a
/// command or two per device, so each can be turned off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct DetailOptions {
    pub routes: bool,
    pub spanning_tree: bool,
    pub vlans: bool,
    /// Each VRF's own routing table, so the path engine can answer a
    /// question about one instead of refusing it.
    pub vrfs: bool,
    /// VTEPs, VNIs and EVPN routes, so an overlay path is drawn as the
    /// layer 2 extension it is rather than as a routed hop.
    pub overlay: bool,
}

impl Default for DetailOptions {
    fn default() -> Self {
        // The two new ones are **off** by default, and not out of caution about
        // the network — they are read-only like everything else. They are off
        // because their parsers were built from documentation and have
        // met no hardware, so a run should not start asking for them until
        // somebody chooses to.
        Self {
            routes: true,
            spanning_tree: true,
            vlans: true,
            vrfs: false,
            overlay: false,
        }
    }
}

/// Something seen on a port that announced nothing about itself.
///
/// Deliberately not a `Neighbor`: a neighbour told us who it is, and this did
/// not. All that is known is a MAC, the port it was learned on, sometimes an
/// address from ARP, and who made it.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachedDevice {
    pub mac: String,
    pub port: String,
    pub address: Option<String>,
    pub vendor: Option<String>,
    /// What the device calls itself, when something on the path knew. A MAC
    /// and an OUI give "Hewlett Packard"; this gives "HPLJ-3rdfloor".
    pub hostname: Option<String>,
    /// What it is, when a device that can actually tell said so. `None` here
    /// leaves the OUI classifier its turn rather than overriding it with a
    /// guess.
    pub class: Option<crate::types::DeviceClass>,
    /// How many distinct addresses share this port. One means something is
    /// plugged into it; many means it leads to another switch.
    pub port_population: usize,
    /// The VLAN the switch learned this device on, when the MAC table said so.
    /// Unambiguous for an access port; empty on a device that
    /// announced itself over a discovery protocol instead.
    pub vlan: Option<String>,
    /// What kind of place `port` names.
    pub port_kind: PortKind,
    /// For a wireless client, the access point it is on, by the name the
    /// controller gives that access point: the same text the access
    /// point's own device carries as its hostname. Absent for anything
    /// that is not a wireless client, and where no controller said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_point: Option<String>,
}

/// What kind of place something was seen at.
///
/// A switch's MAC table places a MAC on a socket. A firewall or a router
/// knows a host by the interface whose network it is in, and a wireless
/// controller by the wireless network it joined: both say that the host
/// exists, what it is called and its address, and neither says what it is
/// plugged into. A count of the MACs at such a place is the size of a
/// network, never a sign of a switch behind a port.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PortKind {
    /// A port of a switch, from its MAC table.
    #[default]
    SwitchPort,
    /// A layer-3 interface of a firewall or router: the network behind it.
    L3Interface,
    /// A wireless network.
    Ssid,
}

/// Why a device could not be reached.
///
/// The reason used to be a sentence and nothing else, so the interface parsed
/// English to decide how to present it and could not group four identical
/// timeouts into one explanation. Worse, the two cases an operator most needs
/// told apart — *this device is up but will not take SSH* and *there is
/// nothing at this address* — produced the **same** message, because a
/// dropped SYN and an absent host both time out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailureKind {
    /// The address answers ICMP, but SSH did not complete. The device is
    /// there; something between here and its port 22 is not. On the network
    /// this was built against that is every FortiGate-managed FortiAP, which
    /// exposes no SSH to the LAN at all.
    ReachableNoSsh,
    /// Nothing answered SSH and nothing answered a ping either.
    Unreachable,
    /// Actively refused — something is at that address and nothing is
    /// listening on that port.
    Refused,
    /// The credentials were rejected.
    AuthRejected,
    /// The login was taken and the enable password was not, and the device
    /// answers nothing without it.
    EnableRefused,
    /// The login was taken, no enable password was given, and the device
    /// answers nothing without one.
    EnableMissing,
    /// Authentication was never completed — a push factor nobody approved.
    AuthTimedOut,
    /// It answered SSH and never presented a prompt: not a device with a CLI.
    NoPrompt,
    /// The host key is not the one remembered. Never a device to log into
    /// until a person has looked at why.
    HostKeyChanged,
    /// It answered, then stopped part way through a command.
    CommandTimedOut,
    /// It answered and kept answering — more than the ceiling on one
    /// command's output, with no prompt in sight. A `terminal monitor` left
    /// on, or a log that never pages.
    OutputTooLarge,
    /// A Windows computer, which a discovery sends no login to.
    WindowsHost,
    /// A server, which this discovery sends no login to: Servers is not
    /// ticked under "Log in to".
    ServerHost,
    /// Anything else, including a protocol error.
    Other,
}

impl FailureKind {
    /// What to tell the operator to do about it, in one line.
    pub fn advice(&self) -> &'static str {
        match self {
            FailureKind::ReachableNoSsh => {
                "This device is up but did not take an SSH session. Check that SSH is enabled \
                 and reachable from here — a controller-managed access point usually offers \
                 none at all."
            }
            FailureKind::Unreachable => {
                "Nothing at this address answered SSH or a ping. It may be off, or on a \
                 network this machine cannot reach."
            }
            FailureKind::Refused => {
                "Something is at this address, but nothing is listening on that port."
            }
            FailureKind::AuthRejected => "The credentials were refused. Try another set.",
            FailureKind::EnableRefused => {
                "The login was taken and the enable password was refused. Correct the enable \
                 password; the login itself is right."
            }
            FailureKind::EnableMissing => {
                "The login was taken. The device asks for an enable password, and none was \
                 given: type one and run it again."
            }
            FailureKind::AuthTimedOut => {
                "Authentication was never completed — a push factor was not approved in time."
            }
            FailureKind::NoPrompt => {
                "It accepted the session but never gave a prompt; it may not have a CLI."
            }
            FailureKind::HostKeyChanged => {
                "The host key has changed. Confirm why before logging in again."
            }
            FailureKind::CommandTimedOut => {
                "It answered, then stopped responding part way through."
            }
            FailureKind::OutputTooLarge => {
                "It kept sending with no prompt in sight, so the command was abandoned. Check for \
                 `terminal monitor` or a debug left running on the device."
            }
            FailureKind::WindowsHost => {
                "A Windows computer. A discovery sends no login to one, whatever is ticked under \
                 Log in to."
            }
            FailureKind::ServerHost => {
                "A server. A discovery sends a login to one only where Servers is ticked under \
                 Log in to."
            }
            FailureKind::Other => "See the message for what the device said.",
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrawlFailure {
    pub address: String,
    pub reason: String,
    /// What kind of failure it was, so the interface can group and explain
    /// without reading the sentence.
    pub kind: FailureKind,
    /// The raw login stream, when there was one and the device never reached a
    /// prompt.
    ///
    /// **Not serialised.** It is bytes, it can be a quarter of a megabyte, and
    /// the interface has no use for it — what the user needs is a file to
    /// find and send. The layer that owns the disk writes it and fills in
    /// `transcript_path`; this field never crosses the wire.
    #[serde(skip)]
    pub transcript: Option<Vec<u8>>,
    /// Where that file was written, once it has been.
    pub transcript_path: Option<String>,
}

impl CrawlFailure {
    /// A failure with nothing recorded — the common case, and every case
    pub fn new(address: String, reason: String, kind: FailureKind) -> Self {
        Self {
            address,
            reason,
            kind,
            transcript: None,
            transcript_path: None,
        }
    }
}

/// Turns an SSH failure into a kind, asking the network where the error alone
/// cannot tell.
///
/// A dropped SYN and a host that is switched off both surface as
/// `ConnectTimeout`, and those are very different things to an operator. One
/// ping settles it — and only on the failure path, so a crawl that succeeds
/// pays nothing for this.
async fn classify_failure(error: &crate::ssh::SshError, address: &str) -> FailureKind {
    use crate::ssh::SshError;
    match error {
        // Shown as a login that was not taken: the account of the run says
        // in the error's own words that no password was sent.
        SshError::AuthFailed { .. } | SshError::NoPasswordLogin { .. } => FailureKind::AuthRejected,
        SshError::EnableRefused { .. } => FailureKind::EnableRefused,
        SshError::EnableMissing { .. } => FailureKind::EnableMissing,
        SshError::AuthTimeout { .. } => FailureKind::AuthTimedOut,
        SshError::NoPrompt { .. } => FailureKind::NoPrompt,
        // The login was taken and no prompt came: no command was running.
        e if e.timed_out_logging_in() => FailureKind::NoPrompt,
        SshError::HostKeyChanged(_) => FailureKind::HostKeyChanged,
        // A command not sent because one before it had not ended: the
        // device stopped answering in time, which is the same failure.
        SshError::CommandTimeout { .. } | SshError::StillAnswering { .. } => {
            FailureKind::CommandTimedOut
        }
        SshError::OutputTooLarge { .. } => FailureKind::OutputTooLarge,
        SshError::Connect { source, .. }
            if source.kind() == std::io::ErrorKind::ConnectionRefused =>
        {
            FailureKind::Refused
        }
        SshError::ConnectTimeout { .. } | SshError::Connect { .. } => {
            if answers_ping(address).await {
                FailureKind::ReachableNoSsh
            } else {
                FailureKind::Unreachable
            }
        }
        // The device hung up part-way through an answer: the session is
        // gone, as when the transport fails under it.
        SshError::Protocol { .. } | SshError::ClosedMidCommand { .. } => FailureKind::Other,
        // Only a session engine's handshake says this; a crawl's own
        // session keeps the protocol's error, which is the arm above.
        SshError::KeyExchange { .. } => FailureKind::Other,
        SshError::WindowsHost { .. } => FailureKind::WindowsHost,
        SshError::ServerHost { .. } => FailureKind::ServerHost,
        // Only a session engine's handshake bounds these; the device
        // answered on the port and then went quiet.
        SshError::Unanswered { .. } => FailureKind::ReachableNoSsh,
        // A hop that did not land. The device before it answered; the
        // one we were reaching for did not become reachable through it.
        SshError::Hop { reason, .. } if reason.contains("reject") => FailureKind::AuthRejected,
        SshError::Hop { .. } => FailureKind::ReachableNoSsh,
    }
}

/// Whether an address answers ICMP. Never an error: a machine that cannot
/// send a ping at all simply learns nothing extra here.
async fn answers_ping(address: &str) -> bool {
    let Ok(target) = corelens_probe::validate::parse_target(address) else {
        return false;
    };
    matches!(
        corelens_probe::icmp::ping_once(&target, 1_500).await,
        Ok(p) if p.outcome.is_success()
    )
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CrawlEvent {
    Started {
        seed: String,
    },
    /// Mirrors SshProgress so the UI has one stream to watch, including the
    /// "approve the push on your phone" message. Named rather than flattened:
    /// the progress has a `kind` of its own, and flattening wrote
    /// the key twice, so the interface never saw an `ssh` event.
    Ssh {
        progress: SshProgress,
    },
    Reached(Box<CrawledDevice>),
    /// Seen as a neighbour but not visited: filtered out, no address, or a
    /// class the crawl does not walk into.
    Skipped {
        name: String,
        reason: String,
    },
    /// Named for the same reason as `Ssh`: a failure has a `kind`.
    Failed {
        failure: CrawlFailure,
    },
    /// A device is waiting its turn.
    Queued {
        address: String,
        hops: usize,
    },
    /// A device is being dialled now.
    Visiting {
        address: String,
        hops: usize,
    },
    /// A device did not answer and will be tried again shortly.
    Retrying {
        address: String,
        attempt: u32,
    },
    /// One ticked subnet has been swept for the login port.
    Scanned {
        subnet: String,
        tried: u32,
        answered: usize,
    },
    Finished {
        reached: usize,
        failed: usize,
        cancelled: bool,
    },
}

/// What a crawl found.
#[derive(Debug, Default)]
pub struct CrawlResult {
    pub devices: Vec<CrawledDevice>,
    pub failures: Vec<CrawlFailure>,
    /// Neighbours seen but never visited — access points, phones, anything
    /// outside the subnet filter. Still worth drawing.
    pub not_visited: Vec<Neighbor>,
    pub cancelled: bool,
    /// The host keys this crawl met for the first time and now
    /// trusts. A finding, so that day-one trust is visible afterwards.
    pub first_seen_keys: Vec<FirstSeenKey>,
    /// Where the replies went and how many, when a capture was asked for.
    pub support_capture: Option<crate::support::Summary>,
}

/// One host key trusted on first contact during a crawl.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstSeenKey {
    pub host: String,
    pub port: u16,
    pub fingerprint: String,
}

/// Everything one device contributes, so the visiting step is independent of
/// the scheduling step and can be tested on its own.
struct Visit {
    /// The platform family the device answered as, which decides how it
    /// would be asked to reach the next device.
    family: crate::dialect::Family,
    /// Whose ssh client it has, for whether that takes the run's port.
    client: crate::hop::SshClient,
    device: CrawledDevice,
    neighbors: Vec<Neighbor>,
    /// Every address each MAC in its ARP table answered for, so a
    /// neighbour another device heard with no address can be found here.
    arp: HashMap<String, Vec<std::net::Ipv4Addr>>,
    /// The MACs among `arp` whose addresses came from a forwarding table
    /// that lists them, where the device's ARP table had none for them.
    arp_from_mac_table: HashSet<String>,
    /// The gateway addresses it shares with other routers and answers for:
    /// addresses of its own that none of its interfaces is listed with.
    shares: Vec<std::net::Ipv4Addr>,
    /// Devices this one described well enough to place on a diagram, without
    /// the crawl ever connecting to them.
    reported: Vec<CrawledDevice>,
}

/// How to reach a device's command line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transport {
    /// SSH only. The default, and the only one that protects anything.
    #[default]
    Ssh,
    /// Telnet only, for equipment that offers nothing else.
    Telnet,
    /// SSH, then telnet if nothing is listening. Never after a *rejected*
    /// password: the account exists and the credentials are wrong, and
    /// sending them again in clear text would be worse than failing.
    SshThenTelnet,
}

impl Transport {
    /// The port telnet is dialled on in a run whose login port is `port`: a
    /// run over telnet alone goes to the port it was given, unless that is
    /// SSH's own, and telnet after SSH goes to telnet's. The rule a backup
    /// has.
    pub fn telnet_port(self, port: u16) -> u16 {
        if self == Transport::Telnet && port != 22 {
            port
        } else {
            23
        }
    }

    /// The ports a device of the run may be logged in to on, each once: what
    /// a sweep of a subnet looks for.
    pub fn login_ports(self, port: u16) -> Vec<u16> {
        let telnet = self.telnet_port(port);
        match self {
            Transport::Ssh => vec![port],
            Transport::Telnet => vec![telnet],
            Transport::SshThenTelnet if telnet == port => vec![port],
            Transport::SshThenTelnet => vec![port, telnet],
        }
    }
}

/// A command-line session, however it was reached.
///
/// The parsers, the prompt handling and the command set are the same either
/// way; only the bytes underneath differ.
enum Session {
    Ssh(Box<Device>),
    Telnet(Box<crate::telnet::TelnetDevice>),
}

impl Session {
    async fn run(&mut self, command: &str) -> Result<String, SshError> {
        match self {
            Session::Ssh(d) => d.run(command).await,
            Session::Telnet(d) => d.run(command).await,
        }
    }

    async fn escalate(
        &mut self,
        password: Option<&Secret>,
    ) -> Result<crate::ssh::Escalated, SshError> {
        match self {
            Session::Ssh(d) => d.escalate(password).await,
            Session::Telnet(d) => d.escalate(password).await,
        }
    }

    fn hostname(&self) -> &str {
        match self {
            Session::Ssh(d) => d.hostname(),
            Session::Telnet(d) => d.hostname(),
        }
    }

    async fn close(self) {
        match self {
            Session::Ssh(d) => d.close().await,
            Session::Telnet(d) => d.close().await,
        }
    }
}

/// The two logins a hop is made with: the run's own for the devices on the
/// way, and the first the target is to be offered for the target itself.
fn hop_logins<'a>(
    run: &'a [Credentials],
    order: &[&'a Credentials],
) -> (&'a Credentials, &'a Credentials) {
    let way = run.first().expect("a crawl always has its run credentials");
    (way, order.first().copied().unwrap_or(way))
}

/// Reach `target` by logging in to the first device in `chain`
/// directly, then running that device's own `ssh` to the next, hop by hop,
/// and finally into `target`. The run's own login (`run`) is used for the
/// devices on the way, and `last` for the target: the first login the
/// target is to be offered, which is one a rule gives it when a rule names
/// it. The first of the target's logins used to be used the whole way, so a
/// login bound to the target was offered to the seed and to every device
/// between, which refused it. The intermediate devices are never written
/// to. On any hop that does not land, the error names the pair it failed
/// between.
async fn hop_through(
    chain: &[HopLink],
    target: &str,
    run: &Credentials,
    last: &Credentials,
    options: &CrawlOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    tx: &mpsc::Sender<SshProgress>,
) -> Result<Session, Missed> {
    let on_the_way = |error| Missed {
        error: Box::new(error),
        key_of_the_device: false,
    };
    let mut device = Device::connect(
        &chain[0].address,
        run,
        options.ssh.clone(),
        Arc::clone(&store),
        Some(tx.clone()),
    )
    .await
    .map_err(on_the_way)?;
    // Each device in the chain issues the `ssh` to the one after it; the last
    // issues it to the target.
    let port = options.ssh.port;
    let targets = chain[1..]
        .iter()
        .map(|link| (link.address.as_str(), run))
        .chain([(target, last)]);
    for (at, (issuer, (next, cred))) in chain.iter().zip(targets).enumerate() {
        let landed = device
            .hop_typing(
                issuer.command_to(&cred.username, next, port),
                port,
                &cred.username,
                next,
                &cred.password,
                Some(tx),
            )
            .await
            .map_err(|error| Missed {
                key_of_the_device: at + 1 == chain.len()
                    && matches!(error, SshError::HostKeyChanged(_)),
                error: Box::new(error),
            })?;
        if landed == crate::hop::HopPort::Usual {
            crate::say!(
                crate::debuglog::Area::Crawl,
                "{next}: nothing answered the hop from {} on this run's port {port}, so it went to port 22",
                issuer.address
            );
        }
    }
    Ok(Session::Ssh(Box::new(device)))
}

/// Why a device was not reached through the ones before it.
struct Missed {
    error: Box<SshError>,
    /// The device itself showed a key that is not the one remembered for
    /// it, so no other way to it is tried: the login would go to whatever
    /// showed the key.
    key_of_the_device: bool,
}

/// Opens a telnet session with the crawl's timeouts.
async fn telnet_session(
    address: &str,
    credentials: &Credentials,
    options: &CrawlOptions,
) -> Result<Session, SshError> {
    crate::telnet::TelnetDevice::connect(
        address,
        options.transport.telnet_port(options.ssh.port),
        credentials,
        options.ssh.connect_timeout,
        options.ssh.command_timeout,
    )
    .await
    .map(|d| Session::Telnet(Box::new(d)))
}

/// The default gateway to visit next, if it should be.
///
/// The crawl follows what CDP and LLDP report, and a firewall at the edge
/// usually speaks neither — so the device at the top of every diagram was the
/// one discovery never tried, although the switch's own default route had
/// just named its address. It is visited like a neighbour: within the hop
/// limit, inside the allowed subnets, and not already tried. Then SSH and each
/// SNMP credential are tried on it, like everything else.
#[cfg(test)]
fn gateway_to_visit<'a>(
    next_hop: Option<&'a str>,
    hops: usize,
    options: &CrawlOptions,
    tried: &HashSet<String>,
    seeds: &[String],
) -> Option<&'a str> {
    gateway_decision(next_hop, hops, options, tried, seeds).ok()
}

/// [`gateway_to_visit`] with its reason: the address to dial, or why it is
/// not dialled — `None` where there is nothing to say, because the device
/// has no default route or its next hop was tried already. One set of
/// rules, so the debug log's reason cannot drift from the decision.
fn gateway_decision<'a>(
    next_hop: Option<&'a str>,
    hops: usize,
    options: &CrawlOptions,
    tried: &HashSet<String>,
    seeds: &[String],
) -> Result<&'a str, Option<String>> {
    let hop = next_hop.map(str::trim).unwrap_or("");
    if hop.is_empty() || tried.contains(hop) {
        return Err(None);
    }
    // A public next hop is the provider's router, whatever the subnet limit
    // holds: a limit filled in from a firewall's connected networks names
    // its outside block too, and that was never a wish to offer the
    // provider a saved login. Only an address given as a seed was asked
    // for by name.
    if is_the_providers(hop, seeds) {
        return Err(Some(
            "a public address is the provider's router, which is not logged in to".into(),
        ));
    }
    if hops + 1 > options.max_hops {
        return Err(Some(format!(
            "it would be hop {}, past the limit of {}",
            hops + 1,
            options.max_hops
        )));
    }
    if options.filter.seeds_only {
        return Err(Some(crate::filter::NO_BOUNDARY_GIVEN.into()));
    }
    if !options.filter.allows_address(hop) {
        return Err(Some(
            "its address is outside the subnet limit, excluded, or not an IPv4 address".into(),
        ));
    }
    Ok(hop)
}

/// Whether a default route's next hop is a provider's router: a public
/// address that was not given as a seed.
pub fn is_the_providers(hop: &str, seeds: &[String]) -> bool {
    crate::filter::is_public_ip(hop) && !seeds.iter().any(|s| s.trim() == hop)
}

/// Crawls from a seed address.
///
/// Never returns an error: a crawl that dies because one device misbehaved is
/// worse than one that reports what it managed. Failures are in the result.
pub async fn crawl(
    seed: &str,
    credentials: Credentials,
    options: CrawlOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    events: mpsc::Sender<CrawlEvent>,
    cancel: CancellationToken,
) -> CrawlResult {
    crawl_from(
        &[seed.to_string()],
        credentials,
        options,
        store,
        events,
        cancel,
    )
    .await
}

/// Crawls from several seeds at once: each is queued at hop 0, and the
/// same visited sets stop two seeds in one network crawling it twice.
pub async fn crawl_from(
    seeds: &[String],
    credentials: Credentials,
    options: CrawlOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    events: mpsc::Sender<CrawlEvent>,
    cancel: CancellationToken,
) -> CrawlResult {
    let _ = events
        .send(CrawlEvent::Started {
            seed: seeds.join(", "),
        })
        .await;
    let began = std::time::Instant::now();
    // The gateway addresses the devices read so far share with other
    // routers, each with the device that answers for it.
    let mut shared: HashMap<String, (String, String)> = HashMap::new();
    // Every secret this run was given, so that none can reach the log
    // inside an error or a name somebody else worded.
    if crate::debuglog::is_on() {
        crate::debuglog::keep_out(
            std::iter::once(&credentials)
                .chain(&options.fallback_credentials)
                .chain(options.bindings.iter().filter_map(|b| b.ssh.as_ref()))
                .flat_map(|c| c.secrets())
                .chain(
                    options
                        .snmp
                        .iter()
                        .chain(options.bindings.iter().filter_map(|b| b.snmp.as_ref()))
                        .flat_map(|a| a.secrets()),
                ),
        );
    }
    crate::say!(
        crate::debuglog::Area::Crawl,
        "started from {} — at most {} hop(s) and {} device(s), {} at once, {}s per device; subnet limit: {}{}",
        seeds.join(", "),
        options.max_hops,
        options.max_devices,
        options.concurrency,
        options.per_host_timeout.as_secs(),
        if options.filter.subnets.is_empty() {
            "none".to_string()
        } else {
            options.filter.subnets.iter().map(|c| format!("{}/{}", c.network(), c.prefix())).collect::<Vec<_>>().join(", ")
        },
        if options.filter.follow_anywhere && !options.filter.subnets.is_empty() { ", neighbours followed beyond it" } else { "" },
    );

    let mut result = CrawlResult::default();
    // The ticked subnets are swept while the neighbours are walked;
    // what answered is queued once the neighbours run out.
    let mut sweep: Option<tokio::task::JoinHandle<Vec<crate::subnetscan::SubnetScan>>> =
        if options.scan_subnets.is_empty() {
            None
        } else {
            let subnets = options.scan_subnets.clone();
            let ports = options.transport.login_ports(options.ssh.port);
            let cancel = cancel.clone();
            Some(tokio::spawn(async move {
                crate::subnetscan::sweep_login_ports(
                    &subnets,
                    &ports,
                    crate::subnetscan::SCAN_TIMEOUT,
                    &cancel,
                )
                .await
            }))
        };
    // Each entry carries the chain of devices to hop through to
    // reach it — empty for a seed, which is reached directly.
    let empty_chain: Arc<Vec<HopLink>> = Arc::new(Vec::new());
    let mut queue: VecDeque<(String, usize, Arc<Vec<HopLink>>)> = VecDeque::new();
    for seed in seeds {
        queue.push_back((seed.clone(), 0, Arc::clone(&empty_chain)));
    }
    // The addresses dialled only because a scan found them answering.
    let mut swept: HashSet<String> = HashSet::new();

    // Two visited sets, because a device has two kinds of identity and both
    // cause duplicate work if ignored. Addresses stop us dialling the same
    // endpoint twice; names stop us crawling one device twice because it was
    // advertised under two addresses. A name is not a device, though: two
    // of one name are told apart by their serials and addresses (`Reached`).
    let mut tried_addresses: HashSet<String> = HashSet::new();
    let mut reached = crate::reached::Reached::default();
    let mut pending_neighbors: HashMap<String, Neighbor> = HashMap::new();
    // Every address each MAC answered for in the ARP tables read so far,
    // and the neighbours heard with no address that none of them has yet:
    // a layer-2 switch hears a neighbour its distribution switch's table
    // knows. Each is kept with who heard it, at what hop and through what
    // chain, so it is followed as if that device had named the address.
    let mut arp_book: std::collections::BTreeMap<String, Vec<std::net::Ipv4Addr>> =
        std::collections::BTreeMap::new();
    // The MACs in it that only a forwarding table gave an address.
    let mut only_forwarding: HashSet<String> = HashSet::new();
    let mut unresolved: Vec<Unresolved> = Vec::new();
    // What each box is, as the devices read so far have said, and the
    // neighbours heard at an address by a device that could not say what
    // they are: each waits for something that does, as the ones above wait
    // for an address. And what was heard through another switch, with who
    // heard it, which no device's own list keeps.
    let mut kinds = crate::knownkind::Kinds::default();
    let mut unclassified: Vec<Unresolved> = Vec::new();
    let mut heard_through: Vec<(String, Neighbor)> = Vec::new();

    // Serialising authentication is the whole answer to "pause for Duo before
    // moving to the next device". Only the login is serialised, because that
    // is where the push happens.
    let auth_gate = Arc::new(Mutex::new(()));
    let serialise = Arc::new(std::sync::atomic::AtomicBool::new(options.second_factor));

    // Visits run side by side, up to `concurrency`, each under the
    // per-device time limit and retried when nothing answered. The shared
    // state — the queue and the visited sets — is only touched here, between
    // visits, so no two visits can decide the same thing at once.
    let credentials = Arc::new(credentials);
    let options = Arc::new(options);
    let at_once = options.concurrency.max(1);
    let mut running: tokio::task::JoinSet<Dispatched> = tokio::task::JoinSet::new();
    let mut dispatched = 0usize;
    // Which dispatch each reached device came from, so the result lists them in
    // the order they were started rather than the order they happened to
    // finish, and one run reads the same as the next.
    let mut order_of: HashMap<String, usize> = HashMap::new();

    // The addresses queued because a default route named them and nothing
    // else has: no neighbour described them.
    let mut route_named: HashSet<String> = HashSet::new();
    // What each visit under way holds that outlasts the run being stopped
    // under it, by its dispatch.
    let mut in_flight: HashMap<usize, InFlight> = HashMap::new();

    // What has been announced as waiting, so each is announced once.
    let mut announced: HashSet<String> = HashSet::new();
    loop {
        for (address, hops, _) in &queue {
            if !tried_addresses.contains(address) && announced.insert(address.clone()) {
                let _ = events
                    .send(CrawlEvent::Queued {
                        address: address.clone(),
                        hops: *hops,
                    })
                    .await;
            }
        }
        while running.len() < at_once && !cancel.is_cancelled() {
            let Some((address, hops, chain)) = queue.pop_front() else {
                break;
            };
            if result.devices.len() + running.len() >= options.max_devices {
                crate::say!(
                    crate::debuglog::Area::Crawl,
                    "stopped at the {} device limit with {} still queued",
                    options.max_devices,
                    queue.len(),
                );
                let _ = events
                    .send(CrawlEvent::Skipped {
                        name: address.clone(),
                        reason: format!("stopped at the {} device limit", options.max_devices),
                    })
                    .await;
                queue.clear();
                break;
            }
            if !tried_addresses.insert(address.clone()) {
                continue;
            }
            // What a neighbour already said about this address: its name and
            // platform decide which bound credentials apply, and
            // SNMP falls back on its class.
            let known = pending_neighbors
                .values()
                .find(|n| n.addresses.iter().any(|a| a.ip == address))
                .cloned();
            crate::say!(
                crate::debuglog::Area::Crawl,
                "{address} at {hops} hop(s){}",
                match &known {
                    Some(n) => format!(", known from a neighbour as {:?}", n.short_name),
                    None => String::new(),
                },
            );
            let _ = events
                .send(CrawlEvent::Visiting {
                    address: address.clone(),
                    hops,
                })
                .await;
            // A gateway only a route named is an address and nothing more:
            // no name, no class, no word that anything there takes a login.
            // One connection try says whether it does.
            let route_only = known.is_none() && route_named.contains(&address);
            let retries = if route_only { 0 } else { options.retries };
            // How the address came to be dialled, and whether anything
            // heard says a network device is there: what decides whether an
            // SNMP login may follow a session that could not be opened.
            let origin = if seeds.contains(&address) {
                Origin::Named
            } else if swept.contains(&address) {
                Origin::Swept
            } else {
                Origin::Followed
            };
            let identified = known.as_ref().is_some_and(|n| {
                n.class.is_infrastructure() || n.class == DeviceClass::AccessPoint
            });
            let held: HeldSlot = Arc::default();
            let job = VisitJob {
                address: address.clone(),
                known: known.clone(),
                hops,
                chain: Arc::clone(&chain),
                credentials: Arc::clone(&credentials),
                options: Arc::clone(&options),
                store: Arc::clone(&store),
                events: events.clone(),
                auth_gate: Arc::clone(&auth_gate),
                serialise: Arc::clone(&serialise),
                retries,
                held: Arc::clone(&held),
                ssh_answered: Arc::default(),
                origin,
                identified,
                route_only,
                ask_server: origin != Origin::Named
                    && known.as_ref().is_none_or(|n| !n.class.is_infrastructure())
                    && !options.filter.logs_into(DeviceClass::Server),
            };
            let index = dispatched;
            dispatched += 1;
            in_flight.insert(
                index,
                InFlight {
                    address: address.clone(),
                    hops,
                    known,
                    held,
                },
            );
            // Boxed deliberately. Every awaited call inside `visit` — the SSH
            // handshake, the command reads, the SNMP fallback — is inlined
            // into one state machine, and it grew past the stack a thread is
            // given; the symptom was a stack overflow in an unrelated test.
            let chain_for_children = Arc::clone(&chain);
            running.spawn(async move {
                (
                    index,
                    address,
                    hops,
                    chain_for_children,
                    Box::pin(job.run()).await,
                )
            });
        }

        if running.is_empty() {
            if cancel.is_cancelled() {
                result.cancelled = true;
                if let Some(s) = sweep.take() {
                    s.abort();
                }
                break;
            }
            // The neighbours have run out; now what the scan found.
            if let Some(handle) = sweep.take() {
                let scans = tokio::select! {
                    _ = cancel.cancelled() => {
                        result.cancelled = true;
                        break;
                    }
                    s = handle => s.unwrap_or_default(),
                };
                let mut added = 0usize;
                for scan in &scans {
                    crate::say!(
                        crate::debuglog::Area::Crawl,
                        "{}",
                        crate::subnetscan::describe(
                            scan,
                            &options.transport.login_ports(options.ssh.port)
                        )
                    );
                    let _ = events
                        .send(CrawlEvent::Scanned {
                            subnet: scan.subnet.clone(),
                            tried: scan.tried,
                            answered: scan.answered.len(),
                        })
                        .await;
                    for a in &scan.answered {
                        if !tried_addresses.contains(a) && !queue.iter().any(|(q, _, _)| q == a) {
                            queue.push_back((a.clone(), 0, Arc::clone(&empty_chain)));
                            swept.insert(a.clone());
                            added += 1;
                        }
                    }
                }
                crate::say!(
                    crate::debuglog::Area::Crawl,
                    "the scan adds {added} address(es) no neighbour led to"
                );
                if added > 0 {
                    continue;
                }
            }
            break;
        }

        let joined = tokio::select! {
            // Stop is looked at first: a run that was stopped as a visit
            // ended takes the one way out of here every time.
            biased;
            _ = cancel.cancelled() => {
                // Stop now, not after the slowest device: nothing half-read
                // from a login that was cut off is reported. What a visit
                // had already settled is kept: a device whose reading had
                // finished is that device, whole; a login that had failed
                // is a failure; and a device SNMP had identified is that
                // device, with the tables read by then.
                running.abort_all();
                let mut kept: Vec<(usize, Option<CrawledDevice>, Option<CrawlFailure>)> =
                    Vec::new();
                let mut read: Vec<(usize, Box<Visit>)> = Vec::new();
                // The visits end at their next step; one that had finished
                // hands over what it finished with.
                let _ = tokio::time::timeout(Duration::from_secs(1), async {
                    while let Some(done) = running.join_next().await {
                        let Ok((index, _, _, _, outcome)) = done else {
                            continue;
                        };
                        in_flight.remove(&index);
                        match outcome {
                            Outcome::Failed(failure) => kept.push((index, None, Some(failure))),
                            Outcome::Snmp { device, failure } => {
                                kept.push((index, Some(*device), Some(failure)))
                            }
                            Outcome::Visited(visit) => read.push((index, visit)),
                        }
                    }
                })
                .await;
                // A device read to the end before the visits were ended:
                // on the result as it would have been a moment earlier,
                // with the devices it described and what it heard. Nothing
                // it names is followed.
                read.sort_by_key(|(index, _)| *index);
                for (index, visit) in read {
                    let visit = *visit;
                    if !reached.insert(
                        &visit.device.hostname,
                        visit.device.serial.as_deref(),
                        own_addresses(&visit.device),
                    ) {
                        continue;
                    }
                    crate::say!(
                        crate::debuglog::Area::Crawl,
                        "{}: the run was stopped as its reading finished; kept as {}, {} neighbour(s)",
                        visit.device.address,
                        visit.device.hostname,
                        visit.neighbors.len(),
                    );
                    let own = visit.device.neighbors.len() + visit.device.details.managed.len();
                    for through in visit.neighbors.iter().skip(own) {
                        heard_through.push((visit.device.hostname.clone(), through.clone()));
                    }
                    for neighbor in &visit.neighbors {
                        let key = pending_key(&pending_neighbors, neighbor);
                        pending_neighbors
                            .entry(key)
                            .or_insert_with(|| neighbor.clone());
                    }
                    add_to_arp_book(&mut arp_book, &mut only_forwarding, &visit);
                    note_shared(&mut shared, &visit);
                    let _ = events
                        .send(CrawlEvent::Reached(Box::new(visit.device.clone())))
                        .await;
                    order_of.insert(visit.device.hostname.clone(), index);
                    result.devices.push(visit.device);
                    for reported in visit.reported {
                        if !reached.insert(
                            &reported.hostname,
                            reported.serial.as_deref(),
                            own_addresses(&reported),
                        ) {
                            continue;
                        }
                        for neighbor in &reported.neighbors {
                            let key = pending_key(&pending_neighbors, neighbor);
                            pending_neighbors
                                .entry(key)
                                .or_insert_with(|| neighbor.clone());
                        }
                        let _ = events
                            .send(CrawlEvent::Reached(Box::new(reported.clone())))
                            .await;
                        order_of.insert(reported.hostname.clone(), index);
                        result.devices.push(reported);
                    }
                }
                for (index, visit) in in_flight.drain() {
                    let held = visit
                        .held
                        .lock()
                        .map(|mut h| std::mem::take(&mut *h))
                        .unwrap_or_default();
                    let read = held.read;
                    let device = held.identity.and_then(|identity| {
                        device_from_snmp(
                            &visit.address,
                            visit.hops,
                            identity,
                            held.topology,
                            &HashMap::new(),
                            visit.known.as_ref(),
                        )
                    });
                    // Kept from a reading the stop cut: it says so, and
                    // what had not been read by then.
                    let device = device.map(|mut d| {
                        d.details.incomplete = read.incomplete(IncompleteReason::Stopped);
                        d
                    });
                    if device.is_some() || held.failure.is_some() {
                        kept.push((index, device, held.failure));
                    }
                }
                kept.sort_by_key(|(index, _, _)| *index);
                for (index, device, failure) in kept {
                    let device = device.filter(|d| {
                        reached.insert(&d.hostname, d.serial.as_deref(), own_addresses(d))
                    });
                    match (device, failure) {
                        (Some(device), _) => {
                            crate::say!(
                                crate::debuglog::Area::Crawl,
                                "{}: the run was stopped while it was being read over SNMP — kept as {} with what was read by then, {} neighbour(s)",
                                device.address,
                                device.hostname,
                                device.neighbors.len(),
                            );
                            for neighbor in &device.neighbors {
                                let key = pending_key(&pending_neighbors, neighbor);
                                pending_neighbors
                                    .entry(key)
                                    .or_insert_with(|| neighbor.clone());
                            }
                            let _ = events.send(CrawlEvent::Reached(Box::new(device.clone()))).await;
                            order_of.insert(device.hostname.clone(), index);
                            result.devices.push(device);
                        }
                        (None, Some(failure)) => {
                            let _ = events
                                .send(CrawlEvent::Failed {
                                    failure: failure.clone(),
                                })
                                .await;
                            result.failures.push(failure);
                        }
                        (None, None) => {}
                    }
                }
                result.cancelled = true;
                break;
            }
            joined = running.join_next() => joined,
        };
        let Some(Ok((index, _address, hops, reached_via, outcome))) = joined else {
            continue;
        };
        in_flight.remove(&index);

        match outcome {
            Outcome::Failed(failure) => {
                let _ = events
                    .send(CrawlEvent::Failed {
                        failure: failure.clone(),
                    })
                    .await;
                result.failures.push(failure);
            }
            Outcome::Snmp { device, failure } => {
                if !reached.insert(
                    &device.hostname,
                    device.serial.as_deref(),
                    own_addresses(&device),
                ) {
                    crate::say!(
                        crate::debuglog::Area::Crawl,
                        "{}: identified over SNMP as {}, which was already reached — counted as a failure of its own address",
                        device.address,
                        device.hostname,
                    );
                    let _ = events
                        .send(CrawlEvent::Failed {
                            failure: failure.clone(),
                        })
                        .await;
                    result.failures.push(failure);
                    continue;
                }
                crate::say!(
                    crate::debuglog::Area::Crawl,
                    "{}: reached over SNMP instead, as {} ({:?}), {} neighbour(s)",
                    device.address,
                    device.hostname,
                    device.class,
                    device.neighbors.len(),
                );
                // A device reached over SNMP reports its LLDP
                // neighbours, and they are followed like any other device's,
                // within the same limits.
                // A device reached only over SNMP cannot be an SSH hop, so
                // its neighbours are reached directly.
                kinds.note_device(&device);
                for neighbor in &device.neighbors {
                    let mut neighbor = neighbor.clone();
                    settle_kind(&kinds, &mut neighbor, &device.hostname);
                    let key = pending_key(&pending_neighbors, &neighbor);
                    pending_neighbors
                        .entry(key)
                        .or_insert_with(|| neighbor.clone());
                    if let Some(next) = next_to_follow(
                        &neighbor,
                        &device.hostname,
                        hops,
                        &options,
                        &reached,
                        &tried_addresses,
                    ) {
                        queue.push_back((next.to_string(), hops + 1, Arc::clone(&empty_chain)));
                    }
                    if waits_to_be_classed(&neighbor) {
                        unclassified.push((
                            neighbor,
                            device.hostname.clone(),
                            device.address.clone(),
                            hops,
                            Arc::clone(&empty_chain),
                        ));
                    }
                }
                follow_the_newly_classed(
                    &mut unclassified,
                    &kinds,
                    &mut pending_neighbors,
                    &mut queue,
                    &options,
                    &reached,
                    &tried_addresses,
                );
                let _ = events.send(CrawlEvent::Reached(device.clone())).await;
                order_of.insert(device.hostname.clone(), index);
                result.devices.push(*device);
            }
            Outcome::Visited(mut visit) => {
                // The same device reached by a second address: record nothing
                // new, and above all do not crawl its neighbours again.
                // Another device of the same name is not the same device: its
                // serial names a different chassis and it shares no address
                // with the one already reached.
                if !reached.insert(
                    &visit.device.hostname,
                    visit.device.serial.as_deref(),
                    own_addresses(&visit.device),
                ) {
                    crate::say!(
                        crate::debuglog::Area::Crawl,
                        "{}: this is {} again, already reached by another address — its neighbours are not crawled twice",
                        visit.device.address,
                        visit.device.hostname,
                    );
                    continue;
                }
                crate::say!(
                    crate::debuglog::Area::Crawl,
                    "{}: reached as {} ({:?}{}) over {} — {} neighbour(s), {} attached device(s), {} port-channel(s){}",
                    visit.device.address,
                    visit.device.hostname,
                    visit.device.class,
                    visit.device.platform.as_deref().map(|p| format!(", {p}")).unwrap_or_default(),
                    format!("{:?}", visit.device.reached_by).to_ascii_uppercase(),
                    visit.neighbors.len(),
                    visit.device.attached.len(),
                    visit.device.port_channels.len(),
                    visit
                        .device
                        .default_next_hop
                        .as_deref()
                        .map(|g| format!(", default route via {g}"))
                        .unwrap_or_default(),
                );

                for address in &visit.device.addresses {
                    tried_addresses.insert(address.ip.clone());
                }

                // The chain to reach anything behind this device —
                // the chain that reached it, plus a hop through it, when the
                // run hops and this device has an ssh client form. A device
                // with none (a wireless controller) leaves its neighbours to
                // be reached directly.
                let child_chain: Arc<Vec<HopLink>> = if options.reach.hops_through_devices() {
                    match crate::dialect::hop_dialect_for(visit.family) {
                        Some(dialect) => {
                            let mut c = (*reached_via).clone();
                            c.push(HopLink {
                                address: visit.device.address.clone(),
                                dialect,
                                client: visit.client,
                            });
                            Arc::new(c)
                        }
                        None => Arc::clone(&empty_chain),
                    }
                } else {
                    Arc::clone(&empty_chain)
                };

                // What this device is, what it lists and what it heard say
                // what some neighbour is that its own hearer could not; and
                // a neighbour this device could not class may be known
                // already.
                kinds.note_device(&visit.device);
                let own = visit.device.neighbors.len() + visit.device.details.managed.len();
                for through in visit.neighbors.iter().skip(own) {
                    kinds.note_heard(through, &visit.device.hostname);
                    heard_through.push((visit.device.hostname.clone(), through.clone()));
                }
                let hearer = visit.device.hostname.clone();
                for neighbor in &mut visit.neighbors {
                    settle_kind(&kinds, neighbor, &hearer);
                }
                for neighbor in &mut visit.device.neighbors {
                    kinds.settle(neighbor, &hearer);
                }
                for neighbor in &visit.neighbors {
                    let key = pending_key(&pending_neighbors, neighbor);
                    pending_neighbors
                        .entry(key)
                        .or_insert_with(|| neighbor.clone());
                    // What this device described in full is on the result
                    // already, as its controller's word: it takes no login
                    // of its own, and its place in the controller's list is
                    // no reason to offer it one.
                    if visit
                        .reported
                        .iter()
                        .any(|described| described.hostname == neighbor.short_name)
                    {
                        continue;
                    }
                    if let Some(next) = next_to_follow(
                        neighbor,
                        &visit.device.hostname,
                        hops,
                        &options,
                        &reached,
                        &tried_addresses,
                    ) {
                        queue.push_back((next.to_string(), hops + 1, Arc::clone(&child_chain)));
                    }
                    if waits_to_be_classed(neighbor) {
                        unclassified.push((
                            neighbor.clone(),
                            visit.device.hostname.clone(),
                            visit.device.address.clone(),
                            hops,
                            Arc::clone(&child_chain),
                        ));
                    }
                }

                // The way out, which no neighbour table names. Where the
                // default route has several next hops the first is the one
                // followed; the others are drawn and not logged in to.
                match gateway_decision(
                    visit.device.default_next_hop.as_deref(),
                    hops,
                    &options,
                    &tried_addresses,
                    seeds,
                ) {
                    Ok(gateway) => {
                        crate::say!(
                            crate::debuglog::Area::Crawl,
                            "{}: following the default route to {gateway}, hop {}",
                            visit.device.hostname,
                            hops + 1,
                        );
                        if !seeds.iter().any(|s| s.trim() == gateway) {
                            route_named.insert(gateway.to_string());
                        }
                        queue.push_back((gateway.to_string(), hops + 1, Arc::clone(&child_chain)));
                    }
                    Err(Some(why)) => {
                        let gateway = visit
                            .device
                            .default_next_hop
                            .as_deref()
                            .unwrap_or("")
                            .trim();
                        crate::say!(
                            crate::debuglog::Area::Crawl,
                            "{}: not following the default route to {gateway} — {why}",
                            visit.device.hostname,
                        );
                    }
                    Err(None) => {}
                }

                // A neighbour this device heard with no address that no ARP
                // table had: waiting for one that does. Then every waiting
                // neighbour is looked up again in what this device's table adds.
                for neighbor in visit.neighbors.iter().filter(|n| {
                    n.addresses.is_empty()
                        && [n.chassis_id.as_deref(), n.peer_mac.as_deref()]
                            .into_iter()
                            .flatten()
                            .any(|m| crate::arp::normalise_mac(m).is_some())
                }) {
                    unresolved.push((
                        neighbor.clone(),
                        visit.device.hostname.clone(),
                        visit.device.address.clone(),
                        hops,
                        Arc::clone(&child_chain),
                    ));
                }
                add_to_arp_book(&mut arp_book, &mut only_forwarding, &visit);
                note_shared(&mut shared, &visit);
                let mut waiting = Vec::new();
                for (mut neighbor, from, from_address, at, chain) in std::mem::take(&mut unresolved)
                {
                    let filled = fill_from_arp(
                        std::slice::from_mut(&mut neighbor),
                        |m| {
                            arp_book
                                .get(m)
                                .cloned()
                                .map(|ips| (ips, table_of(&only_forwarding, m)))
                        },
                        from_address.parse().ok(),
                        |ip| options.filter.allows_address(&ip.to_string()),
                    );
                    if filled == 0 {
                        waiting.push((neighbor, from, from_address, at, chain));
                        continue;
                    }
                    crate::say!(
                        crate::debuglog::Area::Crawl,
                        "{from}: {} advertised no address; another device's ARP table has it at {}",
                        neighbor.short_name,
                        neighbor.address().unwrap_or(""),
                    );
                    settle_kind(&kinds, &mut neighbor, &from);
                    let key = pending_key(&pending_neighbors, &neighbor);
                    pending_neighbors.insert(key, neighbor.clone());
                    if let Some(next) =
                        next_to_follow(&neighbor, &from, at, &options, &reached, &tried_addresses)
                    {
                        queue.push_back((next.to_string(), at + 1, Arc::clone(&chain)));
                    }
                    if waits_to_be_classed(&neighbor) {
                        unclassified.push((neighbor, from, from_address, at, chain));
                    }
                }
                unresolved = waiting;

                let _ = events
                    .send(CrawlEvent::Reached(Box::new(visit.device.clone())))
                    .await;
                order_of.insert(visit.device.hostname.clone(), index);
                let describer = visit.device.hostname.clone();
                result.devices.push(visit.device);

                // Devices described by the one just visited. They are not
                // queued for connection: nobody asked to log into an access
                // point, and trying would put failed authentications in a
                // security log for no gain.
                for reported in visit.reported {
                    if !reached.insert(
                        &reported.hostname,
                        reported.serial.as_deref(),
                        own_addresses(&reported),
                    ) {
                        continue;
                    }
                    crate::say!(
                        crate::debuglog::Area::Crawl,
                        "{}: described by {describer} rather than logged into ({:?})",
                        reported.hostname,
                        reported.class,
                    );
                    kinds.note_device(&reported);
                    // The device itself is not logged in to, but what its
                    // own wired port names (the switch an access point is
                    // plugged into) is followed as any neighbour is, one
                    // hop past the device that described it.
                    for neighbor in &reported.neighbors {
                        let key = pending_key(&pending_neighbors, neighbor);
                        pending_neighbors
                            .entry(key)
                            .or_insert_with(|| neighbor.clone());
                        if let Some(next) = next_to_follow(
                            neighbor,
                            &reported.hostname,
                            hops + 1,
                            &options,
                            &reached,
                            &tried_addresses,
                        ) {
                            queue.push_back((next.to_string(), hops + 2, Arc::clone(&child_chain)));
                        }
                    }
                    let _ = events
                        .send(CrawlEvent::Reached(Box::new(reported.clone())))
                        .await;
                    order_of.insert(reported.hostname.clone(), index);
                    result.devices.push(reported);
                }
                // Whoever waited for something to say what it is may have
                // been told by this device, or by one it described.
                follow_the_newly_classed(
                    &mut unclassified,
                    &kinds,
                    &mut pending_neighbors,
                    &mut queue,
                    &options,
                    &reached,
                    &tried_addresses,
                );
            }
        }
    }
    result
        .devices
        .sort_by_key(|d| order_of.get(&d.hostname).copied().unwrap_or(usize::MAX));

    // Two reached devices on one /30 or /31 are the ends of one
    // link, whether or not CDP or LLDP said so.
    let joined = crate::p2p::join_point_to_point(&mut result.devices);
    if joined > 0 {
        crate::say!(crate::debuglog::Area::Crawl, "{joined} point-to-point link(s) joined from shared /30 and /31 subnets that no neighbour protocol reported");
    }

    // Everything seen but not logged into, deliberately unfiltered.
    //
    // The filter's presentation half is *not* applied here. Discovery collects
    // and the user filters afterwards — that is the whole point of doing it in
    // two steps. Applying it now would silently drop the most interesting
    // findings: a switch just outside the subnet limit is a link leaving the
    // estate, which is something you want to see precisely because the crawl
    // would not dial it.
    // What the ARP tables read after a neighbour was heard can still give
    // it an address on the diagram, followed or not.
    for d in &mut result.devices {
        fill_from_arp(
            &mut d.neighbors,
            |m| {
                arp_book
                    .get(m)
                    .cloned()
                    .map(|ips| (ips, table_of(&only_forwarding, m)))
            },
            d.address.parse().ok(),
            |ip| options.filter.allows_address(&ip.to_string()),
        );
    }
    // Where each device's traffic leaves for a provider: on the diagram as
    // the way out, and listed with what was seen and not logged in to.
    for way_out in name_the_ways_out(&mut result.devices, seeds, &arp_book) {
        let key = pending_key(&pending_neighbors, &way_out);
        pending_neighbors.entry(key).or_insert(way_out);
    }
    for (address, of) in
        forget_failures_of_described_devices(&mut result.failures, &result.devices, &shared)
    {
        // Told as failed when nothing answered there; it is listed as what
        // it turned out to be.
        let _ = events
            .send(CrawlEvent::Skipped {
                name: address,
                reason: of,
            })
            .await;
    }
    // What each neighbour is, where the device that heard it could not say
    // and the rest of the run does: on every device's own list and among
    // what was seen and not logged in to. Read again from the whole result
    // in its final order, so one run says what the next does.
    let mut kinds = crate::knownkind::Kinds::default();
    for d in &result.devices {
        kinds.note_device(d);
    }
    heard_through.sort_by_key(|(by, _)| order_of.get(by).copied().unwrap_or(usize::MAX));
    for (by, n) in &heard_through {
        kinds.note_heard(n, by);
    }
    for d in &mut result.devices {
        for n in &mut d.neighbors {
            settle_kind(&kinds, n, &d.hostname);
        }
    }
    // And a device that was logged in to and named neither a model nor a
    // system the classifier knows is what a neighbour heard it say it is.
    for d in &mut result.devices {
        if d.class != DeviceClass::Unknown {
            continue;
        }
        let mut heard = as_heard(d);
        let Some(said) = kinds.settle(&mut heard, "") else {
            continue;
        };
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{}: its own replies do not say what it is; {}",
            d.hostname,
            said.describe(),
        );
        d.class = said.class;
        d.evidence.insert(
            "class".into(),
            Evidence::from_device("neighbour-report", &said.by),
        );
    }
    for n in pending_neighbors.values_mut() {
        kinds.settle(n, "");
    }
    name_the_far_ports(&mut result.devices);
    let mut pending: Vec<Neighbor> = pending_neighbors.into_values().collect();
    // What a neighbour runs, apart from the description that said it. Done
    // last: until here the description is what a neighbour was classed and
    // its login chosen by.
    for d in &mut result.devices {
        d.neighbors.iter_mut().for_each(give_the_version_apart);
        d.details
            .managed
            .iter_mut()
            .for_each(give_the_version_apart);
    }
    pending.iter_mut().for_each(give_the_version_apart);
    fill_from_arp(
        &mut pending,
        |m| {
            arp_book
                .get(m)
                .cloned()
                .map(|ips| (ips, table_of(&only_forwarding, m)))
        },
        None,
        |ip| options.filter.allows_address(&ip.to_string()),
    );
    result.not_visited = pending
        .into_iter()
        .filter(|n| !reached.already(&n.short_name, n.addresses.iter().map(|a| a.ip.as_str())))
        .collect();
    result
        .not_visited
        .sort_by(|a, b| a.short_name.cmp(&b.short_name));
    forget_known_devices_among_hosts(&mut result.devices, &result.not_visited);

    crate::say!(
        crate::debuglog::Area::Crawl,
        "{} after {}s — {} reached, {} failed, {} seen but not logged into",
        if result.cancelled {
            "stopped"
        } else {
            "finished"
        },
        began.elapsed().as_secs(),
        result.devices.len(),
        result.failures.len(),
        result.not_visited.len(),
    );
    for f in &result.failures {
        crate::say!(
            crate::debuglog::Area::Crawl,
            "  failed: {} as {:?}",
            f.address,
            f.kind
        );
    }
    let _ = events
        .send(CrawlEvent::Finished {
            reached: result.devices.len(),
            failed: result.failures.len(),
            cancelled: result.cancelled,
        })
        .await;
    // Every key this crawl trusted on first contact, as findings.
    if let Ok(mut keys) = store.lock() {
        result.first_seen_keys = keys
            .take_newly_seen()
            .into_iter()
            .map(|(host, port, fingerprint)| FirstSeenKey {
                host,
                port,
                fingerprint,
            })
            .collect();
    }
    result.support_capture = options.ssh.support_capture.as_ref().map(|c| c.summary());
    result
}

/// Every address a reached device is known by: the one it was dialled on,
/// the one it is managed on, and each of its interfaces'.
pub(crate) fn own_addresses(device: &CrawledDevice) -> impl Iterator<Item = &str> {
    [device.address.as_str(), device.probe_target.as_str()]
        .into_iter()
        .chain(device.addresses.iter().map(|a| a.ip.as_str()))
}

/// Whether a neighbour is followed and, in the debug log, why or why not.
///
/// The same rules the two outcome branches used to spell out separately, in
/// the same order, now in one place — so the decision and its explanation are
/// the same code. Every neighbour gets exactly one line: followed, or not and
/// why. A crawl that "missed" a device is almost always one that saw it and
/// declined, and until now the log could not tell those two apart.
fn next_to_follow<'a>(
    neighbor: &'a Neighbor,
    from: &str,
    hops: usize,
    options: &CrawlOptions,
    reached: &crate::reached::Reached,
    tried_addresses: &HashSet<String>,
) -> Option<&'a str> {
    let name = &neighbor.short_name;
    let why_not = if hops + 1 > options.max_hops {
        Some(format!(
            "it would be hop {}, past the limit of {}",
            hops + 1,
            options.max_hops
        ))
    } else if let Some(why) = options.filter.why_not_crawled(neighbor) {
        Some(why)
    } else if reached.already(name, neighbor.addresses.iter().map(|a| a.ip.as_str())) {
        // At an address the device of that name is known by. One of the
        // same name at another address is dialled: it may be a different
        // device, and what answers says.
        Some("already reached".to_string())
    } else {
        None
    };
    if let Some(why) = why_not {
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{from}: not following {name} — {why}"
        );
        return None;
    }
    let Some(next) = neighbor
        .probe_target(&options.address_preference)
        // Of several addresses, never a public one no subnet or range
        // lists: the login goes to one of the others.
        .filter(|preferred| !options.filter.is_unlisted_public(preferred))
        .or_else(|| {
            neighbor
                .addresses
                .iter()
                .map(|a| a.ip.as_str())
                .find(|ip| !options.filter.is_unlisted_public(ip))
        })
    else {
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{from}: not following {name} — none of its addresses suits the address preference",
        );
        return None;
    };
    if tried_addresses.contains(next) {
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{from}: not following {name} — {next} was already tried"
        );
        return None;
    }
    crate::say!(
        crate::debuglog::Area::Crawl,
        "{from}: following {name} at {next}, hop {}",
        hops + 1
    );
    Some(next)
}

/// Gives a neighbour the class the rest of the run knows it by, where its
/// own report had none, and says in the debug log what said so.
fn settle_kind(kinds: &crate::knownkind::Kinds, neighbor: &mut Neighbor, from: &str) {
    if let Some(said) = kinds.settle(neighbor, from) {
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{from}: its report of {} does not say what it is; {}",
            neighbor.short_name,
            said.describe(),
        );
    }
}

/// A reached device as a neighbour would report it, by its name, its
/// addresses and its MACs, to be looked up in what the others heard.
fn as_heard(d: &CrawledDevice) -> Neighbor {
    Neighbor {
        device_id: d.hostname.clone(),
        short_name: crate::cdp::short_name(&d.hostname),
        addresses: own_addresses(d)
            .map(|ip| DeviceAddress::management(ip.to_string()))
            .collect(),
        local_interface: None,
        remote_interface: None,
        platform: None,
        capabilities: Vec::new(),
        version: None,
        class: DeviceClass::Unknown,
        discovered_by: crate::types::Protocol::Lldp,
        serial: d.serial.clone(),
        vendor: None,
        chassis_id: own_macs(d).next(),
        peer_mac: None,
        address_source: None,
    }
}

/// Whether a neighbour could be followed if only something said what it
/// is: it has an address, and nothing has said yet.
fn waits_to_be_classed(neighbor: &Neighbor) -> bool {
    neighbor.class == DeviceClass::Unknown && !neighbor.addresses.is_empty()
}

/// Looks again at the neighbours nothing had classed, in what the devices
/// read since have said. One that is now known is followed as if the
/// device that heard it had said what it is, under the same rules as any
/// neighbour; the rest go on waiting.
fn follow_the_newly_classed(
    waiting: &mut Vec<Unresolved>,
    kinds: &crate::knownkind::Kinds,
    pending: &mut HashMap<String, Neighbor>,
    queue: &mut VecDeque<(String, usize, Arc<Vec<HopLink>>)>,
    options: &CrawlOptions,
    reached: &crate::reached::Reached,
    tried_addresses: &HashSet<String>,
) {
    for (mut neighbor, from, from_address, at, chain) in std::mem::take(waiting) {
        let Some(said) = kinds.settle(&mut neighbor, &from) else {
            waiting.push((neighbor, from, from_address, at, chain));
            continue;
        };
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{from}: its report of {} does not say what it is; {}",
            neighbor.short_name,
            said.describe(),
        );
        let key = pending_key(pending, &neighbor);
        pending.insert(key, neighbor.clone());
        if let Some(next) = next_to_follow(&neighbor, &from, at, options, reached, tried_addresses)
        {
            queue.push_back((next.to_string(), at + 1, chain));
        }
    }
}

/// What one visit came to.
enum Outcome {
    /// Boxed: a visit carries a whole device and its neighbours, and the
    /// other outcomes are small.
    Visited(Box<Visit>),
    /// SSH failed but SNMP identified it; the SSH failure is kept in case the
    /// device turns out to have been reached already under another address.
    Snmp {
        device: Box<CrawledDevice>,
        failure: CrawlFailure,
    },
    Failed(CrawlFailure),
}

/// Everything a visit needs, owned, so it can run beside others.
struct VisitJob {
    address: String,
    known: Option<Neighbor>,
    hops: usize,
    /// The devices to hop through to reach this one; empty = direct.
    chain: Arc<Vec<HopLink>>,
    credentials: Arc<Credentials>,
    options: Arc<CrawlOptions>,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    events: mpsc::Sender<CrawlEvent>,
    auth_gate: Arc<Mutex<()>>,
    serialise: Arc<std::sync::atomic::AtomicBool>,
    /// How many more times to try when nothing answered.
    retries: u32,
    /// Where what this visit has settled is put as it goes.
    held: HeldSlot,
    /// Set once this device's own SSH server has answered, and kept across
    /// every login and every retry of the visit.
    ssh_answered: Arc<std::sync::atomic::AtomicBool>,
    /// It may be a server, and this run logs in to none: its SSH server's
    /// version line is read before any login. Never for a target the person
    /// named, nor for one reached through another device.
    ask_server: bool,
    /// How the address came to be dialled.
    origin: Origin,
    /// Whether a neighbour described what is there as a network device.
    identified: bool,
    /// Whether the address is a gateway only a route named.
    route_only: bool,
}

/// How an address came to be dialled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// The person named it as a place to start.
    Named,
    /// A neighbour or a route led to it.
    Followed,
    /// It answered a scan of a ticked subnet, and nothing led to it.
    Swept,
}

/// Why no SNMP login is sent to an address no session could be opened to,
/// or `None` where one may be. The same rule the catalog collector applies.
///
/// A community goes in clear text and a v3 user is disclosed to whatever
/// answers, so a login is sent only where there is reason to think the
/// estate's own device is there: an address the person named, always;
/// never a public address that was only followed or scanned; and never a
/// scan's answer that nothing describes as a network device, which is as
/// likely a server or a workstation.
fn snmp_withheld(address: &str, origin: Origin, identified: bool) -> Option<String> {
    match origin {
        Origin::Named => None,
        _ if crate::filter::is_public_ip(address) => Some(format!(
            "{address} is outside the private ranges and was not named as a target"
        )),
        Origin::Swept if !identified => Some(format!(
            "{address} answered a scan and nothing heard says it is a network device"
        )),
        _ => None,
    }
}

/// How many of the SNMP logins that apply are tried at an address no
/// session could be opened to. All of them, except at a gateway only a
/// route named where nothing answered at all, neither a connection nor a
/// ping: that is an address and nothing more, it had its one connection
/// try, and it has one SNMP try, with the first login.
fn snmp_logins_tried(route_only: bool, failed_as: FailureKind, apply: usize) -> usize {
    if route_only && failed_as == FailureKind::Unreachable {
        apply.min(1)
    } else {
        apply
    }
}

/// What a visit has settled before it ends: the login that failed, and the
/// device as SNMP has described it so far. A run stopped under the visit
/// reports these; before this was kept, a device identified seconds before
/// Stop was in neither the reached list nor the failed one.
#[derive(Default)]
struct Held {
    failure: Option<CrawlFailure>,
    identity: Option<crate::snmp::SnmpIdentity>,
    topology: crate::snmp_topology::SnmpTopology,
    /// How far the reading over SNMP had come.
    read: SnmpRead,
}

type HeldSlot = Arc<std::sync::Mutex<Held>>;

/// A visit under way, as the scheduler knows it.
struct InFlight {
    address: String,
    hops: usize,
    known: Option<Neighbor>,
    held: HeldSlot,
}

/// Whether a failed attempt shows that the SSH server at `address` itself
/// answered: the key exchange finished, or was refused for want of a common
/// algorithm, and what failed came after it. A connection that was never
/// made says nothing, and neither does a protocol error that may have come
/// before the key exchange; for those the progress the session reported
/// decides (see [`visit`]). Through another device, only what the far
/// device itself did counts: it rejected the login, or showed a host key.
fn ssh_answered(address: &str, error: &SshError) -> bool {
    match error {
        SshError::HostKeyChanged(_)
        | SshError::AuthFailed { .. }
        | SshError::NoPasswordLogin { .. }
        | SshError::EnableRefused { .. }
        | SshError::EnableMissing { .. }
        | SshError::AuthTimeout { .. }
        | SshError::NoPrompt { .. }
        | SshError::CommandTimeout { .. }
        | SshError::ClosedMidCommand { .. }
        | SshError::OutputTooLarge { .. }
        | SshError::StillAnswering { .. }
        | SshError::KeyExchange { .. }
        | SshError::WindowsHost { .. }
        | SshError::ServerHost { .. } => true,
        SshError::Hop { host, reason, .. } => {
            host == address
                && [
                    crate::hop::HopError::Rejected,
                    crate::hop::HopError::HostKey,
                ]
                .iter()
                .any(|e| e.describe() == reason)
        }
        SshError::Connect { .. }
        | SshError::ConnectTimeout { .. }
        | SshError::Unanswered { .. } => false,
        SshError::Protocol { .. } => error.no_common_algorithm(),
    }
}

/// What follows an SSH attempt that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterSsh {
    /// Nothing listens for SSH there and the run allows telnet.
    Telnet,
    /// The run allows telnet and the device has an SSH server: a login is
    /// not sent in clear text to a device that offers better.
    TelnetWithheld,
    /// The failure stands as it is.
    Fail,
}

/// Whether telnet follows a failed SSH attempt. `answered` is whether the
/// device's SSH server has answered at any time in this visit: on an
/// earlier login, on an earlier try, or through another device. Once it
/// has, no later failure sends a login over telnet, however the later
/// connection failed. The same rule the catalog collector applies.
fn after_ssh_failed(transport: Transport, error: &SshError, answered: bool) -> AfterSsh {
    if transport != Transport::SshThenTelnet {
        AfterSsh::Fail
    } else if answered {
        AfterSsh::TelnetWithheld
    } else if matches!(
        error,
        SshError::Connect { .. } | SshError::ConnectTimeout { .. }
    ) {
        AfterSsh::Telnet
    } else {
        AfterSsh::Fail
    }
}

/// A failure worth trying again: nothing answered. Everything else — a
/// refused port, a rejected password, a changed host key — fails the same way
/// every time, and retrying a password could lock an account.
fn worth_retrying(e: &SshError) -> bool {
    match e {
        SshError::ConnectTimeout { .. } => true,
        SshError::Connect { source, .. } => source.kind() != std::io::ErrorKind::ConnectionRefused,
        _ => false,
    }
}

/// Asks each way of reading a table in turn and keeps the first that yields
/// anything, with the command that did. Every command is best
/// effort: a platform that rejects one gives an empty answer, never a failed
/// visit.
async fn read_first<T>(
    device: &mut Session,
    readings: &'static [crate::dialect::Reading<T>],
) -> (Vec<T>, Option<&'static str>) {
    for reading in readings {
        let out = device.run(reading.command).await.unwrap_or_default();
        let found = (reading.parse)(&out);
        if !found.is_empty() {
            return (found, Some(reading.command));
        }
    }
    (Vec::new(), None)
}

/// The neighbours one protocol's readings give, with the command that did,
/// and whether the device answered for them at all. No neighbour in a table
/// that was read is none there; in one that was refused, or that a platform
/// nothing recognised answered in words nobody could read, it says nothing.
async fn read_neighbours(
    device: &mut Session,
    readings: &'static [crate::dialect::Reading<Neighbor>],
    recognised: bool,
) -> (Vec<Neighbor>, Option<&'static str>, bool) {
    let mut answered = false;
    for reading in readings {
        let Ok(out) = device.run(reading.command).await else {
            continue;
        };
        let found = (reading.parse)(&out);
        if !found.is_empty() {
            return (found, Some(reading.command), true);
        }
        answered |= recognised && answers_for_neighbours(&out);
    }
    (Vec::new(), None, answered)
}

/// Whether a reply that lists no neighbour is an answer: not a refusal of
/// the command, unless what it says is that the protocol is turned off
/// (`% LLDP is not enabled`), which is that the device sees nobody by it.
fn answers_for_neighbours(reply: &str) -> bool {
    crate::cli::command_was_rejected(reply).is_none_or(|refusal| {
        let said = refusal.to_ascii_lowercase();
        ["not enabled", "not running", "disabled"]
            .iter()
            .any(|w| said.contains(w))
    })
}

/// Whatever the login stream collected, if anything.
fn taken(sink: &Arc<std::sync::Mutex<Vec<u8>>>) -> Option<Vec<u8>> {
    let kept = sink.lock().ok()?;
    (!kept.is_empty()).then(|| kept.clone())
}

impl VisitJob {
    async fn run(self) -> Outcome {
        let limit = self.options.per_host_timeout;
        // Somewhere for the login stream to go. Made out here, before
        // the budget wraps anything, so that whatever the device said survives
        // even when the budget is what ends the visit.
        let transcript: Arc<std::sync::Mutex<Vec<u8>>> = Arc::default();
        let mut options = (*self.options).clone();
        options.ssh.login_transcript = Some(Arc::clone(&transcript));
        options.ssh.refuse_windows = true;
        let options = &options;
        let mut attempt = 0u32;
        let error = loop {
            let visited = tokio::time::timeout(
                limit,
                Box::pin(visit(
                    &self.address,
                    self.known.as_ref(),
                    self.hops,
                    &self.chain,
                    &self.credentials,
                    options,
                    Arc::clone(&self.store),
                    &self.events,
                    Arc::clone(&self.auth_gate),
                    Arc::clone(&self.serialise),
                    Arc::clone(&self.ssh_answered),
                    self.ask_server,
                )),
            )
            .await;
            match visited {
                Ok(Ok(v)) => return Outcome::Visited(Box::new(v)),
                Ok(Err(e)) if worth_retrying(&e) && attempt < self.retries => {
                    attempt += 1;
                    let _ = self
                        .events
                        .send(CrawlEvent::Retrying {
                            address: self.address.clone(),
                            attempt,
                        })
                        .await;
                    tokio::time::sleep(Duration::from_secs(2 * u64::from(attempt))).await;
                }
                Ok(Err(e)) => break e,
                Err(_) => {
                    // This used to return a sentence and nothing else.
                    // When the per-device budget is set at or below the SSH
                    // command timeout it fires first, and the one thing that
                    // would explain the failure — what the device actually
                    // sent — was thrown away. It is carried now.
                    crate::say!(
                        crate::debuglog::Area::Crawl,
                        "{}: the {}s per-device budget ran out",
                        self.address,
                        limit.as_secs(),
                    );
                    let mut failure = CrawlFailure::new(
                        self.address.clone(),
                        format!(
                            "{}: gave up after {} seconds without finishing",
                            self.address,
                            limit.as_secs()
                        ),
                        FailureKind::CommandTimedOut,
                    );
                    failure.transcript = taken(&transcript);
                    return Outcome::Failed(failure);
                }
            }
        };
        let mut failure = CrawlFailure::new(
            self.address.clone(),
            error.to_string(),
            classify_failure(&error, &self.address).await,
        );
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{}: failed as {:?} — {}",
            self.address,
            failure.kind,
            failure.reason,
        );
        failure.transcript = taken(&transcript);
        if let Ok(mut held) = self.held.lock() {
            held.failure = Some(failure.clone());
        }
        // SSH would not have it. Before writing the device off, ask whether it
        // will identify itself over SNMP — a device that answers is worth
        // drawing, even without its neighbours. What a neighbour already said
        // about it is passed along: SNMP often cannot tell a device's role,
        // and throwing that away would make a device change kind depending on
        // which protocol reached it.
        let apply = crate::bindings::snmp_order(
            &options.bindings,
            &target_of(&self.address, self.known.as_ref()),
            &options.snmp,
        )
        .len();
        let logins = snmp_logins_tried(self.route_only, failure.kind, apply);
        if apply == 0 {
            crate::say!(
                crate::debuglog::Area::Crawl,
                "{}: SNMP was not tried: this run has no SNMP login",
                self.address,
            );
            return Outcome::Failed(failure);
        }
        if let Some(why) = snmp_withheld(&self.address, self.origin, self.identified) {
            crate::say!(
                crate::debuglog::Area::Crawl,
                "{}: SNMP was not tried: {why}",
                self.address,
            );
            return Outcome::Failed(failure);
        }
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{}: no session could be opened, so SNMP is tried with {}",
            self.address,
            if logins < apply {
                format!(
                    "the first of {apply} saved logins only: nothing answered there and only a route named it"
                )
            } else {
                format!("{logins} saved login(s)")
            },
        );
        match Box::pin(identify_over_snmp(
            &self.address,
            self.hops,
            options,
            self.known.as_ref(),
            &self.held,
            logins,
        ))
        .await
        {
            Some(device) => Outcome::Snmp {
                device: Box::new(device),
                failure,
            },
            None => Outcome::Failed(failure),
        }
    }
}

/// What a crawl knows about a device before dialling it, for matching bound
/// credentials.
///
/// A neighbour heard over LLDP has for a platform the model its description
/// names, and a model alone need not name its maker: `C2960CX` says nothing
/// to a rule for `cisco`. Where the platform was cut from the description,
/// the description is what a maker's rule is matched against.
fn target_of<'a>(address: &'a str, known: Option<&'a Neighbor>) -> crate::bindings::Target<'a> {
    crate::bindings::Target {
        address,
        port: None,
        hostname: known.map(|n| n.short_name.as_str()),
        platform: known.and_then(|n| match (n.platform.as_deref(), n.version.as_deref()) {
            (Some(model), Some(described)) if described.contains(model) => Some(described),
            (Some(platform), _) => Some(platform),
            (None, _) => n.vendor.as_deref(),
        }),
    }
}

/// Asks a device to identify itself over SNMP, when SSH would not have it.
///
/// Returns `None` when SNMP is not configured or the device does not answer,
/// so the caller falls through to recording the original SSH failure — which
/// is the more useful error of the two.
///
/// Everything read after the device has named itself — its inventory, its
/// forwarding and LLDP tables, its ARP table — shares the time one device
/// may take, as a login and its commands do; what was read by then is the
/// device. `held` is given the identity and each group of tables as they
/// arrive.
async fn identify_over_snmp(
    address: &str,
    hops: usize,
    options: &CrawlOptions,
    known: Option<&Neighbor>,
    held: &HeldSlot,
    logins: usize,
) -> Option<CrawledDevice> {
    let deadline = tokio::time::Instant::now() + options.per_host_timeout;
    // Each credential in turn until one answers. SNMPv3 reports a wrong
    // password and a wrong algorithm identically, so there is no way to tell
    // "not this credential" from "not SNMP at all" except by trying.
    let mut identity = None;
    // Credentials bound to this device come first.
    let order =
        crate::bindings::snmp_order(&options.bindings, &target_of(address, known), &options.snmp);
    for (position, auth) in order.iter().copied().take(logins).enumerate() {
        // Which login is said by its place in the order, never by its
        // community or its user name.
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{address}: SNMP login {} of {}, {}",
            position + 1,
            order.len(),
            auth.in_words(),
        );
        let named = |identity: &crate::snmp::SnmpIdentity| {
            if let Ok(mut held) = held.lock() {
                held.identity = Some(identity.clone());
            }
        };
        if let Ok(found) = Box::pin(crate::snmp::identify_until(
            address,
            options.snmp_port,
            auth,
            options.snmp_timeout,
            deadline,
            &named,
        ))
        .await
        {
            identity = Some((found, auth));
            break;
        }
    }
    let (identity, auth) = identity?;
    // The inventory walks are cut where the device's time ends: read to
    // their end only if it had not.
    let mut done = SnmpRead {
        inventory: tokio::time::Instant::now() < deadline,
        ..SnmpRead::default()
    };
    if let Ok(mut held) = held.lock() {
        held.identity = Some(identity.clone());
        held.read = done;
    }

    // Its links and what is plugged into it, over the credential that
    // just worked. Best effort: a device that identifies but will not give its
    // tables is still drawn, as before.
    let read = |topology: &crate::snmp_topology::SnmpTopology| {
        if let Ok(mut held) = held.lock() {
            held.read.mac_table = topology.mac_table_read;
            held.read.neighbors = topology.neighbors_read;
            held.read.arp_wanted = topology.mac_table_read && !topology.mac_entries.is_empty();
            held.topology = topology.clone();
        }
    };
    let topology = Box::pin(crate::snmp_topology::read_topology_watched(
        address,
        options.snmp_port,
        auth,
        options.snmp_timeout,
        Some(deadline),
        &read,
    ))
    .await
    .unwrap_or_default();
    done.mac_table = topology.mac_table_read;
    done.neighbors = topology.neighbors_read;
    done.arp_wanted = !topology.mac_entries.is_empty();
    // Addresses for the MACs, from the same device's own ARP table, where it
    // learned any.
    let arp: HashMap<String, String> = if topology.mac_entries.is_empty() {
        HashMap::new()
    } else {
        match tokio::time::timeout_at(
            deadline,
            Box::pin(crate::snmp::arp_table(
                address,
                options.snmp_port,
                auth,
                options.snmp_timeout,
            )),
        )
        .await
        {
            Ok(rows) => {
                done.arp = true;
                rows.map(|rows| {
                    rows.into_iter()
                        .map(|e| (e.mac.replace(':', ""), e.ip.to_string()))
                        .collect()
                })
                .unwrap_or_default()
            }
            Err(_) => {
                crate::say!(
                    crate::debuglog::Area::Snmp,
                    "{address}: the time one device may take ran out before its ARP table was read — attached devices have no addresses",
                );
                HashMap::new()
            }
        }
    };
    let mut device = device_from_snmp(address, hops, identity, topology, &arp, known)?;
    // What the device's time ran out on is said on the device. An agent
    // that stopped answering before its time was up is another matter:
    // nothing more could have been read from it.
    if tokio::time::Instant::now() >= deadline {
        device.details.incomplete = done.incomplete(IncompleteReason::TimeLimit);
    }
    Some(device)
}

/// A device as SNMP describes it: its identity, its LLDP neighbours, and what
/// its forwarding table says is plugged in, with addresses from its own ARP
/// table. Shared by the crawl and by a saved walk file, so a device
/// read either way is the same record. `None` when nothing names it.
pub fn device_from_snmp(
    address: &str,
    hops: usize,
    identity: crate::snmp::SnmpIdentity,
    topology: crate::snmp_topology::SnmpTopology,
    arp: &HashMap<String, String>,
    known: Option<&Neighbor>,
) -> Option<CrawledDevice> {
    let attached =
        crate::snmp_topology::attached_devices(&topology.neighbors, &topology.mac_entries, arp);
    // A neighbour that advertised no address, by its MAC in the same ARP table.
    let mut neighbors = topology.neighbors;
    fill_from_arp(
        &mut neighbors,
        |m| {
            arp.iter()
                .find(|(k, _)| {
                    k.eq_ignore_ascii_case(m) || crate::arp::normalise_mac(k).as_deref() == Some(m)
                })
                .and_then(|(_, ip)| ip.parse().ok())
                .map(|ip| (vec![ip], FROM_ARP))
        },
        address.parse().ok(),
        |_| false,
    );

    // The device's own name first, then whatever the neighbour called it.
    let hostname = identity
        .name
        .clone()
        .map(|n| crate::cdp::short_name(&n))
        .filter(|n| !n.is_empty())
        .or_else(|| known.map(|n| n.short_name.clone()))
        .filter(|n| !n.is_empty())?;

    // SNMP's view of what a device *is* is often weaker than a neighbour's:
    // sysServices is frequently 0 on equipment that plainly bridges. Prefer
    // whichever of the two actually knows something.
    let (class, class_evidence) = match classify_identity(&identity) {
        DeviceClass::Unknown => (
            known.map(|n| n.class).unwrap_or(DeviceClass::Unknown),
            match known {
                Some(n) => Evidence::from_device("neighbour-report", &n.short_name)
                    .saying(n.platform.as_deref().unwrap_or("")),
                None => Evidence::now("snmp:sysServices"),
            },
        ),
        decided => (
            decided,
            Evidence::now("snmp:sysServices").saying(identity.description.as_deref().unwrap_or("")),
        ),
    };
    // Which reading each field came from.
    let mut evidence = crate::types::EvidenceMap::new();
    evidence.insert(
        "hostname".into(),
        Evidence::now("snmp:sysName").saying(&hostname),
    );
    evidence.insert("class".into(), class_evidence);
    evidence.insert("addresses".into(), Evidence::now("snmp:reached-on"));
    if let Some(model) = identity.models.first() {
        evidence.insert(
            "platform".into(),
            Evidence::now("snmp:entity-mib").saying(model),
        );
    } else if let Some(d) = identity.description.as_deref() {
        evidence.insert("platform".into(), Evidence::now("snmp:sysDescr").saying(d));
    }
    if !identity.serials.is_empty() {
        evidence.insert("serial".into(), Evidence::now("snmp:entity-mib"));
    }
    if identity.uptime_ticks.is_some() {
        evidence.insert("uptime".into(), Evidence::now("snmp:sysUpTime"));
    }
    let location = identity
        .location
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string);
    if let Some(l) = location.as_deref() {
        evidence.insert(
            "location".into(),
            Evidence::now("snmp:sysLocation").saying(l),
        );
    }

    Some(CrawledDevice {
        hostname,
        address: address.to_string(),
        addresses: vec![DeviceAddress {
            ip: address.to_string(),
            interface: None,
            is_management: true,
        }],
        probe_target: address.to_string(),
        class,
        // The model from ENTITY-MIB where the device gave one, because
        // sysDescr is a paragraph and `WS-C2960CX-8PC-L` is a model.
        platform: identity
            .models
            .first()
            .cloned()
            .or_else(|| identity.description.clone()),
        // The real serial, from the standard ENTITY-MIB — not
        // invented from sysDescr, which is what this used to refuse to do and
        // was right to refuse. Measured against a real 2960CX: the
        // chassis serial matches `show version` exactly, and a stack reports
        // one per member, which is what `serial_field` joins.
        serial: serial_field(&identity.serials),
        version: identity.description,
        // Its LLDP neighbours, read from LLDP-MIB. Empty where the
        // device does not implement it, which is still the honest answer.
        neighbors,
        hops,
        reached_by: ReachedBy::Snmp,
        // SNMP gave an identity. Nothing was asked about routing or
        // stacking, so nothing is claimed about either.
        default_next_hop: None,
        stack: None,
        // What its forwarding table says is plugged in.
        attached,
        port_channels: Vec::new(),
        // SNMP answered sysUpTime, so say so. It counts hundredths of
        // a second, and it is the *agent's* uptime — it wraps at about 497
        // days and a restarted agent resets it — so it is not always the same
        // figure `show version` gives. Reporting what the device said beats
        // reporting nothing while holding the number.
        details: DeviceDetails {
            uptime_seconds: identity.uptime_ticks.map(|t| t / 100),
            vendor: identity
                .object_id
                .as_deref()
                .and_then(crate::snmp::vendor_from_object_id)
                .map(str::to_string),
            ..DeviceDetails::default()
        },
        dns_name: None,
        location,
        evidence,
    })
}

/// The refusal for `address` where its SSH server's version line says it
/// is a server: read with nothing sent to it, before a login this machine
/// would send it itself. `None` where the line does not say so.
async fn held_as_server(
    address: &str,
    options: &CrawlOptions,
    answered: &std::sync::atomic::AtomicBool,
) -> Option<SshError> {
    let port = match options.transport {
        Transport::Telnet => 22,
        _ => options.ssh.port,
    };
    let why =
        crate::windowshost::answers_as_server(address, port, crate::windowshost::LOOK * 3).await?;
    answered.store(true, std::sync::atomic::Ordering::Relaxed);
    Some(SshError::ServerHost {
        host: address.to_string(),
        why,
    })
}

/// Logs into one device and asks it everything worth asking.
#[allow(clippy::too_many_arguments)]
async fn visit(
    address: &str,
    known: Option<&Neighbor>,
    hops: usize,
    chain: &[HopLink],
    credentials: &Credentials,
    options: &CrawlOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    events: &mpsc::Sender<CrawlEvent>,
    auth_gate: Arc<Mutex<()>>,
    serialise: Arc<std::sync::atomic::AtomicBool>,
    answered: Arc<std::sync::atomic::AtomicBool>,
    ask_server: bool,
) -> Result<Visit, SshError> {
    // An address nothing has said to be a network device may be a Windows
    // computer: asked before anything is sent, telnet's login included.
    if known.is_none_or(|n| !n.class.is_infrastructure()) {
        if let Some(why) =
            crate::windowshost::listens_as_windows(address, crate::windowshost::LOOK).await
        {
            answered.store(true, std::sync::atomic::Ordering::Relaxed);
            return Err(SshError::WindowsHost {
                host: address.to_string(),
                why,
            });
        }
    }
    // The same for a server where Servers is not ticked: what its SSH
    // server says first, read with nothing sent.
    // Asked before any login this machine sends it itself: at once where
    // it is dialled from here, and where it is first tried through the
    // devices that found it, before the direct session that follows a hop
    // that did not land.
    let hops_first = options.reach.hops_through_devices()
        && !chain.is_empty()
        && options.transport != Transport::Telnet;
    if ask_server && !hops_first {
        if let Some(e) = held_as_server(address, options, &answered).await {
            return Err(e);
        }
    }
    let (tx, mut rx) = mpsc::channel::<SshProgress>(32);
    let forward = events.clone();
    let flag = Arc::clone(&serialise);
    let (this_host, heard) = (address.to_string(), Arc::clone(&answered));
    let pump = tokio::spawn(async move {
        while let Some(p) = rx.recv().await {
            // A login is begun only with a server that finished the key
            // exchange, or with a far device that asked for a password.
            if matches!(&p, SshProgress::Authenticating { host } if *host == this_host) {
                heard.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            // A push seen once means every later login must wait its turn,
            // even if the run started assuming otherwise.
            if matches!(p, SshProgress::AwaitingSecondFactor { .. }) {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let _ = forward.send(CrawlEvent::Ssh { progress: p }).await;
        }
    });

    // Bound logins that match this device first, then the run's.
    let run: Vec<Credentials> = std::iter::once(credentials.clone())
        .chain(options.fallback_credentials.iter().cloned())
        .collect();
    let target = crate::bindings::Target {
        port: Some(match options.transport {
            Transport::Telnet => options.transport.telnet_port(options.ssh.port),
            _ => options.ssh.port,
        }),
        ..target_of(address, known)
    };
    let mut order = crate::bindings::ssh_order(&options.bindings, &target, &run);
    // The login this device accepted last time goes ahead of the others,
    // behind the logins bound to the device itself, which lead the list.
    let own = crate::bindings::matching(&options.bindings, &target)
        .iter()
        .filter(|b| matches!(b.scope, crate::bindings::Scope::Device(..)) && b.ssh.is_some())
        .count();
    let ports = options.transport.login_ports(options.ssh.port);
    let offer =
        options
            .remembered_logins
            .offer((address, &ports), target.hostname, &mut order, own);
    if offer.remembered_first() {
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{address}: the login it accepted last time is offered first"
        );
    }
    // Whether the session was opened from here, and not typed on another
    // device: only then is the port it was opened to the device's own.
    let dialled;
    let (mut device, credentials) = {
        // Held only across the login. Commands afterwards can overlap freely;
        // it is the push that cannot.
        let _lock = if serialise.load(std::sync::atomic::Ordering::Relaxed) {
            Some(auth_gate.lock().await)
        } else {
            None
        };

        // Reach this device through the ones that found it — log in to
        // the seed, then `ssh` from its own prompt to the next, and on down
        // the chain. The run's own login is used for the devices on the way
        // and this device's first login (a rule's, when one names it) for
        // the last hop; the rest of its logins still apply to a direct
        // session. When a hop does not land and the run said to fall back, a
        // direct session is tried.
        let hopped = if options.reach.hops_through_devices()
            && !chain.is_empty()
            && options.transport != Transport::Telnet
        {
            let (way, last) = hop_logins(&run, &order);
            match hop_through(chain, address, way, last, options, Arc::clone(&store), &tx).await {
                Ok(session) => Some((session, order[0])),
                Err(Missed {
                    error: e,
                    key_of_the_device,
                }) => {
                    let e = *e;
                    if ssh_answered(address, &e) {
                        answered.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if options.reach == ReachMode::ThroughParentThenDirect && !key_of_the_device {
                        if ask_server {
                            if let Some(server) = held_as_server(address, options, &answered).await
                            {
                                pump.abort();
                                return Err(server);
                            }
                        }
                        crate::say!(
                            crate::debuglog::Area::Crawl,
                            "{address}: the hop did not land ({e}); reaching it directly"
                        );
                        let _ = events
                            .send(CrawlEvent::Ssh {
                                progress: SshProgress::Connecting {
                                    host: address.to_string(),
                                },
                            })
                            .await;
                        None
                    } else {
                        pump.abort();
                        return Err(e);
                    }
                }
            }
        } else {
            None
        };

        dialled = hopped.is_none();
        let mut connected = hopped;
        let mut rejected = None;
        let try_direct: Vec<&Credentials> = if connected.is_none() {
            order.clone()
        } else {
            Vec::new()
        };
        let offered = try_direct.len();
        for (place, cred) in try_direct.into_iter().enumerate() {
            crate::ssh::say_login_offered(address, place + 1, offered);
            let attempt = match options.transport {
                Transport::Telnet => telnet_session(address, cred, options).await,
                Transport::Ssh | Transport::SshThenTelnet => {
                    let ssh = Device::connect(
                        address,
                        cred,
                        options.ssh.clone(),
                        Arc::clone(&store),
                        Some(tx.clone()),
                    )
                    .await
                    .map(|d| Session::Ssh(Box::new(d)));
                    match ssh {
                        // Nothing listening on 22, and the run said telnet is
                        // acceptable. Never once the device's SSH server
                        // has answered, whether on this login, an earlier
                        // one or an earlier try: the account is one that
                        // server knows, and sending a login again in clear
                        // text would be worse than failing.
                        Err(e) => {
                            if ssh_answered(address, &e) {
                                answered.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                            let heard = answered.load(std::sync::atomic::Ordering::Relaxed);
                            match after_ssh_failed(options.transport, &e, heard) {
                                AfterSsh::Telnet => {
                                    crate::say!(
                                        crate::debuglog::Area::Crawl,
                                        "SSH on {address} did not answer ({e}); trying telnet on port {}",
                                        options.transport.telnet_port(options.ssh.port)
                                    );
                                    telnet_session(address, cred, options).await
                                }
                                AfterSsh::TelnetWithheld => {
                                    crate::say!(
                                        crate::debuglog::Area::Crawl,
                                        "SSH on {address} answered, so telnet was not tried ({e})"
                                    );
                                    Err(e)
                                }
                                AfterSsh::Fail => Err(e),
                            }
                        }
                        ok => ok,
                    }
                }
            };
            match attempt {
                Ok(d) => {
                    connected = Some((d, cred));
                    break;
                }
                // Only a rejected password is worth another set. A timeout, a
                // refused connection or a changed host key fails identically
                // for every credential, and retrying those would multiply the
                // wait and, on a locking account policy, do real harm.
                Err(e @ SshError::AuthFailed { .. }) => rejected = Some(e),
                Err(e) => return Err(e),
            }
        }
        match connected {
            Some(pair) => pair,
            None => {
                offer.refused();
                return Err(rejected.expect("a failed loop leaves an error"));
            }
        }
    };
    offer.accepted(
        device.hostname(),
        match device {
            Session::Ssh(_) => options.ssh.port,
            Session::Telnet(_) => options.transport.telnet_port(options.ssh.port),
        },
        credentials,
    );

    // Escalate before asking for anything privileged. From user mode the
    // neighbour commands often work but the configuration does not, and it is
    // better to find out now than at backup time. A password the device
    // refuses is told of apart from the login it took, and one it asked for
    // that there was none of to give apart from both.
    let without_enable = match device.escalate(credentials.enable_password.as_ref()).await {
        Ok(crate::ssh::Escalated::Refused) => Some(IncompleteReason::EnableRefused),
        Ok(crate::ssh::Escalated::Missing) => Some(IncompleteReason::EnableMissing),
        _ => None,
    };
    if let Some(why) = without_enable {
        let what = match why {
            IncompleteReason::EnableMissing => "asked for an enable password, and none was given",
            _ => "refused the enable password",
        };
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{address}: took the login and {what}; asked what its user level answers"
        );
    }

    let prompt_name = device.hostname().to_string();

    // The banner first, because the dialect it names decides how
    // every table below is asked. It used to be read after the neighbours,
    // which is why the Dell question had to wait until after it.
    //
    // `show version` is one spelling. The others are tried only when
    // it was refused, and FortiOS — known from its refusal alone — stops the
    // list at once, so nothing a Cisco, Aruba, Dell or Fortinet device is
    // asked has changed. A shell that has no such program is asked only
    // the spellings a shell runs. When every spelling was refused the
    // banner is empty: a refusal is not what the device is.
    let mut probe = crate::dialect::VersionProbe::new();
    while let Some(command) = probe.next_command() {
        probe.answered(device.run(command).await.unwrap_or_default());
    }
    let version_via = probe.command();
    // One reading of what the version spellings came to decides every
    // command: the banner's dialect, or, for a shell that had none of
    // them, the one that asks nothing more.
    let dialect = probe.dialect();
    let version = probe.into_banner();
    let client = crate::dialect::ssh_client_of(&version);
    if dialect.asks_nothing() {
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{address}: a Unix shell with none of the version commands; it is asked nothing further"
        );
    }
    // FortiOS is known by how it refuses `show version`, and its own status
    // is asked at once: it says whether this is a FortiGate or a
    // FortiSwitch, which share a command language and refuse each other's
    // questions, before any of those is sent.
    let forti_refusal = crate::fortios::rejected_command(&version);
    let forti_status = if forti_refusal {
        // A FIPS-CC FortiGate holds a banner open and reads the next command
        // as the answer to it. Nothing else works until it is accepted, and
        // on a box with no banner this sends nothing.
        if crate::fortios::fips_banner_pending(&version) {
            let _ = device.run("a").await;
        }
        Some(crate::fortios::parse_system_status(
            &device.run(FORTI_STATUS).await.unwrap_or_default(),
        ))
    } else {
        None
    };
    // A device that refuses the way FortiOS does and then states neither a
    // version nor a serial may be something else: it is still walked
    // through the tables every unrecognised device is asked for.
    let unconfirmed = forti_status
        .as_ref()
        .is_some_and(|s| s.version.is_none() && s.serial.is_none());
    let generic = unconfirmed.then(|| crate::dialect::dialect_for(""));
    let tables: &dyn crate::dialect::Dialect = generic.as_deref().unwrap_or(dialect.as_ref());
    // Paging, the platform's own way, once the platform is known.
    // The two spellings `connect` already tried are not sent again.
    if let Some(paging) = dialect.paging_off() {
        if paging != "terminal length 0" && paging != "no page" {
            let _ = device.run(paging).await;
        }
    }
    // Dell speaks three dialects and none of them is Cisco's; the
    // VLAN and model readers further down still ask which.
    let dell = crate::dell::detect(&version);
    // What else the platform needs asking to name itself — a Junos
    // keeps its serial in `show chassis hardware` — and the identity read the
    // platform's way. A default identity leaves the ordinary readers to it.
    let mut identity_answers = Vec::new();
    for command in dialect.identity_commands() {
        identity_answers.push(device.run(command).await.unwrap_or_default());
    }
    let identity = dialect.identity(&version, &identity_answers);
    // The device's own name where it states one apart from its prompt.
    let hostname = identity.hostname.clone().unwrap_or_else(|| {
        // A prompt that counts the commands typed shows another name at
        // every command; the count is no part of the name.
        if crate::cli::counts_commands_in_its_prompt(&version) {
            crate::cli::without_command_count(&prompt_name).to_string()
        } else {
            prompt_name
        }
    });
    // An FTD's prompt is a bare `>`: the name is in its version, and one that
    // states none anywhere is called by the address it answered on.
    let hostname = Some(hostname)
        .filter(|name| !name.trim().is_empty())
        .or_else(|| crate::cli::name_in_version(&version))
        .unwrap_or_else(|| address.to_string());
    // A UniFi switch, read with its own commands: what it reports to its
    // controller is already in hand from the identity, and it is asked
    // only for its neighbours' names and its MAC table besides, and for
    // its ports' names and VLANs where the run wants those. A
    // neighbour's name is in one reply and its address in the other.
    let mut unifi_heard = false;
    let unifi = if dialect.family() == crate::dialect::Family::Unifi {
        let dump = identity_answers.first().map(String::as_str).unwrap_or("");
        let names = device.run(crate::unifi::LLDP).await.unwrap_or_default();
        unifi_heard = !names.is_empty() && answers_for_neighbours(&names);
        let macs = device.run(crate::unifi::MACS).await.unwrap_or_default();
        // The port list goes with the VLANs, as on every other family;
        // the spanning tree is in the reply already read.
        let config = if options.details.vlans {
            Some(device.run(crate::unifi::CONFIG).await.unwrap_or_default())
        } else {
            None
        };
        Some(UnifiFacts {
            ports: config
                .as_deref()
                .map(|c| crate::unifi::ports(dump, c))
                .unwrap_or_default(),
            port_vlans: config
                .as_deref()
                .map(crate::unifi::port_vlans)
                .unwrap_or_default(),
            vlans: config
                .as_deref()
                .map(crate::unifi::vlans)
                .unwrap_or_default(),
            spanning_tree: if options.details.spanning_tree {
                crate::unifi::spanning_tree(dump)
            } else {
                Vec::new()
            },
            identity: crate::unifi::identity(&version, dump),
            addresses: crate::unifi::addresses(&version, dump, address),
            neighbors: crate::unifi::neighbours(dump, &names),
            learned: crate::unifi::mac_entries(&macs),
            bindings: {
                let mut seen = crate::unifi::bindings(&macs);
                // Its gateway, by the MAC and address the switch states.
                if let Some((mac, ip)) = crate::unifi::gateway_binding(dump) {
                    match seen.iter_mut().find(|(m, _)| *m == mac) {
                        Some((_, ips)) if ips.contains(&ip) => {}
                        Some((_, ips)) => ips.push(ip),
                        None => seen.push((mac, vec![ip])),
                    }
                }
                seen
            },
        })
    } else {
        None
    };
    // Cumulus 5's `nv show system` opens with a table header, not a
    // version; its release is in `nv show system version`.
    let nvue_banner = (dialect.family() == crate::dialect::Family::Cumulus
        && crate::nvue::is_cumulus(&version))
    .then(|| {
        let mut replies = vec![version.as_str()];
        replies.extend(identity_answers.iter().map(String::as_str));
        let id = crate::nvue::identity(&replies);
        format!(
            "{} {}",
            id.product.unwrap_or_else(|| "Cumulus Linux".into()),
            id.release.unwrap_or_default()
        )
        .trim()
        .to_string()
    });
    // Both protocols, always. CDP misses everything that is not Cisco, and
    // LLDP is off by default on plenty of Cisco kit — asking only one leaves a
    // silent hole in the map. Each is asked the dialect's way: the Cisco form
    // first, and the other spellings only when it produced nothing
    // — the sequence is written down in `dialect.rs`, not here.
    let recognised = tables.family() != crate::dialect::Family::Generic;
    let (cdp_found, cdp_via, cdp_read) =
        read_neighbours(&mut device, tables.cdp_readings(), recognised).await;
    let (mut lldp_found, mut lldp_via, lldp_read) =
        read_neighbours(&mut device, tables.lldp_readings(), recognised).await;
    if let Some(u) = &unifi {
        lldp_found = u.neighbors.clone();
        lldp_via = Some(crate::unifi::LLDP);
    }
    // On a wireless controller, the access points it manages, as
    // neighbours it reported. Nothing on anything else.
    let (access_points, _) = read_first(&mut device, dialect.ap_readings()).await;
    // The interface table, the dialect's way; a family whose table
    // has no parser yet is asked nothing and keeps the address that answered.
    let (mut interfaces, interfaces_via) =
        read_first(&mut device, tables.interface_readings()).await;
    // LLDP does not require a device to advertise a management address, and
    // plenty do not — a FortiSwitch on the network this was built against is
    // named and classified correctly and has nowhere to connect. The switch
    // that sees it knows: the chassis id is a MAC, and this maps it.
    // When one MAC answers for several addresses — a firewall routing
    // between VLANs — keep the one the crawl can use: inside the subnet limit,
    // then nearest to this device. Kept the first before, and on a real
    // switch that threw the gateway's own address away.
    let near: Option<std::net::Ipv4Addr> = address.parse().ok();
    let inside = |ip: std::net::Ipv4Addr| options.filter.allows_address(&ip.to_string());
    let read_arp = |text: &str| crate::arp::parse_arp_table_near(text, near, inside);
    // The ARP parser itself needs no help — it finds the first address and the
    // first MAC on each line rather than reading by position, and Aruba's
    // `aabbcc-001122` spelling is a MAC by that rule already — so one parser
    // reads every spelling the dialect lists, first answer kept.
    let mut arp = HashMap::new();
    // Every address each MAC answered for, for a neighbour that advertised
    // none: the one chosen and the others beside it.
    let mut arp_all: HashMap<String, Vec<std::net::Ipv4Addr>> = HashMap::new();
    // The MACs among them that a forwarding table gave an address, where
    // the device's ARP table had none.
    let mut arp_from_mac_table: HashSet<String> = HashSet::new();
    let mut shares: Vec<std::net::Ipv4Addr> = Vec::new();
    for command in tables.arp_commands() {
        let text = device.run(command).await.unwrap_or_default();
        arp = read_arp(&text);
        if !arp.is_empty() {
            arp_all = crate::arp::parse_arp_table_all(&text);
            shares = crate::arp::own_virtual_addresses(&text);
            break;
        }
    }
    // What the switch has learned on each port. Discovery protocols only see
    // devices that speak them; a printer or a workstation announces nothing,
    // and on a real diagram those are most of what is plugged in. Cisco's
    // spelling, then Aruba's, then Dell's, as the dialect lists them.
    let (mut learned, _) = read_first(&mut device, tables.mac_table_readings()).await;
    // What is aggregated: Cisco's summary, and `show trunks` on an
    // ArubaOS-Switch or `show port-channel summary` on a Dell
    // when that produced nothing.
    let (mut port_channels, _) = read_first(&mut device, tables.port_channel_readings()).await;
    // ArubaOS-Switch. Its `show version` never says "Aruba", so the
    // arms keyed on that word missed it; the image stamp is its signature.
    // Asked by platform rather than by result here, because a Cisco with no
    // bundles is common and should not pay a rejected command for it.
    let aruba_switch = crate::arubasw::is_arubaos_switch(&version);
    // Its own `show ip` answers three questions at once — addresses,
    // the default gateway — so it is asked once and read twice.
    let aruba_ip = if aruba_switch {
        device.run("show ip").await.unwrap_or_default()
    } else {
        String::new()
    };
    // `show version` on this platform carries no model and no serial,
    // so the fields every other vendor puts there are read from `show system`
    // and from the stack's own table.
    let aruba_system = if aruba_switch {
        crate::arubasw::parse_system(&device.run("show system").await.unwrap_or_default())
    } else {
        crate::arubasw::System::default()
    };

    // Which way this device sends unknown traffic. One line, not a
    // forwarding table — direction is what is wanted and it must not be
    // slow, and the default route is the cheap accurate answer.
    // `version` is the platform hint because it is already in hand and says
    // "Cisco IOS Software", "FortiOS" or the like.
    let mut default_next_hop = None;
    // Every next hop the reply lists: two providers at equal cost are two,
    // each on its own interface. The first is the one above.
    let mut default_paths = Vec::new();
    for command in dialect.default_route_commands() {
        let out = device.run(command).await.unwrap_or_default();
        let paths = crate::defaultroute::parse_default_routes(&out);
        if let Some(first) = paths.first() {
            default_next_hop = Some(first.address.clone());
            default_paths = paths;
            break;
        }
    }
    // A switch that does not route has no default route to read —
    // it has a default gateway, and `show ip` names it.
    if default_next_hop.is_none() && aruba_switch {
        default_next_hop = crate::arubasw::default_gateway(&aruba_ip);
    }

    // One switch or several. The parsers behind this were written
    // from vendor documentation and each result says so, so nothing
    // downstream can present a guess as a fact.
    let mut stack = None;
    for command in dialect.stack_commands() {
        let out = device.run(command).await.unwrap_or_default();
        if let Some(found) = crate::stacking::parse_any(&out) {
            // A stack of one is a standalone switch. Recording it would put a
            // StackWise badge on every unstacked box in an estate.
            if found.is_really_stacked() {
                stack = Some(found);
                break;
            }
        }
    }

    // The tables beyond identity and neighbours, from the
    // same session. Asked only of a platform whose output has been captured
    // and parsed — FortiOS answers none of these commands, so it is served by
    // its own arm below instead, rather than by a misreading here.
    let details = if forti_refusal {
        DeviceDetails::default()
    } else {
        read_details(&mut device, dialect.as_ref(), &version, options.details).await
    };
    let mut details = details;
    if dialled {
        match &device {
            Session::Ssh(_) => details.ssh_port = Some(options.ssh.port),
            Session::Telnet(_) => {
                details.telnet_port = Some(options.transport.telnet_port(options.ssh.port))
            }
        }
    }
    details.vendor = dialect.family().vendor().map(str::to_string);

    // FortiSwitch and FortiGate answer SSH and then reject every other
    // platform's command with a parse error. Without this the crawl logs in,
    // takes the hostname off the prompt and learns nothing else — on
    // hardware that is common in exactly the networks this is for.
    let forti = if let Some(status) = forti_status {
        // The one detail FortiOS states plainly. `get system status`
        // carries the version and the serial and no uptime at all; the uptime
        // is on `get system performance status`, which is why every FortiOS
        // device in the lab reported none. Nothing else about FortiOS details
        // is claimed here — that decision stands, above.
        details.uptime_seconds =
            crate::uptime::parse_uptime(&device.run(FORTI_PERFORMANCE).await.unwrap_or_default());
        // Each NIC's own MAC, which no other reply gives: a switch the
        // firewall is plugged into learns the port's MAC, not the one its
        // neighbours hear it named by. A FortiGate only; a FortiSwitch's
        // ports are read from its own tables, and a device whose status
        // named no model is not asked a question per name.
        if status.model.is_some() && !is_fortiswitch(&status) {
            details.own_macs = read_nic_macs(&mut device, address).await;
            // Which ports are one interface: a hardware switch's, an
            // aggregate's. Global settings, so asked before a VDOM is
            // entered. An aggregate is a bundle like any other.
            details.port_groups = read_port_groups(&mut device).await;
            port_channels.extend(
                details
                    .port_groups
                    .iter()
                    .filter(|g| g.kind == "aggregate" && !g.members.is_empty())
                    .map(|g| crate::etherchannel::PortChannel {
                        name: g.name.clone(),
                        protocol: match g.lacp_mode.as_deref() {
                            Some("static") | None => "-".into(),
                            Some(_) => "LACP".into(),
                        },
                        members: g.members.iter().map(|m| m.port.clone()).collect(),
                    }),
            );
        }
        // On a VDOM-enabled FortiGate the interesting tables live inside a
        // VDOM, and asking outside one answers for the wrong network.
        if status.vdoms_enabled {
            let _ = device.run("config vdom").await;
            let _ = device.run(&format!("edit {}", options.vdom)).await;
        }
        let ifaces = device.run(FORTI_INTERFACES).await.unwrap_or_default();
        // A FortiSwitch's own LLDP: the summary, and the detail form, which
        // carries what the summary cannot — the neighbour's chassis MAC and
        // management address, the two keys that join a neighbour to a host a
        // sweep already drew. A FortiGate has neither command and is not
        // asked; a device whose status named no model may be either.
        let may_be_a_switch = is_fortiswitch(&status) || status.model.is_none();
        let (neighbours, detail, heard) = if may_be_a_switch {
            let summary = device.run("get switch lldp neighbors-summary").await;
            let detail = device.run("get switch lldp neighbors-detail").await;
            let heard = [&summary, &detail]
                .into_iter()
                .flatten()
                .any(|reply| answers_for_neighbours(reply));
            (
                summary.unwrap_or_default(),
                crate::fortios::parse_lldp_detail(&detail.unwrap_or_default()),
                heard,
            )
        } else {
            (String::new(), Vec::new(), false)
        };
        // A FortiGate has no LLDP table to ask for and, on a
        // non-super_admin account, refuses every `diagnose`. The switches
        // it manages are still in its configuration: that each exists and
        // is its own is certain, where each is plugged in is not said.
        let managed = crate::fortios::parse_managed_switches(
            &device
                .run("show switch-controller managed-switch")
                .await
                .unwrap_or_default(),
        );
        // Each managed AP reports what its own wired port is plugged into.
        // That is a cable, and on this network it is the only evidence of a
        // switch that speaks nothing else the crawler can use.
        let status_aps = crate::fortios::parse_wtp_status(
            &device
                .run("get wireless-controller wtp-status")
                .await
                .unwrap_or_default(),
        );
        // The wireless controller's own list is the fuller one, radios and
        // their BSSIDs included, and comes first; `wtp-status` fills its
        // gaps and is all there is where `diagnose` is refused. A
        // FortiSwitch has no wireless controller and is not asked.
        let fortigate = !is_fortiswitch(&status);
        let access_points = if fortigate {
            crate::fortigate_wifi::merge_access_points(
                crate::fortigate_wifi::parse_wlac_wtp(
                    &device
                        .run(crate::fortigate_wifi::WLAC_WTP)
                        .await
                        .unwrap_or_default(),
                ),
                status_aps,
            )
        } else {
            status_aps
        };
        // A FortiGate's own ARP table, which a FortiSwitch does not have.
        let arp_text = device.run("get system arp").await.unwrap_or_default();
        let forti_arp = read_arp(&arp_text);
        // And what a FortiSwitch has learned on each port, which is
        // every endpoint that announces nothing about itself — most of what is
        // plugged into a switch. Asked only of a FortiSwitch: it is not a
        // FortiGate command, and a wasted round trip on every firewall in an
        // estate adds up. `show mac address-table` above is rejected by
        // FortiOS, so without this a FortiSwitch contributes no endpoints at
        // all.
        let forti_learned = if status
            .model
            .as_deref()
            .is_some_and(|m| m.to_ascii_lowercase().contains("fortiswitch"))
        {
            crate::mac_table::parse_mac_table(
                &device
                    .run("diagnose switch mac-address list")
                    .await
                    .unwrap_or_default(),
            )
        } else {
            Vec::new()
        };
        // Two sources, because which one answers depends on the account. The
        // device store is richer; `diagnose` is refused outright by any admin
        // profile that is not super_admin, which is what a discovery account
        // should be. The lease list is what actually runs there.
        let mut endpoints = read_device_store(&mut device).await;
        let leases = crate::fortios::parse_dhcp_leases(
            &device
                .run("execute dhcp lease-list")
                .await
                .unwrap_or_default(),
        );
        merge_endpoint_lists(&mut endpoints, leases);
        // The clients the access points have now, each with its AP found
        // through the BSSIDs the same list gives; after the leases, whose
        // network names and AP serials stand where both have a client.
        if fortigate {
            let stations = crate::fortigate_wifi::parse_wlac_sta(
                &device
                    .run(crate::fortigate_wifi::WLAC_STA)
                    .await
                    .unwrap_or_default(),
            );
            merge_endpoint_lists(
                &mut endpoints,
                crate::fortigate_wifi::station_endpoints(&stations, &access_points),
            );
        }
        let forti_neighbors =
            crate::fortios::merge_lldp(crate::fortios::parse_lldp_summary(&neighbours), detail);
        // A FortiSwitch's own ports and VLANs. Until this it arrived
        // on the diagram with neither, because `read_details` skips FortiOS
        // entirely and these two commands are not in its vocabulary. Asked
        // only of a FortiSwitch — a FortiGate answers `get switch vlan` with a
        // parse error, and two wasted round trips on every firewall in an
        // estate add up.
        //
        // Read from a FortiSwitch-224E on 7.6.1 rather than from a manual.
        if is_fortiswitch(&status) {
            details.vlans = crate::fortios::parse_switch_vlans(
                &device.run("get switch vlan").await.unwrap_or_default(),
            );
            details.ports = crate::fortios::parse_physical_ports(
                &device
                    .run("get switch physical-port")
                    .await
                    .unwrap_or_default(),
            );
        }
        // The routing table, which the collector has read on the
        // FortiGate and FortiSwitch and this never
        // asked for. A VDOM'd FortiGate answers for the VDOM the login lands in.
        if options.details.routes {
            for command in crate::routes::commands_for("fortios") {
                let out = device.run(command).await.unwrap_or_default();
                details.routes.extend(crate::routes::parse_routes(&out));
                details
                    .default_next_hops
                    .extend(crate::defaultroute::table_next_hops(&out));
            }
        }
        Some(FortiFacts {
            addresses: crate::fortios::parse_system_interface(&ifaces),
            neighbors: forti_neighbors,
            heard,
            managed,
            arp: forti_arp,
            arp_all: crate::arp::parse_arp_table_all(&arp_text),
            endpoints,
            access_points,
            learned: forti_learned,
            status,
        })
    } else {
        None
    };

    device.close().await;
    drop(pump);

    if let Some(reason) = without_enable {
        // What the device is counts as read: a firewall names itself, its
        // model and its serial at its user level and refuses every table.
        let nothing_read = crate::dialect::describes(&version).trim().is_empty()
            && identity == crate::dialect::Identity::default()
            && default_next_hop.is_none()
            && stack.is_none()
            && cdp_found.is_empty()
            && lldp_found.is_empty()
            && access_points.is_empty()
            && interfaces.is_empty()
            && arp.is_empty()
            && learned.is_empty()
            && port_channels.is_empty()
            && details.routes.is_empty()
            && details.ports.is_empty()
            && details.vlans.is_empty()
            && details.spanning_tree.is_empty();
        if nothing_read {
            let host = address.to_string();
            return Err(match reason {
                IncompleteReason::EnableMissing => SshError::EnableMissing { host },
                _ => SshError::EnableRefused { host },
            });
        }
        details.incomplete = Some(Incomplete {
            reason,
            not_read: Vec::new(),
        });
    }

    if let Some(u) = &unifi {
        // The address the switch saw each MAC use is what an ARP table is
        // on a device that routes: of several for one MAC, the same choice
        // as from any ARP table.
        for (mac, ips) in &u.bindings {
            if let Some((chosen, _)) = crate::arp::choose_address(ips, near, inside) {
                arp.insert(mac.clone(), chosen.to_string());
            }
            // An address the device's own ARP table has for the MAC is
            // known from ARP; this is the forwarding table's word.
            if !arp_all.contains_key(mac) {
                arp_from_mac_table.insert(mac.clone());
            }
            arp_all.insert(mac.clone(), ips.clone());
        }
        learned.extend(u.learned.iter().cloned());
        // It routes nothing; its gateway is where it sends the rest.
        if default_next_hop.is_none() {
            default_next_hop = u.identity.gateway.clone();
        }
        if details.uptime_seconds.is_none() {
            details.uptime_seconds = u.identity.uptime_seconds;
        }
        details.ports = u.ports.clone();
        details.port_vlans = u.port_vlans.clone();
        details.vlans = u.vlans.clone();
        details.spanning_tree = u.spanning_tree.clone();
    }
    if let Some(f) = &forti {
        arp.extend(f.arp.iter().map(|(k, v)| (k.clone(), v.clone())));
        for (mac, ip) in &f.arp {
            arp_from_mac_table.remove(mac);
            if let Ok(ip) = ip.parse() {
                let ips = arp_all.entry(mac.clone()).or_default();
                if !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
        }
        // The IOS command found nothing on this device because FortiOS does
        // not have it; what the FortiSwitch answered goes into the same list,
        // so port population, uplink detection and attachment all work on it
        // without knowing which platform they came from.
        learned.extend(f.learned.iter().cloned());
    }

    // Every next hop of the default route, from all that was read of it:
    // the one the device is known by first.
    details.default_next_hops = crate::defaultroute::all_next_hops(
        default_next_hop.as_deref(),
        default_paths,
        std::mem::take(&mut details.default_next_hops),
        &details.routes,
    );

    // `show ip interface brief` is rejected there; `show ip` has the
    // same answer in its own table.
    let mut addresses_via = interfaces_via;
    if interfaces.is_empty() && aruba_switch {
        interfaces = crate::arubasw::parse_show_ip(&aruba_ip);
        addresses_via = Some("show ip");
    }
    let mut addresses = addresses_from(&interfaces, address);
    if let Some(f) = &forti {
        if addresses.is_empty() && !f.addresses.is_empty() {
            addresses = f.addresses.clone();
            // The address it answered on is its management address,
            // whatever the interface it is on is called.
            mark_reached_on(&mut addresses, address);
            addresses_via = Some(FORTI_INTERFACES);
        }
    }
    if let Some(u) = &unifi {
        if addresses.is_empty() && !u.addresses.is_empty() {
            addresses = u.addresses.clone();
            addresses_via = Some(crate::unifi::DUMP);
        }
    }
    if addresses.is_empty() {
        addresses_via = None;
        // A platform whose interface table this parser does not understand.
        // The address that worked is still a fact worth keeping.
        addresses.push(DeviceAddress {
            ip: address.to_string(),
            interface: None,
            is_management: true,
        });
    }

    // What each protocol produced and which way of asking it
    // answered. A switch with no neighbours on the diagram is either one that
    // has none or one whose answer was not understood, and only this says
    // which.
    // A dialect may have no reading for a protocol at all (Junos has no
    // CDP), so the first reading is looked up, never indexed.
    let via = |answered: Option<&'static str>, readings: &[crate::dialect::Reading<Neighbor>]| {
        match answered {
            Some(command) if readings.first().is_none_or(|r| r.command != command) => {
                format!(" from `{command}`")
            }
            _ => String::new(),
        }
    };
    crate::say!(
        crate::debuglog::Area::Crawl,
        "{address}: CDP gave {} neighbour(s){}, LLDP gave {}{}; ARP {} entr(ies), MAC table {} entr(ies) on {} port(s)",
        cdp_found.len(),
        via(cdp_via, tables.cdp_readings()),
        lldp_found.len(),
        via(lldp_via, tables.lldp_readings()),
        arp.len(),
        learned.len(),
        crate::mac_table::count_by_port(&learned).len(),
    );
    // What is on the far end of this device's ports, and what was only
    // heard through a switch that is.
    let Heard {
        cabled: mut neighbors,
        mut beyond,
    } = sort_heard(cdp_found, lldp_found);
    for n in &beyond {
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{address}: {} was heard over CDP through the switch LLDP names on the same port: known, not cabled here",
            n.short_name,
        );
    }
    neighbors.extend(access_points);

    // Fill in an address for anything that did not advertise one. Only where
    // there is none: an address a device advertised about itself beats one
    // inferred from a MAC.
    let own_table = |m: &str| {
        arp_all
            .get(m)
            .cloned()
            .map(|ips| (ips, table_of(&arp_from_mac_table, m)))
    };
    fill_from_arp(&mut neighbors, own_table, near, inside);
    fill_from_arp(&mut beyond, own_table, near, inside);

    // The other way round, for a neighbour whose chassis id is a name rather
    // than a MAC. The switch learned exactly one address on that port, so the
    // device on the far end is the one holding it — LABDESKTOP01 announces a
    // name and no address, and this is what finds it.
    //
    // Only where the port has learned exactly one. Two or more and the far end
    // is another switch, and picking one of them would be a guess.
    if !learned.is_empty() && !arp.is_empty() {
        let population = crate::mac_table::count_by_port(&learned);
        for n in &mut neighbors {
            if !n.addresses.is_empty() {
                continue;
            }
            let Some(port) = n.local_interface.as_deref() else {
                continue;
            };
            let on_port: Vec<&crate::mac_table::MacEntry> = learned
                .iter()
                .filter(|e| same_interface(port, &e.port))
                .collect();
            if on_port.len() != 1 {
                continue;
            }
            let entry = on_port[0];
            if population.get(&entry.port).copied().unwrap_or(0) != 1 {
                continue;
            }
            if let Some(ip) = arp.get(&entry.mac) {
                n.addresses.push(DeviceAddress {
                    ip: ip.clone(),
                    interface: None,
                    is_management: true,
                });
                if n.vendor.is_none() {
                    n.vendor = crate::oui::vendor(&entry.mac).map(str::to_string);
                }
            }
        }
    }
    if let Some(f) = &forti {
        if neighbors.is_empty() {
            neighbors = f.neighbors.clone();
        }
    }
    let probe_target = probe_address(&options.address_preference, &addresses, address);

    // What the version text says of the device. FortiOS is known by how it
    // refuses `show version`, and a refusal names no model, no software
    // and no serial: where `get system status` did not either, there is
    // none.
    let said = crate::dialect::describes(&version);
    // "FortiSwitch-224E" classifies where an IOS version banner would.
    let forti_status = forti.as_ref().map(|f| &f.status);
    // The model the device names, or none: a version reply that names
    // none is not called by its first line, which on one platform is an
    // image's path and on another a line of the date. Beside it, where the
    // version text is the only thing to go on, the first line the
    // classifier may still read a family out of (`Cisco Nexus Operating
    // System`, `Arista DCS-…`).
    let (platform, banner) = match forti_status {
        Some(s) if s.model.is_some() => (s.model.clone(), None),
        // Its stack's table states the model, and for a switch in no stack
        // its chassis line does: its `show version` is an image stamp.
        _ if aruba_switch => (
            stack
                .as_ref()
                .and_then(crate::arubasw::model_of)
                .or_else(|| identity.model.clone()),
            None,
        ),
        // And a Dell has no `Model number` line either — it says
        // `System Type`.
        _ if dell.is_some() => (
            crate::dell::model_of(&version).or_else(|| model_in_version(&version)),
            first_line(&version),
        ),
        // The platform's own reading of its model, where it has one.
        _ if identity.model.is_some() => (identity.model.clone(), None),
        _ => (model_in_version(said), first_line(said)),
    };
    let version_line = match forti_status {
        Some(s) if s.version.is_some() => s.version.as_deref(),
        _ if nvue_banner.is_some() => nvue_banner.as_deref(),
        // The platform's own reading of its release, where it has one.
        _ if identity.software.is_some() => identity.software.as_deref(),
        _ => first_line(said),
    };
    let class = match crate::classify::classify(platform.as_deref().or(banner), &[], version_line) {
        // A family that is only ever a switch says so when its
        // model is one the classifier has no word for.
        DeviceClass::Unknown => identity
            .class
            .or_else(|| dialect.default_class())
            .unwrap_or(DeviceClass::Unknown),
        known => known,
    };
    // The classifier has read the model's every word; from here it is
    // written as the other engine writes it.
    let platform = platform.as_deref().and_then(crate::model::written);

    // A port with a discovery neighbour is a link to something that already
    // introduced itself; anything else learned there is behind that device,
    // not attached here. That is observed rather than assumed.
    let mut uplinks: std::collections::HashSet<String> = neighbors
        .iter()
        .filter_map(|n| n.local_interface.clone())
        .collect();
    // A bundle whose member is an uplink is an uplink itself: the MAC table
    // reports addresses learned across a LAG on Po1, not on the member port,
    // and without this the entire far side of the network shows as "attached"
    // to this switch (seen live the first time the lab had a LAG).
    for pc in &port_channels {
        if pc
            .members
            .iter()
            .any(|m| uplinks.iter().any(|u| crate::crawl::same_interface(u, m)))
        {
            uplinks.insert(pc.name.clone());
        }
    }
    let population = crate::mac_table::count_by_port(&learned);
    let mut attached = Vec::new();
    for entry in &learned {
        if uplinks
            .iter()
            .any(|u| crate::crawl::same_interface(u, &entry.port))
        {
            continue;
        }
        attached.push(AttachedDevice {
            address: arp.get(&entry.mac).cloned(),
            vendor: crate::oui::vendor(&entry.mac).map(str::to_string),
            port_population: population.get(&entry.port).copied().unwrap_or(1),
            mac: entry.mac.clone(),
            port: entry.port.clone(),
            hostname: None,
            // A virtual router's address is a router's, and nobody made it.
            class: crate::arp::is_virtual_router_mac(&entry.mac).then_some(DeviceClass::Router),
            vlan: entry.vlan.clone(),
            port_kind: PortKind::SwitchPort,
            access_point: None,
        });
    }
    for a in &mut attached {
        if crate::arp::is_virtual_router_mac(&a.mac) {
            a.vendor = None;
        }
    }

    // A FortiGate already knows what is on the network by name. Merging it
    // here rather than beside it means the attached-device filter, the vendor
    // counts and the drawing all work on one list.
    if let Some(f) = &forti {
        // The routers it forwards through are in its list too, each under
        // its MAC with the address of some host beyond it: not hosts here.
        let next_hops: Vec<&str> = details
            .default_next_hops
            .iter()
            .map(|h| h.address.as_str())
            .chain(
                details
                    .routes
                    .iter()
                    .flat_map(|r| r.next_hops.iter().map(String::as_str)),
            )
            .collect();
        let hosts: Vec<crate::fortios::Endpoint> = f
            .endpoints
            .iter()
            .filter(|e| !seen_through_a_router(e, &f.arp_all, &next_hops))
            .cloned()
            .map(|mut e| {
                // The access point by the name its own device carries.
                e.fortiap_name = access_point_of(&e, &f.access_points);
                e
            })
            .collect();
        merge_endpoints(&mut attached, &hosts);
    }
    // The device itself is not attached to itself: a firewall's own list
    // holds its own name, and a table its own addresses.
    attached.retain(|a| {
        !(a.address
            .as_deref()
            .is_some_and(|ip| ip == address || addresses.iter().any(|own| own.ip == ip))
            || a.hostname
                .as_deref()
                .is_some_and(|name| same_first_label(name, &hostname)))
    });

    // A device this one administers is a relation, kept apart from the
    // cables and listed whatever else is known of it: a wireless
    // controller's access points, and a FortiGate's managed switches and
    // access points, with a cable of their own known or without.
    let (mut managed, neighbors): (Vec<Neighbor>, Vec<Neighbor>) =
        neighbors.into_iter().partition(is_managed_without_a_port);
    if let Some(f) = &forti {
        for m in f
            .managed
            .iter()
            .cloned()
            .chain(managed_access_points(&f.access_points))
        {
            if !managed.iter().any(|known| known.device_id == m.device_id) {
                managed.push(m);
            }
        }
    }
    details.managed = managed.clone();
    // NX-OS prints the device's own address as the way to a network it is
    // on: a connected network has no next hop.
    for r in details
        .routes
        .iter_mut()
        .chain(details.vrf_routes.values_mut().flatten())
        .filter(|r| matches!(r.protocol.as_str(), "connected" | "local"))
    {
        r.next_hops.clear();
    }
    let lldp_read = lldp_read || unifi_heard || forti.as_ref().is_some_and(|f| f.heard);
    details.neighbor_tables = Some(
        [(cdp_read, Protocol::Cdp), (lldp_read, Protocol::Lldp)]
            .into_iter()
            .filter_map(|(read, protocol)| read.then_some(protocol))
            .collect(),
    );

    let reported = forti
        .as_ref()
        .map(|f| reported_access_points(&f.access_points, &hostname))
        .unwrap_or_default();

    // Which reading each field came from. The prompt named it; the
    // version banner said what it is and what it runs; the interface table
    // gave its addresses; `show version` (or the FortiOS status) its uptime.
    let mut evidence = crate::types::EvidenceMap::new();
    // The command that said what it is: the version spelling that
    // answered, `show version` where none did.
    let version_source = format!("ssh:{}", version_via.unwrap_or("show version"));
    // FortiOS says what it is and what it runs in its status, and how long
    // it has been up beside its performance figures.
    let said_in_status = forti_status.is_some_and(|s| s.model.is_some() || s.version.is_some());
    let identity_source = if said_in_status {
        format!("ssh:{FORTI_STATUS}")
    } else {
        version_source.clone()
    };
    evidence.insert(
        "hostname".into(),
        if identity.hostname.is_some() {
            Evidence::now(&version_source).saying(&hostname)
        } else {
            Evidence::now("prompt").saying(&hostname)
        },
    );
    evidence.insert(
        "class".into(),
        Evidence::now(&identity_source).saying(version_line.unwrap_or("")),
    );
    if platform.is_some() {
        evidence.insert(
            "platform".into(),
            Evidence::now(&identity_source).saying(version_line.unwrap_or("")),
        );
    }
    evidence.insert(
        "addresses".into(),
        match addresses_via {
            Some(command) => Evidence::now(&format!("ssh:{command}")),
            // No table of its own was read: the address is the one it
            // answered on.
            None => Evidence::now("ssh:reached-on"),
        },
    );
    if details.uptime_seconds.is_some() {
        evidence.insert(
            "uptime".into(),
            if forti.is_some() {
                Evidence::now(&format!("ssh:{FORTI_PERFORMANCE}"))
            } else {
                Evidence::now(&version_source)
            },
        );
    }
    // What it runs: the platform's own reading where it has one.
    // The release alone, in the one form both engines write, and never a
    // line of the reply as the device wrote it.
    let version = forti_status
        .and_then(|s| s.version.as_deref())
        .or(nvue_banner.as_deref())
        .or(aruba_system.software_revision.as_deref())
        .or(identity.software.as_deref())
        .and_then(crate::release::release_named)
        .or_else(|| crate::release::release_in(said));
    // Everything the crawl goes on from: the cables, what this device
    // administers, and what it heard through another switch.
    let mut known = neighbors.clone();
    known.extend(managed);
    known.extend(beyond);
    details.virtual_addresses =
        crate::virtual_address::heard(arp_all.iter().flat_map(|(mac, ips)| {
            ips.iter()
                .map(move |ip| (mac.as_str(), std::net::IpAddr::V4(*ip), None))
        }));
    if !arp_all.is_empty() {
        details.virtual_tables_read = vec!["arp".into()];
    }

    Ok(Visit {
        family: dialect.family(),
        client,
        arp: arp_all,
        arp_from_mac_table,
        shares,
        reported,
        device: CrawledDevice {
            hostname,
            address: address.to_string(),
            addresses,
            probe_target,
            class,
            platform,
            serial: if aruba_switch {
                serial_field(&aruba_system.serials)
            // `get system status` names it; the collector has read it
            // there and this kept the refusal's empty answer.
            } else if let Some(serial) = forti_status.and_then(|s| s.serial.clone()) {
                Some(serial)
            } else if !identity.serials.is_empty() {
                serial_field(&identity.serials)
            } else {
                serial_field(&serials_in_version(said))
            },
            version,
            neighbors,
            hops,
            reached_by: ReachedBy::Ssh,
            attached,
            port_channels,
            default_next_hop,
            stack,
            details,
            dns_name: None,
            location: None,
            evidence,
        },
        neighbors: known,
    })
}

/// FortiOS's own commands, by name where more than one place needs them.
const FORTI_STATUS: &str = "get system status";
const FORTI_PERFORMANCE: &str = "get system performance status";
const FORTI_INTERFACES: &str = "get system interface";

/// Marks the address a device answered on as its management address, where
/// it is one of the device's own. An address list read off interface names
/// guesses at which one that is; the one that answered is known.
fn mark_reached_on(addresses: &mut [DeviceAddress], reached_on: &str) {
    if addresses.iter().any(|a| a.ip == reached_on) {
        for a in addresses {
            a.is_management = a.ip == reached_on;
        }
    }
}

/// The address a probe aims at: of the kind the run prefers where the
/// device has one, and otherwise the address it answered on. Never
/// whichever happens to be listed first — on a firewall that is the
/// outside interface.
fn probe_address(
    preference: &crate::types::AddressPreference,
    addresses: &[DeviceAddress],
    reached_on: &str,
) -> String {
    preference
        .choose_of_its_kind(addresses)
        .map(|a| a.ip.clone())
        .unwrap_or_else(|| reached_on.to_string())
}

/// Whether an entry in a firewall's device list is something seen through
/// a router rather than a host on the firewall's own networks.
///
/// A firewall learns a MAC from the frames that reach it, and the frames
/// from everything beyond a router carry the router's MAC: the entry under
/// that MAC then holds the address of some host out there. So an entry is
/// not a host here when its MAC is a virtual router's, or when its MAC
/// answers ARP for an address this device forwards to and the entry's own
/// address is none of those the MAC answers for. A router whose entry
/// gives its own address is what it says it is, and stays.
fn seen_through_a_router(
    entry: &crate::fortios::Endpoint,
    arp: &HashMap<String, Vec<std::net::Ipv4Addr>>,
    next_hops: &[&str],
) -> bool {
    if crate::arp::is_virtual_router_mac(&entry.mac) {
        return true;
    }
    let Some(answers_for) = arp.get(&entry.mac) else {
        return false;
    };
    answers_for
        .iter()
        .any(|ip| next_hops.iter().any(|hop| hop.parse() == Ok(*ip)))
        && !entry
            .address
            .as_deref()
            .and_then(|a| a.parse::<std::net::Ipv4Addr>().ok())
            .is_some_and(|a| answers_for.contains(&a))
}

/// Whether two names are one once a domain is taken off either:
/// `FW1.example.net` and `fw1`.
fn same_first_label(a: &str, b: &str) -> bool {
    let label = |s: &str| {
        s.trim()
            .split('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    !label(a).is_empty() && label(a) == label(b)
}

/// Whether a neighbour is one a controller named with no port at either
/// end: a FortiGate's managed switch, a wireless controller's access
/// point. That it exists and whose it is are certain; nothing says what it
/// is plugged into, so it is not a cable from the controller.
pub fn is_managed_without_a_port(n: &Neighbor) -> bool {
    matches!(
        n.discovered_by,
        crate::types::Protocol::FortiLink | crate::types::Protocol::Controller
    ) && n.local_interface.is_none()
        && n.remote_interface.is_none()
}

/// Puts on each device, as a neighbour, the provider's router its default
/// route leaves by, and returns those neighbours.
///
/// A public next hop is never logged in to, and nothing else would put it
/// on the diagram: no CDP or LLDP crosses a provider's hand-off. It is
/// known by its address alone, a router by what a default route is, on the
/// interface the device's own tables place it at, where they do. Every
/// next hop of the default route is one, where the routing table was read.
/// One a reached device owns is that device, and one a neighbour is
/// already known at — by its address, or by the MAC an ARP table (`arp`,
/// each MAC with its addresses) has for it — is that neighbour: neither is
/// added again.
fn name_the_ways_out(
    devices: &mut [CrawledDevice],
    seeds: &[String],
    arp: &std::collections::BTreeMap<String, Vec<std::net::Ipv4Addr>>,
) -> Vec<Neighbor> {
    let owned: HashSet<String> = devices
        .iter()
        .flat_map(|d| own_addresses(d).map(str::to_string))
        .collect();
    let mut named = Vec::new();
    for d in devices.iter_mut() {
        let default_routes: Vec<&crate::routes::Route> = d
            .details
            .routes
            .iter()
            .filter(|r| r.prefix == "0.0.0.0/0")
            .collect();
        let mut hops: Vec<String> = Vec::new();
        for hop in d
            .default_next_hop
            .iter()
            .chain(d.details.default_next_hops.iter().map(|h| &h.address))
            .chain(default_routes.iter().flat_map(|r| r.next_hops.iter()))
        {
            let hop = hop.trim();
            if !is_the_providers(hop, seeds) || owned.contains(hop) || hops.iter().any(|h| h == hop)
            {
                continue;
            }
            // The MACs that answer for the address, in any table read.
            let its_macs: Vec<String> = hop
                .parse::<std::net::Ipv4Addr>()
                .ok()
                .map(|ip| {
                    arp.iter()
                        .filter(|(_, ips)| ips.contains(&ip))
                        .map(|(mac, _)| mac.to_ascii_lowercase())
                        .collect()
                })
                .unwrap_or_default();
            let is_a_neighbour = d.neighbors.iter().chain(&d.details.managed).any(|n| {
                n.addresses.iter().any(|a| a.ip == hop)
                    || [n.chassis_id.as_deref(), n.peer_mac.as_deref()]
                        .into_iter()
                        .flatten()
                        .filter_map(crate::arp::normalise_mac)
                        .any(|m| its_macs.contains(&m))
            });
            if !is_a_neighbour {
                hops.push(hop.to_string());
            }
        }
        for hop in hops {
            // Where the device itself places the address: the interface its
            // ARP entry is on, else the interface its default route names
            // for this next hop, else that of a default route that has
            // this next hop and no other.
            let seen = d
                .attached
                .iter()
                .find(|a| a.address.as_deref() == Some(hop.as_str()));
            let local_interface = seen
                .filter(|a| a.port_kind == PortKind::L3Interface)
                .map(|a| a.port.clone())
                .or_else(|| {
                    d.details
                        .default_next_hops
                        .iter()
                        .find(|h| h.address == hop)
                        .and_then(|h| h.interface.clone())
                })
                .or_else(|| {
                    default_routes
                        .iter()
                        .find(|r| r.next_hops.len() == 1 && r.next_hops[0].trim() == hop)
                        .and_then(|r| r.interface.clone())
                });
            let way_out = Neighbor {
                device_id: hop.clone(),
                short_name: hop.clone(),
                addresses: vec![DeviceAddress::new(hop.clone())],
                local_interface,
                remote_interface: None,
                platform: None,
                capabilities: Vec::new(),
                version: None,
                class: DeviceClass::Router,
                discovered_by: crate::types::Protocol::DefaultRoute,
                serial: None,
                chassis_id: seen.map(|a| a.mac.clone()),
                peer_mac: None,
                address_source: None,
                vendor: seen.and_then(|a| a.vendor.clone()),
            };
            crate::say!(
                crate::debuglog::Area::Crawl,
                "{}: its default route leaves by {hop}{} — drawn as the way out, not logged in to",
                d.hostname,
                way_out
                    .local_interface
                    .as_deref()
                    .map(|i| format!(" on {i}"))
                    .unwrap_or_default(),
            );
            d.neighbors.push(way_out.clone());
            named.push(way_out);
        }
    }
    named
}

/// Takes out of the failures the addresses of devices a controller
/// described, where the failure only says that nothing there takes a login.
///
/// A controller-managed access point offers no login of its own. Dialled
/// because a switch heard it, it was listed as a device the crawl failed to
/// reach beside its own entry as a device the crawl knows. A login it
/// rejected, or one that broke part way, is still a failure: that is about
/// the login, and worth seeing.
///
/// So with another address of a device the crawl reached: dialled before the
/// device had been read, because a route or a neighbour named it, and silent.
/// And with the gateway address a device the crawl reached shares with other
/// routers (`shared`): it is no device of its own.
///
/// Returns each address taken out, with what it is.
fn forget_failures_of_described_devices(
    failures: &mut Vec<CrawlFailure>,
    devices: &[CrawledDevice],
    shared: &HashMap<String, (String, String)>,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    failures.retain(|f| {
        if !matches!(
            f.kind,
            FailureKind::Refused | FailureKind::Unreachable | FailureKind::ReachableNoSsh
        ) {
            return true;
        }
        let Some(known) = devices.iter().find(|d| {
            (d.reached_by == ReachedBy::Reported || d.address != f.address)
                && own_addresses(d).any(|a| a == f.address)
        }) else {
            let Some((hostname, address)) = shared.get(&f.address) else {
            return true;
        };
            crate::say!(
                crate::debuglog::Area::Crawl,
                "{}: the gateway address {hostname} shares with other routers — not counted as failed",
                f.address,
            );
            out.push((
                f.address.clone(),
                format!("the gateway address {hostname} ({address}) shares with other routers"),
            ));
            return false;
        };
        crate::say!(
            crate::debuglog::Area::Crawl,
            "{}: took no login, and is {}, which {} — not counted as failed",
            f.address,
            known.hostname,
            if known.reached_by == ReachedBy::Reported {
                "its controller described"
            } else {
                "was reached on another of its addresses"
            },
        );
        out.push((
            f.address.clone(),
            if known.reached_by == ReachedBy::Reported {
                format!("{}, which its controller describes", known.hostname)
            } else {
                format!("another address of {} ({})", known.hostname, known.address)
            },
        ));
        false
    });
    out
}

/// A reached device's own MACs, as far as it stated them: each
/// spanning-tree bridge address, each stack member's, and each of its
/// ports' where it was asked port by port.
pub(crate) fn own_macs(d: &CrawledDevice) -> impl Iterator<Item = String> + '_ {
    d.details
        .spanning_tree
        .iter()
        .filter_map(|i| i.bridge_address.as_deref())
        .chain(
            d.stack
                .iter()
                .flat_map(|s| s.members.iter().filter_map(|m| m.mac.as_deref())),
        )
        .filter_map(crate::arp::normalise_mac)
        .chain(d.details.own_macs.iter().map(|m| m.mac.clone()))
}

/// Takes out of every device's attached list the sightings that are of a
/// device the crawl knows as a device: one it reached, one a controller
/// described, or one heard as a neighbour — by MAC, by address or by name.
///
/// Only sightings that name no socket go: a firewall's list of the hosts
/// behind an interface or on a wireless network holds every switch and
/// access point on that network too, and says nothing of where they are. A
/// switch port a known device's MAC was learned on stays, because it is
/// evidence of where that device is plugged in. A device's own MAC in its
/// own list is the device itself, and goes whatever the port.
fn forget_known_devices_among_hosts(devices: &mut [CrawledDevice], not_visited: &[Neighbor]) {
    let label = |s: &str| {
        s.trim()
            .split('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    let mut names: HashSet<String> = HashSet::new();
    let mut addresses: HashSet<String> = HashSet::new();
    let mut macs: HashSet<String> = HashSet::new();
    let mut note = |n: &Neighbor| {
        names.insert(label(&n.short_name));
        addresses.extend(n.addresses.iter().map(|a| a.ip.clone()));
        macs.extend(
            [n.chassis_id.as_deref(), n.peer_mac.as_deref()]
                .into_iter()
                .flatten()
                .filter_map(crate::arp::normalise_mac),
        );
    };
    for d in devices.iter() {
        d.neighbors.iter().for_each(&mut note);
        d.details.managed.iter().for_each(&mut note);
    }
    not_visited.iter().for_each(&mut note);
    for d in devices.iter() {
        names.insert(label(&d.hostname));
        names.extend(d.dns_name.as_deref().map(label));
        addresses.extend(own_addresses(d).map(str::to_string));
        macs.extend(own_macs(d));
    }
    names.remove("");
    for d in devices.iter_mut() {
        // A device's own MAC in its own table is the device, on any port.
        let own: HashSet<String> = own_macs(d).collect();
        d.attached.retain(|a| {
            if own.contains(&a.mac) {
                return false;
            }
            a.port_kind == PortKind::SwitchPort
                || !(macs.contains(&a.mac)
                    || a.address
                        .as_deref()
                        .is_some_and(|ip| addresses.contains(ip))
                    || a.hostname
                        .as_deref()
                        .is_some_and(|name| names.contains(&label(name))))
        });
    }
}

/// The first of several spellings whose answer reads to something.
async fn first_reading<T>(
    device: &mut Session,
    commands: &[String],
    read: impl Fn(&str) -> Vec<T>,
) -> Vec<T> {
    for command in commands {
        let found = read(&device.run(command).await.unwrap_or_default());
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// A name a device gave, safe to put back on its command line.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// One VRF's routes on Cumulus: NVUE's RIB as JSON, which
/// names next hops; else the kernel's table, which also does; else NVUE's
/// RIB table, which does not; and NCLU's `net show route` on Cumulus 4.
async fn cumulus_routes(device: &mut Session, vrf: &str) -> Vec<crate::routes::Route> {
    let mut routes = Vec::new();
    for (family, afi) in [(4u8, "ipv4"), (6u8, "ipv6")] {
        let json = device
            .run(&format!("nv show vrf {vrf} router rib {afi} route -o json"))
            .await
            .unwrap_or_default();
        let mut found = crate::nvue::rib(&json, family);
        if found.is_empty() {
            let kernel = if vrf == "default" {
                format!("ip -{family} route show")
            } else {
                format!("ip -{family} route show vrf {vrf}")
            };
            found = crate::nvue::linux_routes(&device.run(&kernel).await.unwrap_or_default());
        }
        if found.is_empty() {
            found = crate::nvue::rib(
                &device
                    .run(&format!("nv show vrf {vrf} router rib {afi} route"))
                    .await
                    .unwrap_or_default(),
                family,
            );
        }
        routes.extend(found);
    }
    if routes.is_empty() && vrf == "default" {
        routes =
            crate::routes::parse_routes(&device.run("net show route").await.unwrap_or_default());
    }
    routes
}

/// Cumulus's tables, each asked as NVUE JSON first and
/// as the table captured from a real switch when the JSON does not read: routes
/// per VRF, the bridge's VLANs and which ports carry them, the port list,
/// spanning tree, and VXLAN when it is on.
async fn read_cumulus_details(
    device: &mut Session,
    wanted: DetailOptions,
    details: &mut DeviceDetails,
) {
    let both = |c: &str| vec![format!("{c} -o json"), c.to_string()];
    if wanted.routes {
        details.routes = cumulus_routes(device, "default").await;
    }
    if wanted.vrfs {
        let vrfs = first_reading(device, &both("nv show vrf"), crate::nvue::vrfs).await;
        for (name, _) in vrfs {
            if name != "default" && plain_name(&name) {
                let routes = cumulus_routes(device, &name).await;
                details.vrf_routes.insert(name, routes);
            }
        }
    }
    if !(wanted.vlans || wanted.spanning_tree || wanted.overlay) {
        return;
    }
    let domain = first_reading(
        device,
        &both("nv show bridge domain"),
        crate::nvue::bridge_domains,
    )
    .await
    .into_iter()
    .find(|d| plain_name(d))
    .unwrap_or_else(|| "br_default".into());
    let vlans = first_reading(
        device,
        &both(&format!("nv show bridge domain {domain} vlan")),
        crate::nvue::vlans,
    )
    .await;
    if wanted.vlans {
        let mut port_vlans = crate::nvue::port_vlans(
            &device
                .run(&format!("nv show bridge domain {domain} port -o json"))
                .await
                .unwrap_or_default(),
        );
        if port_vlans.is_empty() {
            port_vlans = crate::nvue::port_vlans(
                &device
                    .run(&format!("nv show bridge domain {domain} port vlan"))
                    .await
                    .unwrap_or_default(),
            );
        }
        details.vlans = crate::nvue::vlan_list(&vlans, &port_vlans);
        details.port_vlans = port_vlans;
        details.ports = crate::nvue::port_status(
            &first_reading(device, &both("nv show interface"), crate::nvue::ports).await,
        );
    }
    if wanted.spanning_tree {
        let mut stp = device
            .run(&format!("nv show bridge domain {domain} stp -o json"))
            .await
            .unwrap_or_default();
        if crate::nvue::json_of(&stp).is_none() {
            stp = device
                .run(&format!("nv show bridge domain {domain} stp"))
                .await
                .unwrap_or_default();
        }
        let port = device
            .run(&format!("nv show bridge domain {domain} stp port"))
            .await
            .unwrap_or_default();
        details.spanning_tree = crate::nvue::spanning_tree(&stp, &port)
            .into_iter()
            .filter(|t| t.protocol.is_some() || !t.ports.is_empty())
            .collect();
    }
    if wanted.overlay {
        let mut vx = device
            .run("nv show nve vxlan -o json")
            .await
            .unwrap_or_default();
        if crate::nvue::json_of(&vx).is_none() {
            vx = device.run("nv show nve vxlan").await.unwrap_or_default();
        }
        details.overlay = crate::nvue::overlay(crate::nvue::vxlan(&vx), &vlans);
    }
}

/// An AOS-CX switch's tables: every VRF's routes in one
/// listing, `show vlan`, and the ports and their VLANs from `show
/// interface` — the commands and layouts the collector's templates read.
async fn read_arubacx_details(
    device: &mut Session,
    wanted: DetailOptions,
    details: &mut DeviceDetails,
) {
    if wanted.routes || wanted.vrfs {
        for command in ["show ip route all-vrfs", "show ipv6 route all-vrfs"] {
            let out = device.run(command).await.unwrap_or_default();
            for (vrf, route) in crate::arubacx::parse_routes_by_vrf(&out) {
                if vrf == "default" {
                    if wanted.routes {
                        details.routes.push(route);
                    }
                } else if wanted.vrfs && vrf != "mgmt" {
                    details.vrf_routes.entry(vrf).or_default().push(route);
                }
            }
        }
    }
    if wanted.vlans {
        details.vlans =
            crate::arubacx::parse_vlans(&device.run("show vlan").await.unwrap_or_default());
        let ports = crate::arubacx::parse_show_interface(
            &device.run("show interface").await.unwrap_or_default(),
        );
        details.port_vlans = crate::arubacx::port_vlans(&ports);
        details.ports = crate::arubacx::port_status(&ports);
    }
}

/// Reads the tables a run asked for. Every command is best effort: a platform
/// that rejects one gives an empty part, never a failed visit.
///
/// `platform` is the dialect the visit settled on. It is not read off
/// `version` again here: a shell that named no platform has no banner, and
/// an empty banner read a second time is the unrecognised dialect, whose
/// every command that shell refuses.
async fn read_details(
    device: &mut Session,
    platform: &dyn crate::dialect::Dialect,
    version: &str,
    wanted: DetailOptions,
) -> DeviceDetails {
    let mut details = DeviceDetails {
        uptime_seconds: crate::uptime::parse_uptime(version),
        ..DeviceDetails::default()
    };
    if platform.asks_nothing() {
        return details;
    }
    // Cumulus is read its own way, NVUE first; nothing below is a
    // spelling it answers.
    if platform.family() == crate::dialect::Family::Cumulus {
        read_cumulus_details(device, wanted, &mut details).await;
        return details;
    }
    // And AOS-CX its own way, with the spellings the collector
    // reads it with.
    if platform.family() == crate::dialect::Family::ArubaOsCx {
        read_arubacx_details(device, wanted, &mut details).await;
        return details;
    }
    // A UniFi switch's shell has none of the commands below, in any
    // spelling: what `crawl::visit` reads of it, its ports, VLANs and
    // spanning tree included, is all it is asked.
    if platform.family() == crate::dialect::Family::Unifi {
        return details;
    }
    if wanted.routes {
        for command in platform.route_commands() {
            let out = device.run(command).await.unwrap_or_default();
            details.routes.extend(crate::routes::parse_routes(&out));
            // The default route's paths, each with its own interface,
            // which a route's one interface cannot hold.
            details
                .default_next_hops
                .extend(crate::defaultroute::table_next_hops(&out));
        }
        // And where a policy would be consulted before that table.
        for reading in platform.policy_route_readings() {
            let out = device.run(reading.command).await.unwrap_or_default();
            details.policy_routes.extend((reading.parse)(&out));
        }
    }
    // Each VRF's own table. Read after the global one so a device
    // that does not know the command has already answered everything else.
    if wanted.vrfs {
        let dialect = platform.vrf();
        let listing = device.run(dialect.list_command()).await.unwrap_or_default();
        let vrfs = crate::vrftables::parse_vrf_list(&listing, dialect);

        // One command for every table where the platform has one. A
        // Nexus with six VRFs is six round trips the other way, and the
        // answer carries the empty VRFs too.
        let mut answered = false;
        if !vrfs.is_empty() {
            if let Some(command) = dialect.all_command() {
                let out = device.run(command).await.unwrap_or_default();
                let tables = crate::vrftables::parse_vrf_tables(&out);
                if !tables.is_empty() {
                    for (name, routes) in tables {
                        // The global table is already collected by `routes`
                        // above and is not a VRF (`is_global`).
                        if crate::vrftables::is_global(&name) {
                            continue;
                        }
                        details.vrf_routes.insert(name, routes);
                    }
                    answered = true;
                }
            }
        }

        // One at a time: the platform has no all-command, or it refused.
        // FortiOS is skipped rather than asked: a VDOM is entered, not named
        // on a command, so the same line would be run once per VDOM and
        // answer with the current one's table every time.
        if !answered && dialect.reads_tables_by_name() {
            for vrf in vrfs {
                let command = dialect.table_command(&vrf.name);
                let table = device.run(&command).await.unwrap_or_default();
                let routes = crate::vrftables::parse_vrf_table(&table);
                // A VRF that answered with nothing is still a VRF the device
                // has, and recording it empty is how the path engine can say
                // "that VRF has no route to this" instead of "no such VRF".
                details.vrf_routes.insert(vrf.name, routes);
            }
        }
    }

    // VTEPs, VNIs and the EVPN routes that say what is behind each.
    if wanted.overlay {
        let dialect = platform.overlay();
        let mut found = crate::overlay::Overlay::default();
        for command in dialect.commands() {
            let out = device.run(command).await.unwrap_or_default();
            if crate::fortios::rejected_command(&out) || out.contains("Invalid input") {
                continue;
            }
            if command.contains("vni") {
                found.segments = crate::overlay::parse_vni_table(&out);
            } else if command.contains("peer")
                || command.contains("vtep")
                || command.contains("end-point")
            {
                found.peers = crate::overlay::parse_peers(&out);
            } else if command.contains("evpn") {
                found.learned = crate::overlay::parse_evpn(&out);
            }
        }
        // The source address the fabric tunnels to. Taken from the interface
        // the device itself calls its NVE source, which is the only place it
        // is stated rather than inferred.
        if !found.segments.is_empty() || !found.peers.is_empty() {
            let out = device
                .run(crate::overlay::SOURCE_COMMAND)
                .await
                .unwrap_or_default();
            found.vtep = crate::overlay::parse_source_interface(&out);
            details.overlay = Some(found);
        }
        // OTV lives on a Nexus 7000 and nowhere else this reads;
        // asked by platform so no other device pays three rejected commands.
        if platform.family() == crate::dialect::Family::CiscoNxOs {
            let overlays =
                crate::otv::parse_show_otv(&device.run("show otv").await.unwrap_or_default());
            if !overlays.is_empty() {
                details.otv = Some(crate::otv::Otv {
                    overlays,
                    adjacencies: crate::otv::parse_adjacency(
                        &device.run("show otv adjacency").await.unwrap_or_default(),
                    ),
                    routes: crate::otv::parse_route(
                        &device.run("show otv route").await.unwrap_or_default(),
                    ),
                });
            }
        }
    }

    // A platform that does not answer Cisco's spellings is asked none
    // of the details below — its own readers come with its dialect, and until
    // one exists the honest answer is nothing, not a table of refusals.
    if !platform.reads_cisco_details() {
        return details;
    }
    if wanted.spanning_tree {
        let out = device.run(crate::stp::COMMAND).await.unwrap_or_default();
        details.spanning_tree = crate::stp::parse_spanning_tree(&out);
        details.spanning_tree_off =
            details.spanning_tree.is_empty() && crate::stp::says_it_runs_none(&out);
    }
    if wanted.vlans {
        // In the platform's own spelling: NX-OS rejects the plural.
        let [ask_vlans, ask_trunks, ask_status] = crate::vlans::commands_for(platform.family());
        let brief = device.run(ask_vlans).await.unwrap_or_default();
        let trunks = device.run(ask_trunks).await.unwrap_or_default();
        let status = device.run(ask_status).await.unwrap_or_default();
        details.vlans = crate::vlans::parse_vlan_brief(&brief);
        // ArubaOS-Switch spells it `show vlans` and answers with a
        // table, not Cisco's listing.
        if details.vlans.is_empty() {
            details.vlans =
                crate::arubasw::parse_vlans(&device.run("show vlans").await.unwrap_or_default());
        }
        // OS10's own `show vlan`, whose rows carry a code marker.
        if details.vlans.is_empty() && crate::dell::detect(version).is_some() {
            details.vlans =
                crate::dell::parse_vlans(&device.run("show vlan").await.unwrap_or_default());
        }
        details.ports = crate::vlans::parse_interface_status(&status);
        // ArubaOS-Switch answers `show interfaces status` too, in a
        // shape the Cisco parser was never written for, so its answer is not
        // trusted; `show interfaces brief` is the table this platform means.
        if crate::arubasw::is_arubaos_switch(version) {
            details.ports = crate::arubasw::parse_interfaces_brief(
                &device
                    .run("show interfaces brief")
                    .await
                    .unwrap_or_default(),
            );
        }
        details.port_vlans =
            crate::vlans::port_vlans(&details.ports, &crate::vlans::parse_trunks(&trunks));
        // Errors per port, read with the ports.
        let interfaces = device
            .run(crate::counters::COMMAND)
            .await
            .unwrap_or_default();
        details.counters = crate::counters::parse_interface_counters(&interfaces);
    }
    details
}

/// What a UniFi switch's own commands said: the two replies that hold its
/// neighbours read together, its MAC table, the address it saw each MAC
/// use, and its ports, VLANs and spanning tree where the run asked.
struct UnifiFacts {
    ports: Vec<crate::vlans::PortStatus>,
    port_vlans: Vec<crate::vlans::PortVlans>,
    vlans: Vec<crate::vlans::Vlan>,
    spanning_tree: Vec<crate::stp::StpInstance>,
    identity: crate::unifi::Identity,
    addresses: Vec<DeviceAddress>,
    neighbors: Vec<Neighbor>,
    learned: Vec<crate::mac_table::MacEntry>,
    bindings: Vec<(String, Vec<std::net::Ipv4Addr>)>,
}

/// Whether this is a FortiSwitch rather than a FortiGate.
///
/// The two share a command language and disagree about most of it: a
/// FortiSwitch has ports and VLANs of its own, a FortiGate has managed
/// switches and access points, and each rejects the other's questions.
fn is_fortiswitch(status: &crate::fortios::SystemStatus) -> bool {
    status
        .model
        .as_deref()
        .is_some_and(|m| m.to_ascii_lowercase().contains("fortiswitch"))
}

/// What a FortiOS device answered, once it has been asked in its own language.
struct FortiFacts {
    /// The switches it manages over FortiLink, from its configuration.
    managed: Vec<Neighbor>,
    status: crate::fortios::SystemStatus,
    addresses: Vec<DeviceAddress>,
    neighbors: Vec<Neighbor>,
    /// Whether it answered for its LLDP neighbours, any or none.
    heard: bool,
    arp: std::collections::HashMap<String, String>,
    /// Every address each MAC answered for, to tell whose MAC a router's is.
    arp_all: HashMap<String, Vec<std::net::Ipv4Addr>>,
    endpoints: Vec<crate::fortios::Endpoint>,
    access_points: Vec<crate::fortios::AccessPoint>,
    /// MACs a FortiSwitch has learned on its ports, which is the same
    /// evidence `show mac address-table` gives on IOS and which FortiOS
    /// rejects.
    learned: Vec<crate::mac_table::MacEntry>,
}

/// A FortiGate's hardware switches and aggregates, each aggregate with its
/// members as `diagnose netlink aggregate name` gives them, as the catalog
/// collector asks them. No more than
/// [`crate::fortigate_ports::MAX_AGGREGATES`] are asked about, and a name
/// that could not be one word of a command is never sent.
async fn read_port_groups(device: &mut Session) -> Vec<crate::fortigate_ports::PortGroup> {
    use crate::fortigate_ports as ports;
    let mut groups =
        ports::parse_virtual_switches(&device.run(ports::VIRTUAL_SWITCH).await.unwrap_or_default());
    let mut aggregates =
        ports::parse_aggregate_list(&device.run(ports::AGGREGATE_LIST).await.unwrap_or_default());
    for agg in aggregates
        .iter_mut()
        .filter(|a| crate::fortios::nic_name_can_be_sent(&a.name))
        .take(ports::MAX_AGGREGATES)
    {
        let page = device
            .run(&format!("{} {}", ports::AGGREGATE_NAME, agg.name))
            .await
            .unwrap_or_default();
        agg.members = ports::parse_aggregate_members(&page);
    }
    groups.extend(aggregates);
    groups
}

/// The MAC of each NIC a FortiGate lists: the list, then one question for
/// each name it gave, as the catalog collector asks them. No more than
/// [`crate::fortios::MAX_NICS`] names are asked about, and a name that
/// could not be one word of a command is never sent. A name the device
/// then refuses, or whose page gives no address, adds nothing.
async fn read_nic_macs(device: &mut Session, address: &str) -> Vec<crate::ifmacs::OwnMac> {
    let Ok(list) = device.run(crate::fortios::HARDWARE_NIC).await else {
        return Vec::new();
    };
    let names: Vec<String> = crate::fortios::parse_hardware_nic_list(&list)
        .into_iter()
        .filter(|name| crate::fortios::nic_name_can_be_sent(name))
        .collect();
    let left_out = names.len().saturating_sub(crate::fortios::MAX_NICS);
    let mut found: Vec<crate::ifmacs::OwnMac> = Vec::new();
    for name in names.into_iter().take(crate::fortios::MAX_NICS) {
        // A session that broke answers nothing more: the rest are not asked.
        let Ok(page) = device
            .run(&format!("{} {name}", crate::fortios::HARDWARE_NIC))
            .await
        else {
            break;
        };
        let mac = crate::fortios::parse_hardware_nic(&page)
            .and_then(|nic| crate::arp::normalise_mac(&nic.mac));
        if let Some(mac) = mac {
            found.push(crate::ifmacs::OwnMac { port: name, mac });
        }
    }
    crate::say!(
        crate::debuglog::Area::Crawl,
        "{address}: {} of its NICs gave their own MAC{}",
        found.len(),
        if left_out > 0 {
            format!(
                "; {left_out} more were listed and not asked about, past the {} one device is asked of",
                crate::fortios::MAX_NICS
            )
        } else {
            String::new()
        },
    );
    found
}

/// Everything the FortiGate knows about what is on the network.
///
/// This is the one command that turns a MAC address into a named device with
/// an operating system and a hardware type, which is what an accurate diagram
/// of endpoints needs and what an OUI lookup alone cannot give.
///
/// The list comes a page at a time with a question between pages. A session
/// that answers the question returns the whole list; only where it returned
/// at the question is the next page asked for.
async fn read_device_store(device: &mut Session) -> Vec<crate::fortios::Endpoint> {
    let Ok(first) = device
        .run("diagnose user-device-store device memory list")
        .await
    else {
        return Vec::new();
    };
    let mut list = crate::fortios::PagedList::new(first);
    while list.wants_next() {
        list.page(device.run("y").await.ok());
    }
    crate::fortios::parse_device_store(&list.into_text())
}

/// Turns the access points a FortiGate manages into devices for the diagram.
///
/// The tunnel from the FortiGate to an AP runs over the network and is not a
/// cable, so no link to the FortiGate is produced. The AP's own LLDP is a
/// cable, and it becomes the AP's neighbour — which is how a switch that
/// answers nothing else ends up correctly drawn, attached to the right port.
fn reported_access_points(
    aps: &[crate::fortios::AccessPoint],
    controller: &str,
) -> Vec<CrawledDevice> {
    aps.iter()
        .filter_map(|ap| {
            // Without an address there is nothing to probe and nothing to
            // fold against; the name alone would make a node that cannot be
            // checked or matched.
            let address = ap.address.clone()?;
            Some(CrawledDevice {
                hostname: ap.name.clone(),
                addresses: vec![DeviceAddress {
                    ip: address.clone(),
                    interface: None,
                    is_management: true,
                }],
                probe_target: address.clone(),
                address,
                class: DeviceClass::AccessPoint,
                platform: ap
                    .software_version
                    .as_deref()
                    .and_then(|v| v.split('-').next())
                    .map(str::to_string),
                // Reported by its controller, never logged into.
                serial: None,
                version: ap.software_version.clone(),
                neighbors: ap.uplink.clone().into_iter().collect(),
                hops: 0,
                reached_by: ReachedBy::Reported,
                // A neighbour said this exists. It was never asked anything.
                default_next_hop: None,
                stack: None,
                attached: Vec::new(),
                port_channels: Vec::new(),
                details: DeviceDetails::default(),
                dns_name: None,
                location: None,
                // Everything here is the controller's word for it.
                evidence: crate::types::EvidenceMap::from([
                    (
                        "hostname".to_string(),
                        Evidence::from_device("fortigate:wtp", controller).saying(&ap.name),
                    ),
                    (
                        "class".to_string(),
                        Evidence::from_device("fortigate:wtp", controller),
                    ),
                    (
                        "addresses".to_string(),
                        Evidence::from_device("fortigate:wtp", controller),
                    ),
                ]),
            })
        })
        .collect()
}

/// A MAC of twelve hexadecimal digits as six pairs with colons, the form
/// a chassis id is written in.
fn mac_with_colons(hex: &str) -> String {
    hex.as_bytes()
        .chunks(2)
        .map(|pair| String::from_utf8_lossy(pair).into_owned())
        .collect::<Vec<_>>()
        .join(":")
}

/// The access points a FortiGate manages, as the relation each is: named
/// by its controller, with no port at either end. Every one the controller
/// lists, whether or not its own wired port names what it is plugged into
/// and whether or not it gave an address: the cable is the access point's
/// own neighbour, and the relation is the controller's to state.
fn managed_access_points(aps: &[crate::fortios::AccessPoint]) -> Vec<Neighbor> {
    aps.iter()
        .map(|ap| Neighbor {
            device_id: ap.name.clone(),
            short_name: ap.name.clone(),
            addresses: ap
                .address
                .as_deref()
                .map(DeviceAddress::management)
                .into_iter()
                .collect(),
            local_interface: None,
            remote_interface: None,
            platform: ap
                .software_version
                .as_deref()
                .and_then(|v| v.split('-').next())
                .map(str::to_string),
            capabilities: Vec::new(),
            version: ap.software_version.clone(),
            class: DeviceClass::AccessPoint,
            discovered_by: crate::types::Protocol::Controller,
            serial: ap.serial.clone(),
            chassis_id: ap.mac.as_deref().map(mac_with_colons),
            peer_mac: None,
            address_source: None,
            vendor: ap
                .mac
                .as_deref()
                .and_then(crate::oui::vendor)
                .map(str::to_string),
        })
        .collect()
}

/// Folds a second list of endpoints into the first, matching on MAC.
///
/// The device store and the lease list overlap: the same laptop is in both.
/// Whichever answered first keeps its fields, and the second only fills gaps,
/// so a richer source is never overwritten by a thinner one.
fn merge_endpoint_lists(
    into: &mut Vec<crate::fortios::Endpoint>,
    extra: Vec<crate::fortios::Endpoint>,
) {
    for e in extra {
        let Some(existing) = into.iter_mut().find(|x| x.mac == e.mac) else {
            into.push(e);
            continue;
        };
        if existing.address.is_none() {
            existing.address = e.address;
        }
        if existing.hostname.is_none() {
            existing.hostname = e.hostname;
        }
        if existing.os_name.is_none() {
            existing.os_name = e.os_name;
        }
        if existing.interface.is_none() {
            existing.interface = e.interface;
        }
        if existing.fortiap_ssid.is_none() {
            existing.fortiap_ssid = e.fortiap_ssid;
        }
        if existing.fortiap_name.is_none() {
            existing.fortiap_name = e.fortiap_name;
        }
        if existing.fortiap_id.is_none() {
            existing.fortiap_id = e.fortiap_id;
        }
    }
}

/// The access point a wireless client is on, by the name the controller
/// gives it, which is the name the access point's own device carries.
///
/// The device store names the access point and gives its id; a lease gives
/// the id alone, which is the access point's serial. A name the controller
/// lists is that access point; an id is the access point with that serial;
/// and a name the store gives for an access point the controller's status
/// does not list is kept as the store wrote it. An id nothing names is no
/// name, and a client with neither is not a wireless client.
fn access_point_of(
    client: &crate::fortios::Endpoint,
    access_points: &[crate::fortios::AccessPoint],
) -> Option<String> {
    let named = client.fortiap_name.as_deref();
    let by_name = named.and_then(|name| access_points.iter().find(|ap| ap.name == name));
    let by_serial = || {
        [client.fortiap_id.as_deref(), named]
            .into_iter()
            .flatten()
            .find_map(|id| {
                access_points.iter().find(|ap| {
                    ap.serial
                        .as_deref()
                        .is_some_and(|serial| serial.eq_ignore_ascii_case(id))
                })
            })
    };
    by_name
        .or_else(by_serial)
        .map(|ap| ap.name.clone())
        .or_else(|| client.fortiap_name.clone())
}

/// Folds what the FortiGate knows into what the switches saw.
///
/// The same physical device usually appears in both: a MAC in a switch's
/// table, and a named record in the FortiGate's store. Matching on MAC is
/// what keeps that one device instead of two, and the FortiGate's name and
/// class win because it actually knows, where the switch only inferred.
fn merge_endpoints(attached: &mut Vec<AttachedDevice>, endpoints: &[crate::fortios::Endpoint]) {
    for e in endpoints {
        // The FortiGate's own words first — "Printer" is a fact about
        // the device where an OUI is a fact about who made the chip in it —
        // and the vendor only where it said nothing. This is the turn that
        // `endpoint_class`'s own doc comment promised and nothing took.
        let vendor_now = e
            .hardware_vendor
            .clone()
            .or_else(|| crate::oui::vendor(&e.mac).map(str::to_string));
        let class = crate::fortios::endpoint_class(e).or_else(|| {
            vendor_now
                .as_deref()
                .and_then(crate::classify::class_from_vendor)
        });
        if let Some(existing) = attached.iter_mut().find(|a| a.mac == e.mac) {
            if existing.address.is_none() {
                existing.address.clone_from(&e.address);
            }
            if existing.hostname.is_none() {
                existing.hostname.clone_from(&e.hostname);
            }
            if existing.class.is_none() {
                existing.class = class;
            }
            if existing.access_point.is_none() {
                existing.access_point.clone_from(&e.fortiap_name);
            }
            continue;
        }
        // A record that names neither an interface nor a wireless network
        // says a device exists and not where: it is no sighting of one
        // attached here, and what it knows was given above to a sighting
        // that has a place.
        if e.interface.is_none() && e.fortiap_ssid.is_none() {
            continue;
        }
        attached.push(AttachedDevice {
            mac: e.mac.clone(),
            // The interface the FortiGate saw it on, or the SSID when it came
            // in over wireless and there is no wired port to name.
            port: e
                .interface
                .clone()
                .or_else(|| e.fortiap_ssid.clone())
                .unwrap_or_default(),
            address: e.address.clone(),
            vendor: vendor_now,
            hostname: e.hostname.clone(),
            class,
            // A FortiGate interface carries a whole network, so this is not a
            // port count and must not be read as one.
            port_population: 0,
            vlan: None,
            // The wireless network it joined, or the interface whose
            // network it is in: neither is a socket.
            port_kind: if e.fortiap_ssid.is_some() {
                PortKind::Ssid
            } else {
                PortKind::L3Interface
            },
            access_point: e.fortiap_name.clone(),
        });
    }
}

/// Names the port at the far end of each cable as the device it is on does.
///
/// What a neighbour says of its port is its own to choose: an ifIndex, a
/// MAC, or what somebody typed on it. Where the neighbour was read too and
/// lists this device on this very port, the port it lists it on is the far
/// end, whatever its advertisement called it. One cable is then one cable
/// from both ends, and is drawn once.
fn name_the_far_ports(devices: &mut [CrawledDevice]) {
    // By (who lists it, whom it lists): its own port, and the other's.
    type Ends = Vec<(String, String)>;
    let name = |d: &CrawledDevice| crate::cdp::short_name(&d.hostname).to_ascii_lowercase();
    let mut twins: HashMap<String, usize> = HashMap::new();
    let mut listed: HashMap<(String, String), Ends> = HashMap::new();
    for d in devices.iter() {
        let me = name(d);
        *twins.entry(me.clone()).or_default() += 1;
        for n in &d.neighbors {
            if !matches!(n.discovered_by, Protocol::Cdp | Protocol::Lldp) {
                continue;
            }
            if let (Some(local), Some(remote)) = (&n.local_interface, &n.remote_interface) {
                listed
                    .entry((me.clone(), n.short_name.to_ascii_lowercase()))
                    .or_default()
                    .push((local.clone(), remote.clone()));
            }
        }
    }
    for d in devices.iter_mut() {
        let me = name(d);
        // Two devices of one name: whose port it is, nothing says.
        if twins.get(&me) != Some(&1) {
            continue;
        }
        for n in &mut d.neighbors {
            let them = n.short_name.to_ascii_lowercase();
            if twins.get(&them) != Some(&1)
                || !matches!(n.discovered_by, Protocol::Cdp | Protocol::Lldp)
            {
                continue;
            }
            let Some(local) = n.local_interface.as_deref() else {
                continue;
            };
            let Some(ends) = listed.get(&(them, me.clone())) else {
                continue;
            };
            let mut on = ends
                .iter()
                .filter(|(_, remote)| same_interface(remote, local))
                .map(|(theirs, _)| theirs);
            let (Some(theirs), None) = (on.next(), on.next()) else {
                continue;
            };
            if !n
                .remote_interface
                .as_deref()
                .is_some_and(|said| same_interface(said, theirs))
            {
                n.remote_interface = Some(theirs.clone());
            }
        }
    }
}

/// Combines what the two protocols saw of the same link.
///
/// A device running both advertises the same neighbour twice. Keying on the
/// neighbour name and the local port keeps one entry per adjacency; CDP is
/// preferred where they disagree because it carries a platform string and LLDP
/// does not, but an LLDP-only neighbour is kept — that is the whole reason for
/// asking both.
pub fn merge_neighbors(cdp: Vec<Neighbor>, lldp: Vec<Neighbor>) -> Vec<Neighbor> {
    let same = |a: &Neighbor, b: &Neighbor| {
        a.short_name.eq_ignore_ascii_case(&b.short_name)
            && same_interface(
                a.local_interface.as_deref().unwrap_or(""),
                b.local_interface.as_deref().unwrap_or(""),
            )
    };

    let mut merged: Vec<Neighbor> = Vec::new();

    for mut n in cdp {
        n.addresses.retain(|a| can_name_a_box(&a.ip));
        merged.push(n);
    }
    for mut n in lldp {
        n.addresses.retain(|a| can_name_a_box(&a.ip));
        if let Some(existing) = merged.iter_mut().find(|e| same(e, &n)) {
            // Fill gaps CDP left rather than discarding the LLDP view entirely.
            if existing.addresses.is_empty() && !n.addresses.is_empty() {
                existing.addresses = std::mem::take(&mut n.addresses);
            }
            if existing.remote_interface.is_none() {
                existing.remote_interface = n.remote_interface.take();
            }
            continue;
        }
        merged.push(n);
    }
    merged
}

/// What a device's two neighbour tables amount to.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Heard {
    /// What is on the far end of this device's own ports, one entry per
    /// adjacency ([`merge_neighbors`]).
    pub cabled: Vec<Neighbor>,
    /// What was heard on a port through the switch that is plugged into
    /// it. Each is a device worth knowing and following, and none is on
    /// the far end of a cable from here, so none keeps the port it was
    /// heard on.
    pub beyond: Vec<Neighbor>,
}

/// Sorts what CDP and LLDP reported into what is cabled to this device and
/// what was only heard through another switch.
///
/// A switch that does not speak CDP forwards CDP frames like any other
/// multicast, so a CDP speaker behind it is heard on the port the switch is
/// on. LLDP frames are not forwarded by a bridge: the LLDP neighbour on a
/// port is the box on the far end of the cable. So where LLDP names a
/// bridge on a port and CDP names a different box there, the CDP box is
/// behind the bridge.
///
/// Only where the evidence is whole: the bridge was not itself heard over
/// CDP on that port (one that speaks CDP does not pass another's on), and
/// the CDP box was not also heard over LLDP there (its LLDP frames arriving
/// means nothing in between stops them).
pub fn sort_heard(cdp: Vec<Neighbor>, lldp: Vec<Neighbor>) -> Heard {
    let on_one_port = |a: &Neighbor, b: &Neighbor| match (
        a.local_interface.as_deref(),
        b.local_interface.as_deref(),
    ) {
        (Some(x), Some(y)) => same_interface(x, y),
        _ => false,
    };
    let one_box = |a: &Neighbor, b: &Neighbor| {
        let mac = |n: &Neighbor| n.chassis_id.as_deref().and_then(crate::arp::normalise_mac);
        a.short_name.eq_ignore_ascii_case(&b.short_name)
            || matches!((mac(a), mac(b)), (Some(x), Some(y)) if x == y)
            || a.addresses
                .iter()
                .any(|x| can_name_a_box(&x.ip) && b.addresses.iter().any(|y| x.ip == y.ip))
    };
    let is_bridge = |n: &Neighbor| {
        n.capabilities
            .iter()
            .any(|c| c.eq_ignore_ascii_case("b") || c.eq_ignore_ascii_case("bridge"))
    };
    let through_a_bridge = |heard: &Neighbor| {
        !lldp
            .iter()
            .any(|l| on_one_port(l, heard) && one_box(l, heard))
            && lldp.iter().any(|bridge| {
                on_one_port(bridge, heard)
                    && is_bridge(bridge)
                    && !cdp
                        .iter()
                        .any(|c| on_one_port(c, bridge) && one_box(c, bridge))
            })
    };
    let behind: Vec<bool> = cdp.iter().map(through_a_bridge).collect();
    let mut direct = Vec::new();
    let mut beyond = Vec::new();
    for (mut n, behind) in cdp.into_iter().zip(behind) {
        if behind {
            n.addresses.retain(|a| can_name_a_box(&a.ip));
            n.local_interface = None;
            beyond.push(n);
        } else {
            direct.push(n);
        }
    }
    Heard {
        cabled: merge_neighbors(direct, lldp),
        beyond,
    }
}

/// A neighbour heard with no address, waiting for an ARP table that has
/// it: the neighbour, the name and address of the device that heard it,
/// that device's hop, and the chain to reach what is behind it.
type Unresolved = (Neighbor, String, String, usize, Arc<Vec<HopLink>>);

/// The kind of table that gave a MAC its addresses, as a neighbour's
/// `address_source` says it: an ARP table.
pub const FROM_ARP: &str = "arp";
/// A forwarding table that lists the address each MAC was seen using.
pub const FROM_MAC_TABLE: &str = "mac_table";

/// Which kind of table gave `mac` its addresses, given the MACs only a
/// forwarding table gave any.
fn table_of(only_forwarding: &HashSet<String>, mac: &str) -> &'static str {
    if only_forwarding.contains(mac) {
        FROM_MAC_TABLE
    } else {
        FROM_ARP
    }
}

/// Adds the gateway addresses one device answers for with others to the
/// run's: what its ARP table lists as its own under a group's MAC, and what
/// its routing table reaches by itself, which is how NX-OS shows a group's.
fn note_shared(shared: &mut HashMap<String, (String, String)>, visit: &Visit) {
    let d = &visit.device;
    let by_itself = d.details.routes.iter().filter_map(|r| {
        let ip = r.prefix.strip_suffix("/32")?;
        (r.next_hops.len() == 1 && r.next_hops[0] == ip).then(|| ip.to_string())
    });
    for ip in visit
        .shares
        .iter()
        .map(|ip| ip.to_string())
        .chain(by_itself)
    {
        shared
            .entry(ip)
            .or_insert_with(|| (d.hostname.clone(), d.address.clone()));
    }
}

/// Adds one device's table of MACs and addresses to the run's, and keeps
/// which MACs only a forwarding table has given an address: one an ARP
/// table has too is known from ARP.
fn add_to_arp_book(
    book: &mut std::collections::BTreeMap<String, Vec<std::net::Ipv4Addr>>,
    only_forwarding: &mut HashSet<String>,
    visit: &Visit,
) {
    for (mac, ips) in &visit.arp {
        if !visit.arp_from_mac_table.contains(mac) {
            only_forwarding.remove(mac);
        } else if !book.contains_key(mac) {
            only_forwarding.insert(mac.clone());
        }
        let known = book.entry(mac.clone()).or_default();
        for ip in ips {
            if !known.contains(ip) {
                known.push(*ip);
            }
        }
    }
}

/// Fills in the addresses of each neighbour that advertised none, from a
/// table of MACs and addresses: by its chassis MAC, then by the MAC its
/// frames came from. `lookup` gives a MAC's addresses and the kind of
/// table they came from, [`FROM_ARP`] or [`FROM_MAC_TABLE`]. Of several
/// addresses for one MAC the one [`crate::arp::choose_address`] picks is
/// the management address and the others are kept beside it, and the
/// neighbour says which kind of table its address came from. Returns how
/// many were filled.
pub fn fill_from_arp(
    neighbors: &mut [Neighbor],
    lookup: impl Fn(&str) -> Option<(Vec<std::net::Ipv4Addr>, &'static str)>,
    near: Option<std::net::Ipv4Addr>,
    inside: impl Fn(std::net::Ipv4Addr) -> bool,
) -> usize {
    let mut filled = 0;
    for n in neighbors.iter_mut().filter(|n| n.addresses.is_empty()) {
        let found = [n.chassis_id.as_deref(), n.peer_mac.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(crate::arp::normalise_mac)
            .find_map(|m| lookup(&m).filter(|(ips, _)| !ips.is_empty()));
        let Some((ips, table)) = found else {
            continue;
        };
        let Some((chosen, rest)) = crate::arp::choose_address(&ips, near, &inside) else {
            continue;
        };
        n.addresses
            .push(DeviceAddress::management(chosen.to_string()));
        n.addresses
            .extend(rest.iter().map(|ip| DeviceAddress::new(ip.to_string())));
        n.address_source = Some(table.into());
        filled += 1;
    }
    filled
}

/// Leaves in a neighbour's `version` what it runs, where LLDP gave a
/// whole system description there: the version
/// [`crate::lldp::model_and_version`] reads in it, and nothing where the
/// description names none. Only what LLDP heard: a CDP neighbour's version
/// is the banner CDP carries, and a controller's word for a version is one.
///
/// Its platform becomes the model the words it was heard by name, or
/// nothing ([`crate::model::model_named`]): a person is shown a model, not
/// a maker's name or a whole description.
pub(crate) fn give_the_version_apart(n: &mut Neighbor) {
    n.platform = n
        .platform
        .take()
        .and_then(|p| crate::model::model_named(&p));
    if n.discovered_by != crate::types::Protocol::Lldp {
        return;
    }
    if let Some(description) = n.version.take() {
        n.version = crate::lldp::model_and_version(&description).1;
    }
}

/// Whether two reports of one name can be one box: their chassis MACs
/// agree where both gave one, their serials where both gave one, and
/// otherwise their addresses share one where both gave any. Access points
/// left with one default name are as many boxes as they have MACs.
pub(crate) fn same_box(a: &Neighbor, b: &Neighbor) -> bool {
    let mac = |n: &Neighbor| n.chassis_id.as_deref().and_then(crate::arp::normalise_mac);
    if let (Some(x), Some(y)) = (mac(a), mac(b)) {
        return x == y;
    }
    if let (Some(x), Some(y)) = (a.serial.as_deref(), b.serial.as_deref()) {
        if !x.eq_ignore_ascii_case(y) {
            return false;
        }
    }
    if !a.addresses.is_empty() && !b.addresses.is_empty() {
        return a
            .addresses
            .iter()
            .any(|x| b.addresses.iter().any(|y| x.ip == y.ip));
    }
    true
}

/// The key a neighbour is kept under until the crawl ends: its name, or,
/// where another box of that name is kept already, its name and a number.
fn pending_key(pending: &HashMap<String, Neighbor>, n: &Neighbor) -> String {
    let mut key = n.short_name.clone();
    let mut i = 0;
    while let Some(seen) = pending.get(&key) {
        if same_box(seen, n) {
            break;
        }
        i += 1;
        key = format!("{}#{i}", n.short_name);
    }
    key
}

/// Whether an advertised address can be where a neighbour is. A camera
/// or a host with no address configured advertises 0.0.0.0, and others a
/// link-local, broadcast or multicast one: following it dials nothing, or
/// this computer, and two neighbours advertising it look like one box. A
/// loopback address is kept: a test bed answers on one.
pub(crate) fn can_name_a_box(ip: &str) -> bool {
    match ip
        .split('/')
        .next()
        .unwrap_or(ip)
        .trim()
        .parse::<std::net::IpAddr>()
    {
        Ok(std::net::IpAddr::V4(a)) => {
            !(a.is_unspecified() || a.is_link_local() || a.is_broadcast() || a.is_multicast())
        }
        Ok(std::net::IpAddr::V6(a)) => {
            !(a.is_unspecified() || a.is_multicast() || (a.segments()[0] & 0xffc0) == 0xfe80)
        }
        // Not an address: left for whatever reads it to judge.
        Err(_) => true,
    }
}

/// Whether two interface names refer to the same port.
///
/// CDP prints `GigabitEthernet0/8` and LLDP prints `Gi0/8` for the same port on
/// the same switch. Comparing the strings directly means one adjacency becomes
/// two, and every device running both protocols gets a duplicate edge — which
/// is exactly what a real switch produced the first time this was pointed at
/// one.
///
/// The rule: split each name into its alphabetic prefix and its numeric tail.
/// The tails must match exactly; the shorter prefix must be a prefix of the
/// longer. That makes `Gi` match `GigabitEthernet`, `Te` match
/// `TenGigabitEthernet` and `Po` match `Port-channel`, without inventing a
/// table of abbreviations that would go stale.
///
/// One exception, from the Catalyst 9000: `Tw` is TwoGigabitEthernet and
/// `Twe` TwentyFiveGigE, so `Tw` is a prefix of the other type's names
/// without being a short form of them.
pub fn same_interface(a: &str, b: &str) -> bool {
    let split = |s: &str| {
        let s = s.trim().to_ascii_lowercase();
        let head: String = s
            .chars()
            .take_while(|c| c.is_ascii_alphabetic() || *c == '-')
            .filter(|c| *c != '-')
            .collect();
        let tail: String = s
            .chars()
            .skip_while(|c| c.is_ascii_alphabetic() || *c == '-')
            .collect();
        (head, tail)
    };
    let (ha, ta) = split(a);
    let (hb, tb) = split(b);
    if ta != tb {
        return false;
    }
    if ha.is_empty() || hb.is_empty() {
        // No alphabetic part at all — compare what is left, so a bare port
        // number is not treated as matching everything.
        return ha == hb && !ta.is_empty();
    }
    let (short, long) = if ha.len() <= hb.len() {
        (&ha, &hb)
    } else {
        (&hb, &ha)
    };
    // A short form that is a prefix of another type's names: the long
    // name must not go on the way the other type's does.
    const NOT_SHORT_FOR: [(&str, &str); 1] = [("tw", "twe")];
    if NOT_SHORT_FOR
        .iter()
        .any(|(s, other)| short.as_str() == *s && long.starts_with(other))
    {
        return false;
    }
    long.starts_with(short.as_str())
}

pub(crate) fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|l| !l.is_empty())
}

/// Every chassis serial in a `show version`, in the order the device lists
/// them.
///
/// **A stack is one device with several serials**, and that is the ordinary
/// case in a wiring closet, not an exotic one: a StackWise stack of four
/// switches has one hostname, one management address and one entry on a
/// diagram, but four boxes that can each be RMA'd. Returning only the first
/// would name one member and quietly lose the rest, which is worse than
/// useless on the one field a support case is raised against.
///
/// Read from `show version`, which the crawl already runs. `show inventory` is
/// the fuller answer — it reaches line cards and optics too — but it is
/// another round trip per device, and on a stack `show version` prints a
/// `System Serial Number` per member, which is the question being asked here.
///
/// Deduplicated, because the first member's serial appears both in the summary
/// at the top and again in its own block further down.
pub fn serials_in_version(version: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |candidate: &str| {
        let v = candidate.trim().trim_matches('"').to_ascii_uppercase();
        if looks_like_a_serial(&v) && !out.contains(&v) {
            out.push(v);
        }
    };
    for line in version.lines() {
        let t = line.trim();
        if let Some((label, value)) = t.split_once(':') {
            let l = label.trim().to_ascii_lowercase();
            // "System Serial Number     : FOC1932X0AB", once per stack member.
            // A part inside the box has a serial of its own — the
            // motherboard, the power supply, a fan tray, a daughterboard —
            // and none of them is what a support contract is keyed on. Listed
            // beside the chassis they also read as a second chassis.
            const PARTS: [&str; 5] = [
                "motherboard",
                "power supply",
                "fan",
                "daughter",
                "supervisor",
            ];
            if l.contains("serial number") && !PARTS.iter().any(|part| l.contains(part)) {
                push(value);
                continue;
            }
        }
        // IOS and NX-OS single units, which print no "serial number" line at
        // all: "Processor board ID FOC1932X0AB".
        let lower = t.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("processor board id")
            .or_else(|| lower.strip_prefix("processor board id:"))
        {
            let offset = t.len() - rest.len();
            if let Some(word) = t[offset..].split_whitespace().next() {
                push(word);
            }
        }
    }
    out
}

/// Whether a token could be a chassis serial.
///
/// Deliberately strict. A wrong serial is worse than a missing one, and a
/// `show version` is full of things that sit next to a colon.
fn looks_like_a_serial(v: &str) -> bool {
    v.len() >= 8
        && v.len() <= 20
        && v.chars().all(|c| c.is_ascii_alphanumeric())
        && v.chars().any(|c| c.is_ascii_digit())
        && v.chars().any(|c| c.is_ascii_alphabetic())
}

/// The serials of a device as one field: `FOC1932X0AB, FOC1932X0CD`.
///
/// A comma and a space, because that is how a person writes a list and the
/// field is read by people. Nothing else in the app splits on it — the CSV
/// writer quotes a cell containing commas, so this survives a round trip
/// through a spreadsheet.
pub fn serial_field(serials: &[String]) -> Option<String> {
    (!serials.is_empty()).then(|| serials.join(", "))
}

/// Whether the word after `cisco` is a model rather than the name of the
/// software.
///
/// The banner's first line is `Cisco IOS-XE Software, Version …` on every
/// Catalyst 9000, and the old guard — longer than three characters, which
/// exists to skip `IOS` — let `IOS-XE` through as the model. `classify` then
/// found nothing called IOS-XE and answered Unknown for all 210 switches in
/// an estate, which also made *Infrastructure only* tick none of them.
///
/// **A model has a number in it.** `WS-C2960X-24TS-L`, `C9500-48Y4C`,
/// `ASR1001-X`, `N9K-C93180YC-EX` — every one. The software does not:
/// `IOS-XE`, `IOS-XR`, `NX-OS`, `Adaptive`. That is the whole rule, and it is
/// a better one than a list of names to exclude because it needs no
/// maintenance when Cisco names the next one.
fn looks_like_a_model(word: &str) -> bool {
    word.len() > 3 && word.chars().any(|c| c.is_ascii_digit())
}

/// What a `show version` banner is classified by: the model it names, or,
/// where it names none, its first line. NX-OS and others put the family
/// there. The line is for the classifier; it is not the device's model,
/// and [`model_in_version`] is what a person is shown.
pub fn platform_from_version(version: &str) -> Option<String> {
    model_in_version(version).or_else(|| first_line(version).map(str::to_string))
}

/// The model a `show version` banner names, or `None` where it names none.
pub fn model_in_version(version: &str) -> Option<String> {
    // A `show version` on a Catalyst runs to sixty lines and puts "Model
    // number" near the bottom, past where a short scan would look.
    //
    // A Cisco 8000 names its family on one line and itself on the next,
    // the line of its processor: that one wins over a line without it.
    let mut family = None;
    for line in version.lines().take(80) {
        let t = line.trim();
        // "Model number            : WS-C2960X-24TS-L"
        if let Some((label, value)) = t.split_once(':') {
            let l = label.trim().to_ascii_lowercase();
            // A bare `Model:` too — PAN-OS (`model: PA-220`) and
            // Junos (`Model: ex4300-48t`) label it that way, and no Cisco
            // banner has a line whose whole label is the one word.
            if l.contains("model number")
                || l.contains("model") && l.contains("hardware")
                || l == "model"
            {
                let v = value.trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
        // "cisco WS-C2960X-24TS-L (PowerPC405) processor" — and the same line
        // is capitalised on some trains.
        let lower = t.to_ascii_lowercase();
        if let Some(offset) = lower.strip_prefix("cisco ").map(|_| "cisco ".len()) {
            let rest = &t[offset..];
            // `cisco Nexus9000 C93180YC-FX Chassis`, `cisco Nexus 5596
            // Chassis ("O2 …")`: a family and its model, and `cisco
            // IOS-XRv 9000 () processor`, a name of two words.
            let named = match lower[offset..].find(" chassis") {
                Some(at) if lower[offset..].starts_with("nexus") => Some(&rest[..at]),
                _ => (lower[offset..].starts_with("ios-xrv")
                    || lower[offset..].starts_with("ios xrv"))
                .then(|| rest.split('(').next().unwrap_or(rest)),
            };
            if let Some(model) = named.and_then(crate::model::written) {
                return Some(model);
            }
            if let Some(model) = rest.split_whitespace().next() {
                if looks_like_a_model(model) {
                    if lower.contains("processor") {
                        return Some(model.to_string());
                    }
                    family.get_or_insert_with(|| model.to_string());
                }
            }
        }
    }
    family
}

#[cfg(test)]
mod serial_tests {
    use super::{serial_field, serials_in_version};

    /// A four-member StackWise stack, in the shape IOS prints it: a summary
    /// serial at the top and a block per switch below.
    const STACK: &str = "\
Cisco IOS Software, IOS-XE Software, Catalyst L3 Switch Software
Technology Package License Information:

System Serial Number            : FOC1932X0AA
Motherboard Serial Number       : FOC1932MOTH

Switch 02
---------
Switch uptime                   : 40 weeks, 2 days
Base Ethernet MAC Address       : 00:11:22:33:44:55
System Serial Number            : FOC1932X0BB

Switch 03
---------
System Serial Number            : FOC1932X0CC

Switch 04
---------
System Serial Number            : FOC1932X0DD
";

    /// The hardware block of a compact Catalyst's `show version`, in the
    /// shape IOS prints it. The numbers are made up.
    const COMPACT: &str = "\
Base ethernet MAC Address       : 00:00:5E:00:53:80
Motherboard assembly number     : 73-000000-04
Power supply part number        : 341-0000-02
Motherboard serial number       : FOC0000MOTH
Power supply serial number      : LIT0000PSU1
Model revision number           : Q0
Model number                    : WS-C2960CX-8PC-L
System serial number            : FOC0000TEST
Top Assembly Part Number        : 68-000000-01
";

    #[test]
    fn a_power_supplys_serial_is_not_the_chassis() {
        // One switch, one chassis serial. The power supply has a serial of
        // its own, and it was being listed as a second chassis — "2 chassis
        // — a stack or a pair" on a single switch.
        assert_eq!(serials_in_version(COMPACT), vec!["FOC0000TEST"]);
    }

    #[test]
    fn a_stack_yields_every_members_serial_in_order() {
        // The case this exists for. One hostname, one address, one node on the
        // diagram — four boxes that can each be RMA'd.
        assert_eq!(
            serials_in_version(STACK),
            vec!["FOC1932X0AA", "FOC1932X0BB", "FOC1932X0CC", "FOC1932X0DD"]
        );
    }

    #[test]
    fn the_motherboard_serial_is_not_the_chassis_serial() {
        // A different part, and not what a support contract is keyed on.
        assert!(!serials_in_version(STACK).contains(&"FOC1932MOTH".to_string()));
    }

    #[test]
    fn the_same_serial_printed_twice_is_listed_once() {
        let twice = "System Serial Number : FOC1932X0AA\n\
                     Switch 01\n\
                     System Serial Number : FOC1932X0AA\n";
        assert_eq!(serials_in_version(twice), vec!["FOC1932X0AA"]);
    }

    #[test]
    fn a_single_switch_that_prints_no_serial_line_still_gives_one_up() {
        // IOS and NX-OS on a lone unit: no "serial number" label anywhere.
        let ios = "cisco WS-C2960X-24TS-L (PowerPC405) processor (revision H0)\n\
                   Processor board ID FOC1932X0AB\n";
        assert_eq!(serials_in_version(ios), vec!["FOC1932X0AB"]);
    }

    #[test]
    fn nothing_that_merely_sits_next_to_a_colon_is_taken_for_a_serial() {
        let noise = "\
Technology Package License Information: none
System Serial Number            :
Uptime                          : 40 weeks
Configuration register is 0x2102
";
        assert_eq!(serials_in_version(noise), Vec::<String>::new());
    }

    #[test]
    fn the_field_reads_as_a_list_a_person_would_write() {
        assert_eq!(
            serial_field(&serials_in_version(STACK)).as_deref(),
            Some("FOC1932X0AA, FOC1932X0BB, FOC1932X0CC, FOC1932X0DD")
        );
        assert_eq!(serial_field(&[]), None);
    }
}

#[cfg(test)]
mod tests {
    /// Telnet alone goes to the port the run was given; 22 is SSH's own and
    /// means none was given. Telnet after SSH goes to telnet's, since the
    /// port given is SSH's. A sweep looks for a device on the same ports.
    #[test]
    fn telnet_goes_to_the_port_the_run_was_given() {
        use Transport::{Ssh, SshThenTelnet, Telnet};
        for (transport, given, ports) in [
            (Ssh, 22, vec![22]),
            (Ssh, 2222, vec![2222]),
            (Telnet, 22, vec![23]),
            (Telnet, 2323, vec![2323]),
            (SshThenTelnet, 22, vec![22, 23]),
            (SshThenTelnet, 2222, vec![2222, 23]),
            (SshThenTelnet, 23, vec![23]),
        ] {
            assert_eq!(transport.login_ports(given), ports, "{transport:?} {given}");
            if transport != Ssh {
                assert_eq!(Some(&transport.telnet_port(given)), ports.last());
            }
        }
    }

    /// Once a device's SSH server has answered, no later failure sends a
    /// login over telnet: not a later login's, not a later try's, not after
    /// a hop the device itself refused. A device nothing listens for SSH on
    /// still gets telnet where the run allows it, each login in turn.
    #[test]
    fn telnet_never_follows_an_ssh_server_that_answered() {
        let host = "192.0.2.10";
        let timed_out = SshError::ConnectTimeout {
            host: host.into(),
            timeout: Duration::from_secs(5),
        };
        let refused = SshError::Connect {
            host: host.into(),
            port: 22,
            source: std::io::ErrorKind::ConnectionRefused.into(),
        };
        let rejected = SshError::AuthFailed { host: host.into() };
        // What shows the server answered, and what does not.
        assert!(ssh_answered(host, &rejected));
        assert!(ssh_answered(
            host,
            &SshError::HostKeyChanged("changed".into())
        ));
        assert!(ssh_answered(
            host,
            &SshError::NoPrompt { host: host.into() }
        ));
        assert!(ssh_answered(
            host,
            &SshError::Hop {
                host: host.into(),
                via: "192.0.2.1".into(),
                reason: crate::hop::HopError::Rejected.describe().into(),
            }
        ));
        for silent in [&timed_out, &refused] {
            assert!(!ssh_answered(host, silent), "{silent}");
        }
        // A hop that never reached it, and a hop to another device.
        for (to, reason) in [
            (host, crate::hop::HopError::Unreachable),
            (host, crate::hop::HopError::NoClient),
            ("192.0.2.11", crate::hop::HopError::Rejected),
        ] {
            assert!(!ssh_answered(
                host,
                &SshError::Hop {
                    host: to.into(),
                    via: "192.0.2.1".into(),
                    reason: reason.describe().into(),
                }
            ));
        }

        use Transport::{Ssh, SshThenTelnet, Telnet};
        // Nothing listening, and the run allows telnet.
        assert_eq!(
            after_ssh_failed(SshThenTelnet, &timed_out, false),
            AfterSsh::Telnet
        );
        assert_eq!(
            after_ssh_failed(SshThenTelnet, &refused, false),
            AfterSsh::Telnet
        );
        // The same failures once the server has answered: an earlier login
        // it rejected, then a connection that timed out on the next try.
        assert_eq!(
            after_ssh_failed(SshThenTelnet, &timed_out, true),
            AfterSsh::TelnetWithheld
        );
        assert_eq!(
            after_ssh_failed(SshThenTelnet, &refused, true),
            AfterSsh::TelnetWithheld
        );
        assert_eq!(
            after_ssh_failed(SshThenTelnet, &rejected, true),
            AfterSsh::TelnetWithheld
        );
        // A failure that says nothing either way is not a reason for telnet.
        assert_eq!(
            after_ssh_failed(
                SshThenTelnet,
                &SshError::Unanswered {
                    host: host.into(),
                    what: "the SSH banner and key exchange",
                    wait: Duration::from_secs(5),
                },
                false
            ),
            AfterSsh::Fail
        );
        // A run that did not allow telnet never gets it.
        for transport in [Ssh, Telnet] {
            assert_eq!(
                after_ssh_failed(transport, &timed_out, false),
                AfterSsh::Fail
            );
        }
    }

    /// A login bound to a maker still finds a neighbour whose platform is
    /// the model its description names: the rule is matched against the
    /// description the model was cut from. A platform a neighbour stated
    /// outright is matched as it is, and a maker from a MAC where there is
    /// neither.
    #[test]
    fn a_makers_login_finds_a_neighbour_known_by_its_model() {
        let description = "Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), V";
        let mut heard = Neighbor {
            device_id: "EDGE-SW".into(),
            short_name: "EDGE-SW".into(),
            addresses: Vec::new(),
            local_interface: None,
            remote_interface: None,
            platform: crate::lldp::platform_from_description(Some(description)),
            capabilities: Vec::new(),
            version: Some(description.into()),
            class: DeviceClass::Switch,
            discovered_by: crate::types::Protocol::Lldp,
            serial: None,
            chassis_id: None,
            peer_mac: None,
            address_source: None,
            vendor: Some("Invented Maker".into()),
        };
        assert_eq!(heard.platform.as_deref(), Some("C2960CX"));
        let cisco = crate::bindings::Scope::Vendor("cisco".into());
        let matched =
            |n: &Neighbor| crate::bindings::scope_matches(&cisco, &target_of("192.0.2.6", Some(n)));
        assert!(matched(&heard));
        // Stated outright, as CDP does, beside a banner that does not hold it.
        heard.platform = Some("cisco WS-C2960X-48FPD-L".into());
        heard.version = Some("Invented banner, Version 15.2(7)E4".into());
        assert_eq!(
            target_of("192.0.2.6", Some(&heard)).platform,
            Some("cisco WS-C2960X-48FPD-L")
        );
        heard.platform = None;
        assert_eq!(
            target_of("192.0.2.6", Some(&heard)).platform,
            Some("Invented Maker")
        );
    }

    /// An SNMP login goes where the person pointed, and to a private
    /// address something led to. It does not go to a public address that
    /// was only followed or scanned, nor to a scan's answer nothing
    /// describes as a network device.
    #[test]
    fn an_snmp_login_is_sent_only_where_there_is_reason_to() {
        // Named: always, public or not.
        assert_eq!(snmp_withheld("203.0.113.9", Origin::Named, false), None);
        assert_eq!(snmp_withheld("10.0.0.9", Origin::Named, false), None);
        // Public and not named: never, whatever a neighbour called it.
        for origin in [Origin::Followed, Origin::Swept] {
            for identified in [false, true] {
                let why = snmp_withheld("203.0.113.9", origin, identified)
                    .expect("a public address is withheld");
                assert!(why.contains("outside the private ranges"), "{why}");
            }
        }
        // Private and followed: a neighbour or a route led there.
        assert_eq!(snmp_withheld("10.0.0.9", Origin::Followed, false), None);
        // A scan's answer: only where something says what it is.
        let why = snmp_withheld("10.0.0.9", Origin::Swept, false).expect("withheld");
        assert!(why.contains("answered a scan"), "{why}");
        assert_eq!(snmp_withheld("10.0.0.9", Origin::Swept, true), None);
    }

    /// A gateway only a route named, where nothing answered at all, has
    /// one SNMP try as it had one connection try. Anything else is tried
    /// with every login that applies.
    #[test]
    fn a_route_named_gateway_nothing_answers_on_has_one_snmp_try() {
        assert_eq!(snmp_logins_tried(true, FailureKind::Unreachable, 4), 1);
        assert_eq!(snmp_logins_tried(true, FailureKind::Unreachable, 0), 0);
        // It answers something: it is there, and worth every login.
        assert_eq!(snmp_logins_tried(true, FailureKind::ReachableNoSsh, 4), 4);
        assert_eq!(snmp_logins_tried(true, FailureKind::Refused, 4), 4);
        // A device a neighbour described, or a seed.
        assert_eq!(snmp_logins_tried(false, FailureKind::Unreachable, 4), 4);
    }

    /// Found on a Catalyst 2960CX reached over SNMP v3, which printed
    /// `uptime Nones` while `snmp_probe` read 537,977,440 ticks from the same
    /// switch a minute earlier. `device_from_snmp` had the number in hand and
    /// built its details with `DeviceDetails::default()`.
    #[test]
    fn a_device_reached_over_snmp_keeps_the_uptime_snmp_gave() {
        let identity = crate::snmp::SnmpIdentity {
            address: "192.0.2.10".into(),
            name: Some("LAB-CORE-SW1".into()),
            uptime_ticks: Some(537_977_440),
            ..Default::default()
        };
        let d = super::device_from_snmp(
            "192.0.2.10",
            0,
            identity,
            crate::snmp_topology::SnmpTopology::default(),
            &std::collections::HashMap::new(),
            None,
        )
        .inspect(|d| {
            // Each field says which SNMP object it was read from.
            assert_eq!(
                d.evidence.get("uptime").map(|e| e.source.as_str()),
                Some("snmp:sysUpTime")
            );
            assert_eq!(
                d.evidence.get("hostname").map(|e| e.detail.as_str()),
                Some("LAB-CORE-SW1")
            );
            assert!(d
                .evidence
                .get("uptime")
                .and_then(|e| e.seen_at_ms)
                .is_some());
        })
        .expect("the device is named, so it is a device");
        // sysUpTime counts hundredths of a second.
        assert_eq!(d.details.uptime_seconds, Some(5_379_774));
    }

    /// And a device that does not answer sysUpTime says nothing rather than
    /// claiming it has just booted.
    #[test]
    fn no_uptime_over_snmp_is_none_not_zero() {
        let identity = crate::snmp::SnmpIdentity {
            address: "192.0.2.11".into(),
            name: Some("LAB-EDGE-SW".into()),
            uptime_ticks: None,
            ..Default::default()
        };
        let d = super::device_from_snmp(
            "192.0.2.11",
            0,
            identity,
            crate::snmp_topology::SnmpTopology::default(),
            &std::collections::HashMap::new(),
            None,
        )
        .expect("the device is named");
        assert_eq!(d.details.uptime_seconds, None);
    }

    /// Every event reaches the interface under its own kind. The
    /// failure and SSH-progress payloads carry a `kind` of their own, and an
    /// internally tagged enum wrote both keys — a browser keeps the last, so
    /// the panel saw `auth-rejected` or `awaitingSecondFactor` and never
    /// `failed` or `ssh`.
    #[test]
    fn every_event_arrives_under_its_own_kind() {
        let kind_of = |e: &CrawlEvent| -> Vec<String> {
            let text = serde_json::to_string(e).unwrap();
            // The top-level "kind" keys, as a browser would meet them: each one
            // before the first nested object opens.
            let top = &text[..text[1..].find('{').map(|i| i + 1).unwrap_or(text.len())];
            top.match_indices("\"kind\":\"")
                .map(|(i, m)| {
                    let rest = &top[i + m.len()..];
                    rest[..rest.find('"').unwrap()].to_string()
                })
                .collect()
        };
        let failed = CrawlEvent::Failed {
            failure: CrawlFailure::new(
                "192.0.2.1".into(),
                "rejected".into(),
                FailureKind::AuthRejected,
            ),
        };
        assert_eq!(
            kind_of(&failed),
            vec!["failed"],
            "{}",
            serde_json::to_string(&failed).unwrap()
        );
        let push = CrawlEvent::Ssh {
            progress: SshProgress::AwaitingSecondFactor {
                host: "192.0.2.1".into(),
                message: "Approve".into(),
            },
        };
        assert_eq!(
            kind_of(&push),
            vec!["ssh"],
            "{}",
            serde_json::to_string(&push).unwrap()
        );
    }
    use super::*;

    /// A reply with no neighbour in it is an answer unless the command was
    /// refused; a protocol that is turned off sees nobody, and says so.
    #[test]
    fn a_refused_neighbour_command_is_no_answer_and_an_empty_table_is_one() {
        for refused in [
            "% Unrecognized command",
            "% Invalid input detected at '^' marker.",
            "syntax error: unknown argument",
            "Incorrect Usage. Use the '?' or <TAB> key to list commands.",
            "-sh: show: not found",
        ] {
            assert!(!answers_for_neighbours(refused), "{refused}");
        }
        for answered in [
            "Total cdp entries displayed : 0",
            "",
            "% LLDP is not enabled",
            "% CDP is not enabled",
        ] {
            assert!(answers_for_neighbours(answered), "{answered}");
        }
    }

    /// The far end of a cable is named as the device it is on names it,
    /// where that device lists this one on this very port.
    #[test]
    fn a_far_port_is_named_by_the_device_it_is_on() {
        let heard = |who: &str, local: &str, remote: Option<&str>| Neighbor {
            device_id: who.into(),
            short_name: who.into(),
            addresses: Vec::new(),
            local_interface: Some(local.into()),
            remote_interface: remote.map(str::to_string),
            platform: None,
            serial: None,
            capabilities: Vec::new(),
            version: None,
            class: DeviceClass::Switch,
            discovered_by: Protocol::Lldp,
            chassis_id: None,
            peer_mac: None,
            address_source: None,
            vendor: None,
        };
        let device = |name: &str, neighbors: Vec<Neighbor>| CrawledDevice {
            hostname: name.into(),
            address: String::new(),
            addresses: Vec::new(),
            probe_target: String::new(),
            class: DeviceClass::Switch,
            platform: None,
            serial: None,
            version: None,
            neighbors,
            hops: 0,
            reached_by: ReachedBy::Ssh,
            attached: Vec::new(),
            port_channels: Vec::new(),
            default_next_hop: None,
            stack: None,
            details: DeviceDetails::default(),
            dns_name: None,
            location: None,
            evidence: Default::default(),
        };
        let far = |d: &CrawledDevice, i: usize| d.neighbors[i].remote_interface.clone();
        let mut devices = vec![
            device(
                "DIST",
                vec![
                    heard("ACC", "Gi1/0/1", None),
                    heard("ACC", "Gi1/0/2", Some("uplink2")),
                    heard("FAR", "Gi1/0/3", Some("1/1/3")),
                ],
            ),
            device(
                "ACC",
                vec![
                    heard("DIST", "ge-0/1/0", Some("GigabitEthernet1/0/1")),
                    heard("DIST", "ge-0/1/1", Some("GigabitEthernet1/0/2")),
                ],
            ),
            // Read, and it lists nobody.
            device("FAR", Vec::new()),
        ];
        name_the_far_ports(&mut devices);
        assert_eq!(far(&devices[0], 0).as_deref(), Some("ge-0/1/0"));
        assert_eq!(far(&devices[0], 1).as_deref(), Some("ge-0/1/1"));
        assert_eq!(far(&devices[0], 2).as_deref(), Some("1/1/3"));
        // A long and a short spelling of one name are one name.
        assert_eq!(far(&devices[1], 0).as_deref(), Some("GigabitEthernet1/0/1"));
    }

    use crate::types::{DeviceAddress, Protocol};

    /// A login a rule gives one device is that device's. With hopping on it
    /// was used to log in to the seed and to every device on the way, which
    /// refused it: the hop failed at the seed, and the seed logged a failed
    /// login under the rule's username for every target the rule named.
    #[test]
    fn a_hop_uses_the_runs_login_on_the_way_and_the_targets_own_at_the_end() {
        use crate::bindings::{ssh_order, Binding, Scope, Target};
        let login = |user: &str| Credentials {
            username: user.into(),
            password: crate::ssh::Secret::new("not-a-password"),
            enable_password: None,
        };
        let run = vec![login("netops"), login("spare")];
        let rules = vec![Binding {
            scope: Scope::Device("192.0.2.9".into(), None),
            ssh: Some(login("branch")),
            snmp: None,
        }];
        // The device the rule names: its own login at the last hop only.
        let order = ssh_order(
            &rules,
            &Target {
                address: "192.0.2.9",
                ..Default::default()
            },
            &run,
        );
        let (way, last) = hop_logins(&run, &order);
        assert_eq!(
            (way.username.as_str(), last.username.as_str()),
            ("netops", "branch")
        );
        // A device no rule names: the run's login all the way.
        let order = ssh_order(
            &rules,
            &Target {
                address: "192.0.2.10",
                ..Default::default()
            },
            &run,
        );
        let (way, last) = hop_logins(&run, &order);
        assert_eq!(
            (way.username.as_str(), last.username.as_str()),
            ("netops", "netops")
        );
    }

    fn neighbor(name: &str, local: &str, protocol: Protocol) -> Neighbor {
        Neighbor {
            serial: None,
            device_id: name.into(),
            short_name: name.into(),
            addresses: vec![],
            local_interface: Some(local.into()),
            remote_interface: Some("Gi0/1".into()),
            platform: None,
            capabilities: vec![],
            version: None,
            class: DeviceClass::Switch,
            discovered_by: protocol,
            chassis_id: None,
            peer_mac: None,
            address_source: None,
            vendor: None,
        }
    }

    #[test]
    fn one_adjacency_seen_by_both_protocols_is_one_neighbour() {
        // A device running CDP and LLDP advertises the same link twice, and
        // drawing it twice puts two edges between the same pair of nodes.
        let cdp = vec![neighbor("SW2", "Gi1/0/1", Protocol::Cdp)];
        let lldp = vec![neighbor("SW2", "Gi1/0/1", Protocol::Lldp)];
        let merged = merge_neighbors(cdp, lldp);
        assert_eq!(merged.len(), 1);
        assert_eq!(
            merged[0].discovered_by,
            Protocol::Cdp,
            "CDP carries a platform string"
        );
    }

    #[test]
    fn an_lldp_only_neighbour_survives_the_merge() {
        // The entire reason for asking both: this is the Aruba switch CDP
        // cannot see.
        let cdp = vec![neighbor("SW2", "Gi1/0/1", Protocol::Cdp)];
        let lldp = vec![neighbor("ARUBA-1", "Gi1/0/9", Protocol::Lldp)];
        let merged = merge_neighbors(cdp, lldp);
        assert_eq!(merged.len(), 2);
        assert!(merged.iter().any(|n| n.short_name == "ARUBA-1"));
    }

    #[test]
    fn the_same_name_on_a_different_port_is_a_different_link() {
        // Two links to the same neighbour is a normal thing — a port channel
        // seen as two adjacencies — and collapsing them loses a real edge.
        let cdp = vec![
            neighbor("SW2", "Gi1/0/1", Protocol::Cdp),
            neighbor("SW2", "Gi1/0/2", Protocol::Cdp),
        ];
        let merged = merge_neighbors(cdp, vec![]);
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn lldp_fills_in_what_cdp_left_blank() {
        let mut cdp_entry = neighbor("SW2", "Gi1/0/1", Protocol::Cdp);
        cdp_entry.addresses = vec![];
        let mut lldp_entry = neighbor("SW2", "Gi1/0/1", Protocol::Lldp);
        lldp_entry.addresses = vec![DeviceAddress::management("10.1.1.2")];

        let merged = merge_neighbors(vec![cdp_entry], vec![lldp_entry]);
        assert_eq!(merged.len(), 1);
        assert_eq!(
            merged[0].addresses.len(),
            1,
            "the address LLDP knew was dropped"
        );
        assert_eq!(merged[0].addresses[0].ip, "10.1.1.2");
    }

    fn bridge(name: &str, local: &str, chassis: &str) -> Neighbor {
        Neighbor {
            capabilities: vec!["B".into()],
            chassis_id: Some(chassis.into()),
            ..neighbor(name, local, Protocol::Lldp)
        }
    }

    /// CDP hears an access point on the port LLDP hears a switch on. The
    /// switch is on the far end of the cable; the access point is behind it.
    #[test]
    fn a_cdp_neighbour_on_a_port_lldp_names_a_bridge_on_is_behind_the_bridge() {
        let mut ap = neighbor("AP-1", "GigabitEthernet0/1", Protocol::Cdp);
        ap.addresses = vec![DeviceAddress::management("192.0.2.21")];
        ap.remote_interface = Some("eth1".into());
        let heard = sort_heard(vec![ap], vec![bridge("EDGE-SW", "Gi0/1", "0200.5e10.0001")]);
        assert_eq!(heard.cabled.len(), 1, "{:?}", heard.cabled);
        assert_eq!(heard.cabled[0].short_name, "EDGE-SW");
        assert_eq!(heard.cabled[0].local_interface.as_deref(), Some("Gi0/1"));
        assert_eq!(heard.beyond.len(), 1);
        assert_eq!(heard.beyond[0].short_name, "AP-1");
        assert_eq!(heard.beyond[0].local_interface, None);
        assert_eq!(heard.beyond[0].remote_interface.as_deref(), Some("eth1"));
        assert_eq!(heard.beyond[0].addresses[0].ip, "192.0.2.21");
    }

    /// Where the evidence is not whole, a neighbour stays where it was
    /// heard: on another port, beside something that is no bridge, beside
    /// a bridge that speaks CDP itself, or when LLDP heard it there too.
    #[test]
    fn a_cdp_neighbour_stays_on_its_port_unless_a_silent_bridge_is_on_it() {
        let ap = || neighbor("AP-1", "GigabitEthernet0/1", Protocol::Cdp);
        // Another port.
        let heard = sort_heard(
            vec![ap()],
            vec![bridge("EDGE-SW", "Gi0/2", "0200.5e10.0001")],
        );
        assert!(heard.beyond.is_empty());
        assert_eq!(heard.cabled.len(), 2);
        // A telephone that bridges nothing.
        let mut phone = neighbor("PHONE-1", "Gi0/1", Protocol::Lldp);
        phone.capabilities = vec!["T".into()];
        let heard = sort_heard(vec![ap()], vec![phone]);
        assert!(heard.beyond.is_empty());
        // A bridge that was heard over CDP on the port as well: it speaks
        // CDP and passes nobody else's on.
        let heard = sort_heard(
            vec![
                ap(),
                neighbor("EDGE-SW", "GigabitEthernet0/1", Protocol::Cdp),
            ],
            vec![bridge("EDGE-SW", "Gi0/1", "0200.5e10.0001")],
        );
        assert!(heard.beyond.is_empty(), "{:?}", heard.beyond);
        // The same box under both protocols, which also bridges.
        let heard = sort_heard(vec![ap()], vec![bridge("AP-1", "Gi0/1", "0200.5e10.0002")]);
        assert!(heard.beyond.is_empty());
        assert_eq!(heard.cabled.len(), 1);
        // Heard over LLDP on the port too, beside the bridge.
        let heard = sort_heard(
            vec![ap()],
            vec![
                bridge("EDGE-SW", "Gi0/1", "0200.5e10.0001"),
                neighbor("AP-1", "Gi0/1", Protocol::Lldp),
            ],
        );
        assert!(heard.beyond.is_empty());
        // One box under two names: its addresses say so.
        let mut named = ap();
        named.addresses = vec![DeviceAddress::management("192.0.2.9")];
        let mut same = bridge("EDGE-SW", "Gi0/1", "0200.5e10.0001");
        same.addresses = vec![DeviceAddress::management("192.0.2.9")];
        assert!(sort_heard(vec![named], vec![same]).beyond.is_empty());
    }

    /// Every access point a FortiGate lists is one it manages: the one
    /// whose wired port names nothing and the one that gave no address as
    /// much as the rest. A relation with no port at either end.
    #[test]
    fn every_access_point_a_controller_lists_is_managed_by_it() {
        let listed = crate::fortios::parse_wtp_status(
            "WTP: LAB-AP-YARD  0-192.0.2.43:5246\n    wtp-id           : FP231FFAKE00003\n    software-version : FP231F-v7.4.6-build0771\n    local-ip-addr   : 192.0.2.43\n    board-mac        : 02:5e:00:00:00:43\n    connection-state : Connected\n  LLDP               : enabled (total 0)\n  SNMP               : disabled\nWTP: LAB-AP-SPARE  0-0.0.0.0:0\n    wtp-id           : FP231FFAKE00004\n    software-version : \n    local-ip-addr   : \n    board-mac        : 02:5e:00:00:00:45\n    connection-state : Disconnected\n",
        );
        assert!(listed.iter().all(|ap| ap.uplink.is_none()));
        let managed = managed_access_points(&listed);
        assert_eq!(
            managed
                .iter()
                .map(|m| (
                    m.short_name.as_str(),
                    m.address(),
                    m.chassis_id.as_deref(),
                    m.serial.as_deref()
                ))
                .collect::<Vec<_>>(),
            [
                (
                    "LAB-AP-YARD",
                    Some("192.0.2.43"),
                    Some("02:5e:00:00:00:43"),
                    Some("FP231FFAKE00003")
                ),
                (
                    "LAB-AP-SPARE",
                    None,
                    Some("02:5e:00:00:00:45"),
                    Some("FP231FFAKE00004")
                ),
            ]
        );
        for m in &managed {
            assert!(is_managed_without_a_port(m), "{m:?}");
            assert_eq!(m.class, DeviceClass::AccessPoint);
            assert_eq!(m.discovered_by, Protocol::Controller);
            // Its MAC is one an ARP table can be searched by.
            assert!(m
                .chassis_id
                .as_deref()
                .and_then(crate::arp::normalise_mac)
                .is_some());
        }
    }

    /// A relation a controller states with no port at either end is not a
    /// cable; one with a port is.
    #[test]
    fn a_managed_device_with_no_port_named_is_a_relation_not_a_cable() {
        let managed = crate::fortios::parse_managed_switches(
            "config switch-controller managed-switch\n    edit \"S000FAKESWITCH01\"\n    next\nend\n",
        );
        assert!(is_managed_without_a_port(&managed[0]));
        let mut with_port = managed[0].clone();
        with_port.local_interface = Some("port5".into());
        assert!(!is_managed_without_a_port(&with_port));
        let mut ap = neighbor("AP-LOBBY", "x", Protocol::Controller);
        ap.local_interface = None;
        ap.remote_interface = None;
        assert!(is_managed_without_a_port(&ap));
        // What a discovery protocol heard is never one, port or no port.
        let mut heard = neighbor("SW2", "Gi0/1", Protocol::Lldp);
        heard.local_interface = None;
        heard.remote_interface = None;
        assert!(!is_managed_without_a_port(&heard));
    }

    /// Of a neighbour's several addresses, a login never goes to a public
    /// one no subnet lists, whatever the address preference would pick.
    #[test]
    fn a_login_is_not_sent_to_a_neighbours_public_address_nobody_listed() {
        let mut n = neighbor("WAN-EDGE", "Gi0/1", Protocol::Cdp);
        n.class = DeviceClass::Router;
        n.addresses = vec![
            DeviceAddress::management("203.0.113.9"),
            DeviceAddress::new("10.1.1.9"),
        ];
        let reached = crate::reached::Reached::default();
        let tried = HashSet::new();
        let options = CrawlOptions::default();
        assert_eq!(
            next_to_follow(&n, "SW1", 0, &options, &reached, &tried),
            Some("10.1.1.9")
        );
        // A range that names the public one makes it the estate's.
        let mut listed = CrawlOptions::default();
        listed.filter.subnets = vec![
            corelens_probe::sweep::parse_cidr("203.0.113.0/24").unwrap(),
            corelens_probe::sweep::parse_cidr("10.0.0.0/8").unwrap(),
        ];
        assert_eq!(
            next_to_follow(&n, "SW1", 0, &listed, &reached, &tried),
            Some("203.0.113.9")
        );
        // With no other address it is not followed at all.
        n.addresses.truncate(1);
        assert_eq!(
            next_to_follow(&n, "SW1", 0, &options, &reached, &tried),
            None
        );
    }

    /// The address a probe aims at is of the kind preferred where the
    /// device has one, and otherwise the one it answered on.
    #[test]
    fn a_probe_aims_at_the_address_that_answered_not_the_first_listed() {
        use crate::types::AddressPreference;
        let mut addresses = vec![
            DeviceAddress::new("203.0.113.5").on("wan1"),
            DeviceAddress::new("192.0.2.1").on("lan"),
            DeviceAddress::management("198.51.100.1").on("mgmt"),
        ];
        // The interface called `mgmt` was a guess; the one that answered is
        // known.
        mark_reached_on(&mut addresses, "192.0.2.1");
        assert_eq!(
            addresses
                .iter()
                .map(|a| a.is_management)
                .collect::<Vec<_>>(),
            [false, true, false]
        );
        for preference in [AddressPreference::Loopback, AddressPreference::Management] {
            assert_eq!(
                probe_address(&preference, &addresses, "192.0.2.1"),
                "192.0.2.1"
            );
        }
        // An address that is none of its own (a translated one) leaves the
        // guess standing, and is what a device with nothing better is
        // probed on.
        let mut translated = vec![
            DeviceAddress::new("203.0.113.5").on("wan1"),
            DeviceAddress::new("192.0.2.1").on("lan"),
        ];
        mark_reached_on(&mut translated, "198.51.100.77");
        assert!(translated.iter().all(|a| !a.is_management));
        assert_eq!(
            probe_address(&AddressPreference::Loopback, &translated, "198.51.100.77"),
            "198.51.100.77"
        );
        // What the person chose still decides.
        addresses.push(DeviceAddress::new("192.0.2.255").on("Loopback0"));
        assert_eq!(
            probe_address(&AddressPreference::Loopback, &addresses, "192.0.2.1"),
            "192.0.2.255"
        );
        assert_eq!(
            probe_address(
                &AddressPreference::Interface {
                    name: "wan1".into()
                },
                &addresses,
                "192.0.2.1"
            ),
            "203.0.113.5"
        );
        assert_eq!(
            probe_address(&AddressPreference::First, &addresses, "192.0.2.1"),
            "203.0.113.5"
        );
    }

    /// A camera that advertises 0.0.0.0, a host that advertises a
    /// link-local or broadcast address: none of those is where the
    /// neighbour is, so none is kept, followed, or shared by two neighbours
    /// that would then look like one box. The usable address beside them is.
    #[test]
    fn a_null_management_address_is_not_kept() {
        let mut cam1 = neighbor("CAM-1", "Gi1/0/5", Protocol::Lldp);
        cam1.addresses = vec![DeviceAddress::management("0.0.0.0")];
        let mut cam2 = neighbor("CAM-2", "Gi1/0/6", Protocol::Lldp);
        cam2.addresses = vec![
            DeviceAddress::management("169.254.10.2"),
            DeviceAddress::management("255.255.255.255"),
            DeviceAddress::management("::"),
        ];
        let mut cam3 = neighbor("CAM-3", "Gi1/0/7", Protocol::Cdp);
        cam3.addresses = vec![
            DeviceAddress::management("0.0.0.0"),
            DeviceAddress::management("192.0.2.33"),
        ];
        let merged = merge_neighbors(vec![cam3], vec![cam1, cam2]);
        assert_eq!(merged.len(), 3);
        let addrs = |name: &str| {
            merged
                .iter()
                .find(|n| n.short_name == name)
                .unwrap()
                .addresses
                .iter()
                .map(|a| a.ip.clone())
                .collect::<Vec<_>>()
        };
        assert!(addrs("CAM-1").is_empty(), "{:?}", addrs("CAM-1"));
        assert!(addrs("CAM-2").is_empty(), "{:?}", addrs("CAM-2"));
        assert_eq!(addrs("CAM-3"), vec!["192.0.2.33".to_string()]);
    }

    #[test]
    fn cdp_and_lldp_names_for_one_port_are_the_same_port() {
        // From a real switch: CDP said GigabitEthernet0/8 and LLDP said Gi0/8
        // for the same access point, and the diagram gained a duplicate edge.
        assert!(same_interface("GigabitEthernet0/8", "Gi0/8"));
        assert!(same_interface("Gi0/8", "GigabitEthernet0/8"));
        assert!(same_interface("TenGigabitEthernet1/0/1", "Te1/0/1"));
        assert!(same_interface("Port-channel10", "Po10"));
        assert!(same_interface("Ethernet1/1", "Eth1/1"));
        assert!(same_interface("Gi0/8", "gi0/8"));
    }

    #[test]
    fn different_ports_are_not_merged() {
        // The failure in the other direction loses a real link.
        assert!(!same_interface("GigabitEthernet0/8", "Gi0/9"));
        assert!(!same_interface("GigabitEthernet1/0/8", "Gi0/8"));
        assert!(
            !same_interface("Gi0/1", "Te0/1"),
            "different media, same number"
        );
        assert!(!same_interface("", ""));
        // Catalyst 9000 names: `Tw` is TwoGigabitEthernet and `Twe`
        // TwentyFiveGigE, and the shorter is not a short form of the longer.
        assert!(!same_interface("Tw1/1/1", "TwentyFiveGigE1/1/1"));
        assert!(!same_interface("TwentyFiveGigE1/1/1", "Tw1/1/1"));
        assert!(!same_interface("Tw1/1/1", "Twe1/1/1"));
        assert!(!same_interface("TwoGigabitEthernet1/0/1", "Twe1/0/1"));
    }

    #[test]
    fn catalyst_9000_names_for_one_port_are_the_same_port() {
        for (a, b) in [
            ("TwentyFiveGigE1/1/1", "Twe1/1/1"),
            ("TwoGigabitEthernet2/0/10", "Tw2/0/10"),
            ("HundredGigE1/0/25", "Hu1/0/25"),
            ("FortyGigabitEthernet1/1/1", "Fo1/1/1"),
            ("AppGigabitEthernet1/0/1", "Ap1/0/1"),
            ("TenGigabitEthernet2/1/4", "Te2/1/4"),
        ] {
            assert!(same_interface(a, b), "{a} vs {b}");
            assert!(same_interface(b, a), "{b} vs {a}");
        }
    }

    #[test]
    fn one_adjacency_named_two_ways_merges_into_one() {
        let cdp = vec![neighbor("AP-1", "GigabitEthernet0/8", Protocol::Cdp)];
        let lldp = vec![neighbor("AP-1", "Gi0/8", Protocol::Lldp)];
        assert_eq!(merge_neighbors(cdp, lldp).len(), 1);
    }

    #[test]
    fn a_catalyst_version_banner_classifies_as_a_switch() {
        // A real C2960CX came back Unknown: the model line sits past the first
        // thirty lines, and the family was missing from the switch list.
        let banner = "\
Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), Version 15.2(7)E, RELEASE SOFTWARE (fc3)
Technical Support: http://www.cisco.com/techsupport
Copyright (c) 1986-2019 by Cisco Systems, Inc.

LAB-CORE-SW1 uptime is 5 weeks
System image file is \"flash:/c2960cx-universalk9-mz.152-7.E.bin\"
";
        let platform = platform_from_version(banner).unwrap();
        assert_eq!(
            crate::classify::classify(Some(&platform), &[], Some(banner)),
            DeviceClass::Switch,
            "platform was {platform:?}"
        );
    }

    /// A Catalyst 9000 on IOS-XE 17, which is what 210 devices in one
    /// real estate are.
    ///
    /// The banner's first line is `Cisco IOS-XE Software, Version …`, so the
    /// "word after `cisco`" heuristic took **IOS-XE** as the model — six
    /// characters, past the three-character guard that exists to skip `IOS` —
    /// and the real `Model Number` line below was never reached. Every switch
    /// then classified as Unknown, which also made *Infrastructure only* tick
    /// none of them.
    #[test]
    fn a_catalyst_9000_is_a_switch_and_not_its_operating_system() {
        let banner = "\
Cisco IOS-XE Software, Version 17.09.04a
Cisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_IOSXE), Version 17.9.4a, RELEASE SOFTWARE (fc4)
Technical Support: http://www.cisco.com/techsupport
Copyright (c) 1986-2023 by Cisco Systems, Inc.

LAB-CORE-1 uptime is 21 weeks, 3 days
System image file is \"flash:cat9k_iosxe.17.09.04a.SPA.bin\"

Technology Package License Information:
Switch/Stack  Model        License Level
------------------------------------------
*1  C9500-48Y4C          network-advantage

Model Number                          : C9500-48Y4C
System Serial Number                  : FXS0000X0AA
";
        let platform = platform_from_version(banner).unwrap();
        assert!(
            !platform.eq_ignore_ascii_case("IOS-XE"),
            "the operating system was taken for a model: {platform:?}",
        );
        assert_eq!(
            crate::classify::classify(Some(&platform), &[], Some(banner)),
            DeviceClass::Switch,
            "platform was {platform:?}",
        );
    }

    /// The 9800 in the same estate is a wireless controller, not a switch.
    #[test]
    fn a_catalyst_9800_is_a_wireless_controller() {
        let banner = "\
Cisco IOS-XE Software, Version 17.09.04a
Cisco IOS Software [Cupertino], C9800 Software (C9800_IOSXE), Version 17.9.4a
LAB-WLC uptime is 3 weeks

Model Number                          : C9800-40-K9
";
        let platform = platform_from_version(banner).unwrap();
        assert_eq!(
            crate::classify::classify(Some(&platform), &[], Some(banner)),
            DeviceClass::WirelessController,
            "platform was {platform:?}",
        );
    }

    /// The heuristic that caused it, stated as a rule: a model has a number in
    /// it. Software names do not.
    #[test]
    fn a_word_after_cisco_is_only_a_model_if_it_looks_like_one() {
        for software in [
            "Cisco IOS-XE Software, Version 17.09.04a\n",
            "Cisco IOS-XR Software, Version 7.5.2\n",
            "Cisco NX-OS Software, Version 9.3(8)\n",
            "Cisco Adaptive Security Appliance Software Version 9.16\n",
        ] {
            let got = platform_from_version(software);
            // Falling back to the whole first line is fine — it is honest, and
            // the classifier reads the version too. Taking a fragment of it and
            // calling it a model is not.
            let got = got.unwrap_or_default();
            for wrong in ["IOS-XE", "IOS-XR", "NX-OS", "Adaptive"] {
                assert_ne!(got, wrong, "took {wrong:?} for a model out of {software:?}");
            }
        }
        // And a real model still comes through.
        assert_eq!(
            platform_from_version("cisco WS-C2960X-24TS-L (APM86XXX) processor\n").as_deref(),
            Some("WS-C2960X-24TS-L"),
        );
        assert_eq!(
            platform_from_version("cisco C9300-48P (X86) processor with 1331521K bytes\n")
                .as_deref(),
            Some("C9300-48P"),
        );
    }

    #[test]
    fn a_model_is_pulled_from_a_version_banner() {
        let ios = "\
Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(4)E7
cisco WS-C2960X-24TS-L (APM86XXX) processor (revision H0) with 524288K bytes
Model number            : WS-C2960X-24TS-L
";
        assert_eq!(
            platform_from_version(ios).as_deref(),
            Some("WS-C2960X-24TS-L")
        );
    }

    #[test]
    fn an_unrecognised_banner_still_yields_something_to_classify_on() {
        let nxos = "Cisco Nexus Operating System (NX-OS) Software\nVersion 9.3(3)";
        let p = platform_from_version(nxos).unwrap();
        assert!(p.contains("Nexus"), "got {p}");
        // And that is enough for the classifier.
        assert_eq!(
            crate::classify::classify(Some(&p), &[], None),
            DeviceClass::Switch
        );
    }

    /// Is 8 seconds too short for a normal device? Measured on a
    /// real subnet: the Cisco at
    /// .7 and the FortiSwitch at .203 answer every open port in 0.00s, while
    /// the two FortiAPs answer nothing at all. So a timeout never means
    /// "slow" on a LAN — it means the packets are going nowhere, and the
    /// message has to say which nowhere.
    #[test]
    fn every_failure_kind_says_what_to_do_about_it() {
        for kind in [
            FailureKind::ReachableNoSsh,
            FailureKind::Unreachable,
            FailureKind::Refused,
            FailureKind::AuthRejected,
            FailureKind::AuthTimedOut,
            FailureKind::NoPrompt,
            FailureKind::HostKeyChanged,
            FailureKind::CommandTimedOut,
        ] {
            let advice = kind.advice();
            assert!(!advice.is_empty(), "{kind:?} has no advice");
            // None of them may tell the operator the device was merely slow,
            // which is the reading "did not answer within 8s" invites.
            assert!(
                !advice.to_ascii_lowercase().contains("slow"),
                "{kind:?} suggests the device is slow: {advice}"
            );
        }
    }

    /// The two an operator most needs told apart must not be the same thing.
    #[test]
    fn up_without_ssh_is_not_the_same_as_nothing_there() {
        assert_ne!(FailureKind::ReachableNoSsh, FailureKind::Unreachable);
        assert_ne!(
            FailureKind::ReachableNoSsh.advice(),
            FailureKind::Unreachable.advice()
        );
        // The one that is up should point at SSH, not at the address.
        assert!(FailureKind::ReachableNoSsh.advice().contains("SSH"));
    }

    /// An error that names its own cause is classified from the error alone;
    /// only a timeout or a bare connect error needs the network asked.
    #[tokio::test]
    async fn an_error_that_knows_its_cause_needs_no_ping() {
        use crate::ssh::SshError;
        let cases = [
            (
                SshError::AuthFailed { host: "h".into() },
                FailureKind::AuthRejected,
            ),
            (
                SshError::NoPrompt { host: "h".into() },
                FailureKind::NoPrompt,
            ),
            (
                SshError::HostKeyChanged("changed".into()),
                FailureKind::HostKeyChanged,
            ),
            (
                SshError::CommandTimeout {
                    host: "h".into(),
                    command: "show run".into(),
                    last_seen: String::new(),
                },
                FailureKind::CommandTimedOut,
            ),
            // The login's own read timing out is a prompt that never
            // came, not a command that stopped part way.
            (
                SshError::CommandTimeout {
                    host: "h".into(),
                    command: crate::ssh::LOGIN_READ.into(),
                    last_seen: String::new(),
                },
                FailureKind::NoPrompt,
            ),
            (
                SshError::AuthTimeout {
                    host: "h".into(),
                    timeout: Duration::from_secs(90),
                },
                FailureKind::AuthTimedOut,
            ),
            (
                SshError::Connect {
                    host: "h".into(),
                    port: 22,
                    source: std::io::Error::from(std::io::ErrorKind::ConnectionRefused),
                },
                FailureKind::Refused,
            ),
        ];
        for (error, want) in cases {
            // An address that cannot parse means `answers_ping` is never
            // consulted, so this asserts the error-only path.
            assert_eq!(classify_failure(&error, "not-an-address").await, want);
        }
    }

    /// A timeout against an address nothing answers is "nothing there", not
    /// a slow device — which is the whole correction.
    #[tokio::test]
    async fn a_timeout_with_no_ping_is_nothing_there() {
        use crate::ssh::SshError;
        // RFC 5737 documentation range: guaranteed to answer nothing.
        let error = SshError::ConnectTimeout {
            host: "192.0.2.1".into(),
            timeout: Duration::from_secs(8),
        };
        assert_eq!(
            classify_failure(&error, "192.0.2.1").await,
            FailureKind::Unreachable
        );
    }

    #[test]
    fn snmp_is_off_unless_asked_for() {
        // A community string is a credential; using one nobody supplied would
        // be surprising, and an estate without SNMP should see no attempts.
        assert!(CrawlOptions::default().snmp.is_empty());
    }

    #[test]
    fn how_a_device_was_reached_is_recorded() {
        // The distinction matters: SSH gives neighbours and an interface
        // table, SNMP gives a name. Presenting them identically would imply
        // the map is more complete than it is.
        assert_ne!(ReachedBy::Ssh, ReachedBy::Snmp);
        let json = serde_json::to_string(&ReachedBy::Snmp).unwrap();
        assert_eq!(json, "\"snmp\"", "the interface reads this");
    }

    #[test]
    fn crawl_options_default_to_something_survivable() {
        // These are the guards against a crawl that never ends: a link nobody
        // remembered, a routing loop, a lab connected to production.
        let o = CrawlOptions::default();
        assert!(o.max_hops > 0 && o.max_hops <= 16);
        assert!(o.max_devices > 0);
        assert!(o.concurrency >= 1);
        assert!(!o.second_factor, "opt in, since most estates do not use it");
    }
}

#[cfg(test)]
mod endpoint_merge_tests {
    use super::*;
    use crate::fortios::Endpoint;

    fn switch_saw(mac: &str, port: &str) -> AttachedDevice {
        AttachedDevice {
            port_kind: PortKind::SwitchPort,
            mac: mac.to_string(),
            port: port.to_string(),
            address: None,
            vendor: Some("Hewlett Packard".to_string()),
            hostname: None,
            class: None,
            port_population: 1,
            vlan: None,
            access_point: None,
        }
    }

    fn fortigate_knows(mac: &str, hostname: &str, kind: &str) -> Endpoint {
        Endpoint {
            mac: mac.to_string(),
            address: Some("192.168.77.71".to_string()),
            hostname: Some(hostname.to_string()),
            hardware_type: Some(kind.to_string()),
            interface: Some("internal3".to_string()),
            online: true,
            ..Endpoint::default()
        }
    }

    #[test]
    fn one_device_seen_twice_stays_one_device() {
        // The switch has the MAC on a port; the FortiGate has the same MAC
        // with a name. Two entries here would draw the printer twice.
        let mut attached = vec![switch_saw("aa:bb:cc:dd:ee:ff", "port5")];
        merge_endpoints(
            &mut attached,
            &[fortigate_knows(
                "aa:bb:cc:dd:ee:ff",
                "HPLJ-3rdfloor",
                "Printer",
            )],
        );
        assert_eq!(attached.len(), 1);
        assert_eq!(attached[0].hostname.as_deref(), Some("HPLJ-3rdfloor"));
        assert_eq!(attached[0].class, Some(crate::types::DeviceClass::Printer));
    }

    #[test]
    fn the_port_the_switch_saw_is_kept() {
        // "port5" is where the cable is. "internal3" is which FortiGate leg
        // the traffic came in on — true, but useless for finding the device.
        let mut attached = vec![switch_saw("aa:bb:cc:dd:ee:ff", "port5")];
        merge_endpoints(
            &mut attached,
            &[fortigate_knows(
                "aa:bb:cc:dd:ee:ff",
                "HPLJ-3rdfloor",
                "Printer",
            )],
        );
        assert_eq!(attached[0].port, "port5");
    }

    #[test]
    fn an_address_the_switch_lacked_is_filled_in() {
        let mut attached = vec![switch_saw("aa:bb:cc:dd:ee:ff", "port5")];
        merge_endpoints(
            &mut attached,
            &[fortigate_knows(
                "aa:bb:cc:dd:ee:ff",
                "HPLJ-3rdfloor",
                "Printer",
            )],
        );
        assert_eq!(attached[0].address.as_deref(), Some("192.168.77.71"));
    }

    #[test]
    fn a_device_only_the_fortigate_saw_is_added() {
        let mut attached = Vec::new();
        merge_endpoints(
            &mut attached,
            &[fortigate_knows(
                "aa:bb:cc:dd:ee:ff",
                "DESKTOP-QA1",
                "Computer",
            )],
        );
        assert_eq!(attached.len(), 1);
        assert_eq!(attached[0].port, "internal3");
    }

    #[test]
    fn a_wireless_device_is_labelled_with_its_ssid() {
        // There is no wired port to name, and an empty port would read as a
        // device nobody can locate.
        let mut attached = Vec::new();
        let wireless = Endpoint {
            mac: "3c:22:fb:aa:bb:cc".to_string(),
            hostname: Some("iPhone".to_string()),
            fortiap_ssid: Some("CorpWiFi".to_string()),
            ..Endpoint::default()
        };
        merge_endpoints(&mut attached, &[wireless]);
        assert_eq!(attached[0].port, "CorpWiFi");
    }

    #[test]
    fn a_fortigate_leg_is_not_reported_as_a_port_count() {
        // One FortiGate interface carries a whole network. Reporting a
        // population would make the uplink heuristic treat every endpoint
        // behind it as a switch.
        let mut attached = Vec::new();
        merge_endpoints(
            &mut attached,
            &[fortigate_knows(
                "aa:bb:cc:dd:ee:ff",
                "DESKTOP-QA1",
                "Computer",
            )],
        );
        assert_eq!(attached[0].port_population, 0);
    }

    #[test]
    fn the_oui_still_answers_when_the_fortigate_does_not() {
        let mut attached = Vec::new();
        // It names where it was seen and nothing else: a record with no
        // place at all is not a sighting.
        let bare = Endpoint {
            mac: crate::arp::normalise_mac("00:00:0c:11:22:33").expect("a valid MAC"),
            interface: Some("internal3".to_string()),
            ..Endpoint::default()
        };
        merge_endpoints(&mut attached, &[bare]);
        assert!(
            attached[0].vendor.is_some(),
            "OUI lookup should have named it"
        );
    }

    /// What a diagram would not draw is not handed over to be drawn: a
    /// record that names no place is no sighting, and a firewall's
    /// sighting under a reached device's own MAC, a spanning-tree bridge
    /// address or a stack member's, is that device and not a host. A
    /// record with no place still gives what it knows to the sighting a
    /// switch has of the same MAC.
    #[test]
    fn what_names_no_place_or_is_a_reached_device_is_not_an_attached_host() {
        let nowhere = |mac: &str, name: &str| Endpoint {
            mac: mac.to_string(),
            address: Some("192.0.2.90".to_string()),
            hostname: Some(name.to_string()),
            ..Endpoint::default()
        };
        let mut attached = vec![switch_saw("025e00000071", "port5")];
        merge_endpoints(
            &mut attached,
            &[
                nowhere("025e00000071", "desk-pc-9"),
                nowhere("025e00000072", "no-place-given"),
            ],
        );
        assert_eq!(attached.len(), 1, "{attached:?}");
        assert_eq!(attached[0].hostname.as_deref(), Some("desk-pc-9"));

        let mut fw = reached(
            "EDGE-FW",
            "192.0.2.1",
            vec![
                sighting("025e00000081", None, None, PortKind::L3Interface),
                sighting("025e00000082", None, None, PortKind::L3Interface),
                sighting("025e00000083", None, Some("core-sw"), PortKind::L3Interface),
                sighting(
                    "025e00000084",
                    Some("192.0.2.84"),
                    Some("desk-pc-1"),
                    PortKind::L3Interface,
                ),
            ],
        );
        fw.class = DeviceClass::Firewall;
        // The switch's own bridge address in its own table, and a host.
        let mut sw = reached(
            "SW1",
            "192.0.2.7",
            vec![
                sighting("025e00000081", None, None, PortKind::SwitchPort),
                sighting("025e00000085", None, None, PortKind::SwitchPort),
            ],
        );
        sw.dns_name = Some("core-sw.example.net".into());
        sw.details.spanning_tree = vec![crate::stp::StpInstance {
            instance: "VLAN0001".into(),
            vlan: Some(1),
            protocol: None,
            root_bridge: None,
            root_priority: None,
            is_root: false,
            root_port: None,
            bridge_address: Some("025e.0000.0081".into()),
            ports: Vec::new(),
        }];
        sw.stack = Some(crate::stacking::StackInfo {
            kind: crate::stacking::StackKind::StackWise,
            members: vec![crate::stacking::StackMember {
                id: "2".into(),
                role: None,
                state: None,
                model: None,
                serial: None,
                mac: Some("02:5e:00:00:00:82".into()),
                priority: None,
            }],
            peer: None,
            inter_switch_link: None,
            peer_reachable: None,
            unverified: false,
        });
        let mut devices = vec![fw, sw];
        forget_known_devices_among_hosts(&mut devices, &[]);
        assert_eq!(
            devices[0]
                .attached
                .iter()
                .map(|a| a.mac.as_str())
                .collect::<Vec<_>>(),
            ["025e00000084"],
            "only the host is left"
        );
        assert_eq!(
            devices[1]
                .attached
                .iter()
                .map(|a| a.mac.as_str())
                .collect::<Vec<_>>(),
            ["025e00000085"],
            "a device is not attached to itself"
        );
    }

    /// A wireless client's access point is named as the controller names
    /// it: by the name where the device store gives one the controller
    /// lists, by the serial a lease gives, and as the store wrote it where
    /// the controller's status lists no such access point. A serial nothing
    /// names is no name, and a wired host has none.
    #[test]
    fn a_wireless_client_names_its_access_point_as_the_controller_does() {
        let ap = |name: &str, serial: &str| crate::fortios::AccessPoint {
            name: name.to_string(),
            serial: Some(serial.to_string()),
            ..Default::default()
        };
        let aps = [
            ap("AP-LOBBY", "FP000FAKE00001"),
            ap("AP-YARD", "FP000FAKE00002"),
        ];
        let client = |name: Option<&str>, id: Option<&str>| Endpoint {
            mac: "025e00000021".to_string(),
            fortiap_ssid: Some("GUEST-NET".to_string()),
            fortiap_name: name.map(str::to_string),
            fortiap_id: id.map(str::to_string),
            ..Endpoint::default()
        };
        let named = |name, id| access_point_of(&client(name, id), &aps);
        assert_eq!(
            named(Some("AP-YARD"), Some("FP000FAKE00002")).as_deref(),
            Some("AP-YARD")
        );
        assert_eq!(
            named(None, Some("fp000fake00001")).as_deref(),
            Some("AP-LOBBY")
        );
        assert_eq!(named(Some("AP-STORE"), None).as_deref(), Some("AP-STORE"));
        assert_eq!(named(None, Some("FP000FAKE00009")), None);
        assert_eq!(named(None, None), None);

        // It reaches the sighting, a switch's sighting of the same client
        // included, and the page under `accessPoint`; a wired host has no
        // such key.
        let mut attached = vec![switch_saw("025e00000022", "port7")];
        let mut on_the_lobby = client(Some("AP-LOBBY"), None);
        let mut also = on_the_lobby.clone();
        also.mac = "025e00000022".to_string();
        on_the_lobby.interface = Some("guest-wifi".to_string());
        merge_endpoints(
            &mut attached,
            &[
                also,
                on_the_lobby,
                fortigate_knows("025e00000023", "desk-pc-2", "Computer"),
            ],
        );
        assert_eq!(
            attached
                .iter()
                .map(|a| a.access_point.as_deref())
                .collect::<Vec<_>>(),
            [Some("AP-LOBBY"), Some("AP-LOBBY"), None]
        );
        assert_eq!(
            serde_json::to_value(&attached[1]).unwrap()["accessPoint"],
            "AP-LOBBY"
        );
        assert!(serde_json::to_value(&attached[2])
            .unwrap()
            .get("accessPoint")
            .is_none());
    }

    #[test]
    fn a_fortigates_sighting_names_an_interface_or_a_wireless_network() {
        let mut attached = vec![switch_saw("aa:bb:cc:dd:ee:01", "port5")];
        let wireless = Endpoint {
            mac: "aa:bb:cc:dd:ee:03".to_string(),
            interface: Some("guest-wifi".to_string()),
            fortiap_ssid: Some("GUEST-NET".to_string()),
            ..Endpoint::default()
        };
        merge_endpoints(
            &mut attached,
            &[
                // The switch has this one on a port, and that stays its place.
                fortigate_knows("aa:bb:cc:dd:ee:01", "HPLJ-3rdfloor", "Printer"),
                fortigate_knows("aa:bb:cc:dd:ee:02", "DESKTOP-QA1", "Computer"),
                wireless,
            ],
        );
        assert_eq!(
            attached
                .iter()
                .map(|a| (a.port.as_str(), a.port_kind))
                .collect::<Vec<_>>(),
            [
                ("port5", PortKind::SwitchPort),
                ("internal3", PortKind::L3Interface),
                ("guest-wifi", PortKind::Ssid),
            ]
        );
        assert_eq!(
            serde_json::to_value(&attached[1]).unwrap()["portKind"],
            "l3_interface"
        );
    }

    /// The entry under the MAC of the router a firewall forwards to holds
    /// the address of a host beyond it, and is no host here. A router whose
    /// entry gives its own address stays, and so does every host.
    #[test]
    fn an_entry_seen_through_a_router_is_not_a_host() {
        let arp: HashMap<String, Vec<std::net::Ipv4Addr>> = HashMap::from([
            (
                "025e00000001".to_string(),
                vec!["203.0.113.1".parse().unwrap()],
            ),
            (
                "025e00000016".to_string(),
                vec!["192.0.2.22".parse().unwrap()],
            ),
            (
                "025e00000031".to_string(),
                vec!["192.0.2.31".parse().unwrap()],
            ),
        ]);
        let next_hops = ["203.0.113.1", "192.0.2.22"];
        let entry = |mac: &str, address: Option<&str>| Endpoint {
            mac: mac.to_string(),
            address: address.map(str::to_string),
            ..Endpoint::default()
        };
        // The way out, under the address of something beyond it, or none.
        assert!(seen_through_a_router(
            &entry("025e00000001", Some("203.0.113.77")),
            &arp,
            &next_hops
        ));
        assert!(seen_through_a_router(
            &entry("025e00000001", None),
            &arp,
            &next_hops
        ));
        // A router inside, under its own address.
        assert!(!seen_through_a_router(
            &entry("025e00000016", Some("192.0.2.22")),
            &arp,
            &next_hops
        ));
        // A host, and a MAC no ARP entry has.
        assert!(!seen_through_a_router(
            &entry("025e00000031", Some("192.0.2.31")),
            &arp,
            &next_hops
        ));
        assert!(!seen_through_a_router(
            &entry("025e00000099", Some("192.0.2.99")),
            &arp,
            &next_hops
        ));
        // A virtual router's address is nobody's own.
        assert!(seen_through_a_router(
            &entry("00005e00016b", Some("192.0.2.1")),
            &arp,
            &[]
        ));
    }

    fn reached(name: &str, address: &str, attached: Vec<AttachedDevice>) -> CrawledDevice {
        CrawledDevice {
            hostname: name.into(),
            address: address.into(),
            addresses: vec![DeviceAddress::management(address)],
            probe_target: address.into(),
            class: DeviceClass::Switch,
            platform: None,
            serial: None,
            version: None,
            neighbors: Vec::new(),
            hops: 0,
            reached_by: ReachedBy::Ssh,
            attached,
            port_channels: Vec::new(),
            default_next_hop: None,
            stack: None,
            details: DeviceDetails::default(),
            dns_name: None,
            location: None,
            evidence: Default::default(),
        }
    }

    fn sighting(
        mac: &str,
        address: Option<&str>,
        name: Option<&str>,
        kind: PortKind,
    ) -> AttachedDevice {
        AttachedDevice {
            mac: mac.into(),
            port: if kind == PortKind::SwitchPort {
                "Gi0/2"
            } else {
                "lan"
            }
            .into(),
            address: address.map(str::to_string),
            vendor: None,
            hostname: name.map(str::to_string),
            class: None,
            port_population: usize::from(kind == PortKind::SwitchPort),
            vlan: None,
            port_kind: kind,
            access_point: None,
        }
    }

    /// A firewall's list of the hosts behind an interface holds the
    /// switches and access points on that network too. Those are devices
    /// already; a switch port one of them was learned on is where it is.
    #[test]
    fn a_known_device_is_not_a_host_behind_an_interface_but_keeps_its_switch_port() {
        let l3 = PortKind::L3Interface;
        let fw = reached(
            "FW1",
            "192.0.2.1",
            vec![
                sighting(
                    "025e00000007",
                    Some("192.0.2.7"),
                    Some("SW1.example.net"),
                    l3,
                ),
                // Another of the switch's addresses, under no name.
                sighting("025e00000008", Some("192.0.2.8"), None, l3),
                // A neighbour by its MAC alone.
                sighting("025e00000050", None, None, l3),
                // A neighbour nobody logged into, by name.
                sighting("025e00000060", None, Some("ap-yard"), PortKind::Ssid),
                sighting("025e00000031", Some("192.0.2.31"), Some("desk-pc-1"), l3),
            ],
        );
        let mut sw = reached(
            "SW1",
            "192.0.2.7",
            vec![sighting(
                "025e00000001",
                Some("192.0.2.1"),
                None,
                PortKind::SwitchPort,
            )],
        );
        sw.addresses
            .push(DeviceAddress::new("192.0.2.8").on("Vlan20"));
        let mut edge = Neighbor {
            serial: None,
            device_id: "EDGE-SW".into(),
            short_name: "EDGE-SW".into(),
            addresses: vec![],
            local_interface: Some("Gi0/1".into()),
            remote_interface: None,
            platform: None,
            capabilities: vec![],
            version: None,
            class: DeviceClass::Switch,
            discovered_by: crate::types::Protocol::Lldp,
            chassis_id: Some("025e.0000.0050".into()),
            peer_mac: None,
            address_source: None,
            vendor: None,
        };
        sw.neighbors.push(edge.clone());
        edge.short_name = "AP-YARD".into();
        edge.chassis_id = None;
        let mut devices = vec![fw, sw];
        forget_known_devices_among_hosts(&mut devices, &[edge]);
        assert_eq!(
            devices[0]
                .attached
                .iter()
                .map(|a| a.mac.as_str())
                .collect::<Vec<_>>(),
            ["025e00000031"]
        );
        assert_eq!(
            devices[1].attached.len(),
            1,
            "the firewall's MAC on Gi0/2 stays"
        );
    }

    /// A firewall's port answers with a MAC of its own, which is not the
    /// address anything names the firewall by. A record under it is the
    /// firewall: no host in its own list or in a router's, and the switch
    /// port that learned it stays as where the firewall is plugged in.
    #[test]
    fn a_record_under_one_of_a_devices_own_port_macs_is_that_device() {
        let l3 = PortKind::L3Interface;
        let mut fw = reached(
            "FW1",
            "192.0.2.1",
            vec![
                sighting("025e000000a2", None, None, l3),
                sighting("025e00000031", Some("192.0.2.31"), Some("desk-pc-1"), l3),
            ],
        );
        fw.details.own_macs = vec![crate::ifmacs::OwnMac {
            port: "internal1".into(),
            mac: "025e000000a2".into(),
        }];
        let router = reached(
            "R1",
            "192.0.2.2",
            vec![sighting("025e000000a2", None, None, l3)],
        );
        let sw = reached(
            "SW1",
            "192.0.2.7",
            vec![sighting("025e000000a2", None, None, PortKind::SwitchPort)],
        );
        let mut devices = vec![fw, router, sw];
        forget_known_devices_among_hosts(&mut devices, &[]);
        let macs = |d: &CrawledDevice| -> Vec<String> {
            d.attached.iter().map(|a| a.mac.clone()).collect()
        };
        assert_eq!(macs(&devices[0]), ["025e00000031"]);
        assert!(macs(&devices[1]).is_empty(), "{:?}", devices[1].attached);
        assert_eq!(macs(&devices[2]), ["025e000000a2"], "the switch port stays");
        // And the page is told whose it is.
        let said = serde_json::to_value(&devices[0]).unwrap();
        assert_eq!(
            said["ownMacs"],
            serde_json::json!([{"port": "internal1", "mac": "025e000000a2"}])
        );
    }

    #[test]
    fn nothing_from_the_fortigate_changes_nothing() {
        let mut attached = vec![switch_saw("aa:bb:cc:dd:ee:ff", "port5")];
        merge_endpoints(&mut attached, &[]);
        assert_eq!(attached.len(), 1);
        assert_eq!(attached[0].hostname, None);
    }

    // ------------------------------------------------ the gateway

    fn tried(addresses: &[&str]) -> HashSet<String> {
        addresses.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn a_default_gateway_is_queued_like_a_neighbour() {
        let options = CrawlOptions::default();
        assert_eq!(
            gateway_to_visit(Some("10.0.2.1"), 0, &options, &tried(&[]), &[]),
            Some("10.0.2.1")
        );
    }

    #[test]
    fn no_route_means_nothing_to_visit() {
        let options = CrawlOptions::default();
        assert_eq!(gateway_to_visit(None, 0, &options, &tried(&[]), &[]), None);
        assert_eq!(
            gateway_to_visit(Some("  "), 0, &options, &tried(&[]), &[]),
            None
        );
    }

    #[test]
    fn a_gateway_outside_the_allowed_subnets_is_not_dialled() {
        let mut options = CrawlOptions::default();
        options.filter.subnets = vec![corelens_probe::sweep::parse_cidr("192.0.2.0/24").unwrap()];
        assert_eq!(
            gateway_to_visit(Some("198.51.100.1"), 0, &options, &tried(&[]), &[]),
            None
        );
        options.filter.exclude_subnets =
            vec![corelens_probe::sweep::parse_cidr("192.0.2.1/32").unwrap()];
        assert_eq!(
            gateway_to_visit(Some("192.0.2.1"), 0, &options, &tried(&[]), &[]),
            None,
            "excluded wins"
        );
    }

    /// A default route out to the internet points at the provider's router.
    /// It is not logged in to with the run's credentials, with no
    /// subnet limit and with one that holds its block: a limit filled in
    /// from a firewall's connected networks names the outside block too.
    /// Only naming the address as a seed makes it one to dial.
    #[test]
    fn a_public_default_gateway_is_the_providers_whatever_the_subnet_limit_says() {
        let mut options = CrawlOptions::default();
        assert_eq!(
            gateway_to_visit(Some("203.0.113.1"), 0, &options, &tried(&[]), &[]),
            None,
            "the provider's router"
        );
        assert_eq!(
            gateway_to_visit(Some("10.0.0.1"), 0, &options, &tried(&[]), &[]),
            Some("10.0.0.1")
        );
        assert_eq!(
            gateway_to_visit(Some("100.64.0.1"), 0, &options, &tried(&[]), &[]),
            Some("100.64.0.1"),
            "carrier-grade NAT is inside"
        );
        options.filter.subnets = vec![
            corelens_probe::sweep::parse_cidr("192.0.2.0/24").unwrap(),
            corelens_probe::sweep::parse_cidr("203.0.113.0/24").unwrap(),
        ];
        assert_eq!(
            gateway_to_visit(Some("203.0.113.1"), 0, &options, &tried(&[]), &[]),
            None,
            "in the limit, and still the provider's"
        );
        options.filter.follow_anywhere = true;
        assert_eq!(
            gateway_to_visit(Some("203.0.113.1"), 0, &options, &tried(&[]), &[]),
            None,
            "following neighbours anywhere is not following a route out"
        );
        let seeds = ["192.0.2.10".to_string(), "203.0.113.1".to_string()];
        assert_eq!(
            gateway_to_visit(Some("203.0.113.1"), 0, &options, &tried(&[]), &seeds),
            Some("203.0.113.1"),
            "a seed is an address asked for by name"
        );
        assert_eq!(
            gateway_decision(Some("203.0.113.1"), 0, &options, &tried(&[]), &[]),
            Err(Some(
                "a public address is the provider's router, which is not logged in to".into()
            )),
            "and the log says why"
        );
    }

    /// The way out is a neighbour of the device whose default route names
    /// it: by its address, on the interface the device's ARP entry for it
    /// is on, with that entry's MAC. A private next hop is the estate's own
    /// and is left to be found; a public one a reached device owns, or a
    /// neighbour already has, is not named twice.
    #[test]
    fn a_providers_router_is_named_as_the_way_out_once() {
        let attached = |mac: &str, port: &str, ip: &str| AttachedDevice {
            mac: mac.into(),
            port: port.into(),
            address: Some(ip.into()),
            vendor: Some("Invented Maker".into()),
            hostname: None,
            class: None,
            port_population: 1,
            vlan: None,
            port_kind: PortKind::L3Interface,
            access_point: None,
        };
        let mut edge = reached("EDGE-FW", "192.0.2.1", Vec::new());
        edge.default_next_hop = Some("203.0.113.1".into());
        edge.attached = vec![attached("02:5e:00:00:00:01", "wan1", "203.0.113.1")];
        let mut core = reached("CORE-SW", "192.0.2.2", Vec::new());
        core.default_next_hop = Some("192.0.2.1".into());
        let mut inner = reached("INNER-FW", "10.0.0.1", Vec::new());
        inner.default_next_hop = Some("10.0.0.254".into());
        let mut devices = vec![edge, core, inner];
        let no_arp = std::collections::BTreeMap::new();
        let named = name_the_ways_out(&mut devices, &[], &no_arp);
        assert_eq!(named.len(), 1, "{named:?}");
        let out = &devices[0].neighbors[0];
        assert_eq!(out.short_name, "203.0.113.1");
        assert_eq!(out.address(), Some("203.0.113.1"));
        assert_eq!(out.class, DeviceClass::Router);
        assert_eq!(out.discovered_by, crate::types::Protocol::DefaultRoute);
        assert_eq!(out.local_interface.as_deref(), Some("wan1"));
        assert_eq!(out.chassis_id.as_deref(), Some("02:5e:00:00:00:01"));
        assert!(devices[1].neighbors.is_empty(), "its next hop is EDGE-FW");
        assert!(devices[2].neighbors.is_empty(), "a private next hop");
        // Asked again, nothing is added: the neighbour is there.
        assert!(name_the_ways_out(&mut devices, &[], &no_arp).is_empty());
        // A seed is a device asked for by name, not a provider's.
        let mut asked = reached("EDGE-2", "192.0.2.3", Vec::new());
        asked.default_next_hop = Some("198.51.100.1".into());
        let mut devices = vec![asked];
        assert!(name_the_ways_out(&mut devices, &["198.51.100.1".to_string()], &no_arp).is_empty());
        // A neighbour heard under the MAC that answers for the next hop is
        // the next hop: one box, already named.
        let mut behind = reached("EDGE-3", "192.0.2.4", Vec::new());
        behind.default_next_hop = Some("198.51.100.1".into());
        behind.neighbors = vec![Neighbor {
            device_id: "PROVIDER-CE".into(),
            short_name: "PROVIDER-CE".into(),
            addresses: Vec::new(),
            local_interface: Some("wan1".into()),
            remote_interface: None,
            platform: None,
            capabilities: Vec::new(),
            version: None,
            class: DeviceClass::Router,
            discovered_by: crate::types::Protocol::Lldp,
            serial: None,
            chassis_id: Some("025e.0000.0009".into()),
            peer_mac: None,
            address_source: None,
            vendor: None,
        }];
        let arp = std::collections::BTreeMap::from([(
            "025e00000009".to_string(),
            vec![std::net::Ipv4Addr::new(198, 51, 100, 1)],
        )]);
        let mut devices = vec![behind];
        assert!(name_the_ways_out(&mut devices, &[], &arp).is_empty());
        assert_eq!(devices[0].neighbors.len(), 1);
    }

    /// An address that took no login and belongs to a device its controller
    /// described is not a failure; one that rejected the login still is,
    /// and so is an address nothing described.
    #[test]
    fn a_described_devices_address_that_took_no_login_is_not_a_failure() {
        let mut ap = reached("AP-LOBBY", "192.0.2.41", Vec::new());
        ap.reached_by = ReachedBy::Reported;
        let mut ap2 = reached("AP-YARD", "192.0.2.43", Vec::new());
        ap2.reached_by = ReachedBy::Reported;
        let mut sw = reached("SW-A", "192.0.2.2", Vec::new());
        // Another address of a switch that was reached, dialled before the
        // switch was read.
        sw.addresses.push(DeviceAddress {
            ip: "192.0.2.130".into(),
            interface: Some("Vlan20".into()),
            is_management: false,
        });
        let failed = |address: &str, kind| CrawlFailure::new(address.into(), String::new(), kind);
        let mut failures = vec![
            failed("192.0.2.130", FailureKind::Unreachable),
            failed("192.0.2.41", FailureKind::Refused),
            failed("192.0.2.43", FailureKind::AuthRejected),
            failed("192.0.2.2", FailureKind::Refused),
            failed("192.0.2.99", FailureKind::Unreachable),
            failed("192.0.2.254", FailureKind::Unreachable),
        ];
        let shared = HashMap::from([(
            "192.0.2.254".to_string(),
            ("SW-A".to_string(), "192.0.2.2".to_string()),
        )]);
        let mut said = forget_failures_of_described_devices(&mut failures, &[ap, ap2, sw], &shared);
        said.sort();
        assert_eq!(
            said,
            [
                ("192.0.2.130", "another address of SW-A (192.0.2.2)"),
                (
                    "192.0.2.254",
                    "the gateway address SW-A (192.0.2.2) shares with other routers"
                ),
                ("192.0.2.41", "AP-LOBBY, which its controller describes"),
            ]
            .map(|(a, b)| (a.to_string(), b.to_string()))
        );
        assert_eq!(
            failures
                .iter()
                .map(|f| f.address.as_str())
                .collect::<Vec<_>>(),
            ["192.0.2.43", "192.0.2.2", "192.0.2.99"]
        );
    }

    #[test]
    fn the_hop_limit_and_the_visited_set_still_apply_to_a_gateway() {
        let options = CrawlOptions {
            max_hops: 1,
            ..Default::default()
        };
        assert_eq!(
            gateway_to_visit(Some("10.0.2.1"), 1, &options, &tried(&[]), &[]),
            None,
            "one hop too far"
        );
        assert_eq!(
            gateway_to_visit(Some("10.0.2.1"), 0, &options, &tried(&[]), &[]),
            Some("10.0.2.1")
        );
        assert_eq!(
            gateway_to_visit(Some("10.0.2.1"), 0, &options, &tried(&["10.0.2.1"]), &[]),
            None,
            "already tried"
        );
    }
}
