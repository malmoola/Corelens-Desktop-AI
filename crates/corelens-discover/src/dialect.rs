//! A vendor is one place to look.
//!
//! Which command reads a routing table, a stack, a default route, a VRF
//! listing or an overlay used to be decided in as many places as there are
//! tables — `routes::commands_for`, `stacking::commands_for`,
//! `defaultroute::commands_for`, `vrftables::dialect_for`,
//! `overlay::dialect_for` — each with its own reading of the version banner.
//! Is what that costs: Cisco syntax sent to an ArubaOS-Switch because
//! one of them had no arm for it. This is the one place: the banner is read
//! once into a [`Dialect`], and the crawler asks it for every command.
//!
//! **Additive, not a rewrite.** Each dialect delegates to the parsers and
//! command lists that already exist and are already tested against captured
//! output, so no fixture changes and no parser moves. What changes is that
//! adding a vendor is one `impl` here, and that `verified_against_hardware`
//! is asked of the dialect rather than of each parser separately — a test
//! below lists every dialect that has not met a device.
//!
//! **The identity half.** The neighbour tables, the ARP and MAC
//! tables and the port channels are asked the same way: a [`Reading`] is a
//! command and the parser that reads its answer, a dialect lists them in
//! the order to try, and `crawl::visit` keeps the first that yields
//! anything. The lists are exactly the sequences the crawler used to work
//! out inline — Cisco first, the ArubaOS-Switch spelling when that answered
//! nothing, Dell's after that — so nothing a device is asked has changed;
//! what changed is that the sequence is written down per platform and
//! checked by the equivalence test below. Trimming a sequence for a
//! platform that is known — not asking a Dell the Aruba question — is a
//! later change, and one that wants a device to try it on.
//!
//! **Two predicates, kept as they were.** The Dell readings key on
//! `dell::detect` and the ArubaOS-Switch ones on `arubasw::is_arubaos_switch`,
//! the two tests the crawler already applied, rather than on [`family_of`].
//! They agree on every banner captured so far; they are kept separate
//! because a Force10 banner that never says "Dell" is a Dell to `detect` and
//! nothing in particular to `family_of`, and folding the two would change
//! which route commands that switch is sent. That is the seam left.
//!
//! **What is still in the crawler.** The FortiOS branch — `get system …`,
//! the switch-controller tables — and ArubaOS-Switch's own `show ip` and
//! `show system` are asked in `crawl::visit` by platform, as before. So
//! are a UniFi switch's neighbours and MAC table: a neighbour's name is in
//! one reply and its address in another, which no list of alternatives
//! to try in turn describes.

use crate::dell::DellOs;
use crate::etherchannel::PortChannel;
use crate::imitators::Imitator;
use crate::interfaces::Interface;
use crate::mac_table::MacEntry;
use crate::overlay::OverlayDialect;
use crate::types::Neighbor;
use crate::vrftables::VrfDialect;

/// One way of asking a table: the command, and the parser that reads what
/// comes back. A dialect lists them in the order to try.
pub struct Reading<T: 'static> {
    pub command: &'static str,
    pub parse: fn(&str) -> Vec<T>,
}

/// The families the crawler tells apart from a version banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    CiscoIos,
    CiscoNxOs,
    AristaEos,
    Junos,
    FortiOs,
    ArubaOsSwitch,
    ArubaOsCx,
    Dell,
    /// Palo Alto Networks PAN-OS.
    PanOs,
    /// The ASA command line, on an ASA or a Firepower running it.
    CiscoAsa,
    /// Check Point Gaia's clish.
    Gaia,
    /// HPE and H3C Comware.
    Comware,
    /// Huawei VRP.
    HuaweiVrp,
    /// MikroTik RouterOS.
    RouterOs,
    /// The Vyatta lineage — Ubiquiti EdgeOS and VyOS.
    Vyatta,
    /// A Cisco AireOS wireless controller. A 9800 runs IOS-XE.
    AireOs,
    /// An Aruba Mobility controller or Instant cluster.
    ArubaController,
    /// NVIDIA Cumulus Linux.
    Cumulus,
    /// SONiC, community or Enterprise.
    Sonic,
    /// NVIDIA Onyx, once Mellanox's MLNX-OS.
    Onyx,
    /// A UniFi switch, in the BusyBox shell it answers SSH with.
    Unifi,
    /// Nothing recognised: the Cisco commands are tried, because they are the
    /// ones most other vendors imitate, and a refusal is reported as one.
    Generic,
}

impl Family {
    /// Who makes the platform, in the words the discovery catalogs use.
    /// `None` where one dialect stands for several makers' platforms
    /// (EdgeOS and VyOS, SONiC) or for none recognised.
    pub fn vendor(self) -> Option<&'static str> {
        Some(match self {
            Family::CiscoIos | Family::CiscoNxOs | Family::CiscoAsa | Family::AireOs => "Cisco",
            Family::AristaEos => "Arista",
            Family::Junos => "Juniper",
            Family::FortiOs => "Fortinet",
            Family::ArubaOsSwitch | Family::ArubaOsCx | Family::ArubaController => "Aruba (HPE)",
            Family::Dell => "Dell",
            Family::PanOs => "Palo Alto Networks",
            Family::Gaia => "Check Point",
            Family::Comware => "HPE",
            Family::HuaweiVrp => "Huawei",
            Family::RouterOs => "MikroTik",
            Family::Cumulus | Family::Onyx => "NVIDIA",
            Family::Unifi => "Ubiquiti",
            Family::Vyatta | Family::Sonic | Family::Generic => return None,
        })
    }
}

/// The version spellings tried in order until one answers. A
/// platform that rejects the first costs one rejected command per spelling
/// before its own; FortiOS is recognised from its rejection and stops at once.
pub const VERSION_COMMANDS: &[&str] = &[
    "show version",
    "display version",
    "show system info",
    "show sysinfo",
    "/system resource print",
    // Cumulus has no `show version`; bash says so, and this is where
    // it names itself.
    "net show system",
    // Cumulus 5 removed NCLU; NVUE's `product-name` (or `build`)
    // says `Cumulus Linux`.
    crate::nvue::SYSTEM,
    // A UniFi switch's shell has none of the above; this is the program
    // that says what the switch is.
    crate::unifi::INFO,
];

/// Whether a version spelling is a program a Unix shell runs, where the
/// others are a network operating system's own words.
fn runs_in_a_shell(command: &str) -> bool {
    command == "net show system" || command == crate::nvue::SYSTEM || command == crate::unifi::INFO
}

/// The version spellings asked one at a time, and what came of them.
///
/// Every spelling in [`VERSION_COMMANDS`] is tried in order until one
/// identifies the platform, with one exception: once a Unix shell has said
/// it has no such program, only the spellings a shell runs are still worth
/// asking, and the one its kind of shell is known to have goes first. A
/// BusyBox shell is asked `mca-cli-op info` next, not five more network
/// commands it will refuse.
///
/// **A refusal is not a banner.** When nothing identified the platform,
/// [`VersionProbe::banner`] is empty: what a device said in refusing a
/// command is not its model, its software or its name. A refusal that
/// names the family by itself (FortiOS's) is kept, because that is all the
/// identification there is; [`describes`] is what stops it being read as
/// anything more.
#[derive(Debug, Default)]
pub struct VersionProbe {
    asked: Vec<&'static str>,
    shell: Option<crate::cli::Shell>,
    identified: Option<(&'static str, String)>,
}

impl VersionProbe {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next spelling to send, or `None` once one identified the
    /// platform or all worth asking were refused. Each call is one
    /// question: its answer goes to [`VersionProbe::answered`].
    pub fn next_command(&mut self) -> Option<&'static str> {
        if self.identified.is_some() {
            return None;
        }
        let unasked = |c: &&&'static str| !self.asked.contains(*c);
        let next = match self.shell {
            None => VERSION_COMMANDS.iter().find(unasked),
            Some(shell) => {
                let its_own = |c: &&&'static str| {
                    (**c == crate::unifi::INFO) == (shell == crate::cli::Shell::BusyBox)
                };
                let in_a_shell = || VERSION_COMMANDS.iter().filter(|c| runs_in_a_shell(c));
                in_a_shell()
                    .filter(its_own)
                    .find(unasked)
                    .or_else(|| in_a_shell().find(unasked))
            }
        }
        .copied()?;
        self.asked.push(next);
        Some(next)
    }

    /// What the device answered to the spelling last handed out.
    pub fn answered(&mut self, output: String) {
        let Some(command) = self.asked.last().copied() else {
            return;
        };
        if identifies(&output) {
            self.identified = Some((command, output));
        } else if self.shell.is_none() {
            self.shell = crate::cli::shell_without_the_program(&output);
        }
    }

    /// Every spelling sent so far, in order.
    pub fn asked(&self) -> &[&'static str] {
        &self.asked
    }

    /// The spelling that identified the platform, if one did.
    pub fn command(&self) -> Option<&'static str> {
        self.identified.as_ref().map(|(command, _)| *command)
    }

    /// The answer that identified the platform; empty when none did.
    pub fn banner(&self) -> &str {
        self.identified
            .as_ref()
            .map(|(_, banner)| banner.as_str())
            .unwrap_or("")
    }

    /// The dialect every later question is asked in. The one the banner
    /// names, where a spelling identified the platform. Where none did and
    /// a Unix shell said it has no such program, the shell is not one of
    /// the platforms read through a shell, and it is asked nothing
    /// further: every network command would be refused as the version
    /// commands were. Otherwise the unrecognised dialect, whose commands
    /// are the ones most platforms imitate.
    pub fn dialect(&self) -> Box<dyn Dialect> {
        match (&self.identified, self.shell) {
            (Some((_, banner)), _) => dialect_for(banner),
            (None, Some(shell)) => Box::new(UnrecognisedShell(shell)),
            (None, None) => dialect_for(""),
        }
    }

    /// [`VersionProbe::banner`], owned.
    pub fn into_banner(self) -> String {
        self.identified
            .map(|(_, banner)| banner)
            .unwrap_or_default()
    }
}

/// The part of a version reply that describes the device: all of it, or
/// nothing where the reply is a refusal. FortiOS is recognised by how it
/// refuses `show version`, and that text says which family it is and
/// nothing else about the box.
pub fn describes(version: &str) -> &str {
    if crate::cli::command_was_rejected(version).is_some() {
        ""
    } else {
        version
    }
}

/// What a platform says about itself, read the platform's way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// The model as the device writes it; `None` where the version text
    /// carries none and the ordinary reader should try.
    pub model: Option<String>,
    /// Chassis serials, in order; empty where the ordinary reader should try.
    pub serials: Vec<String>,
    /// The device's own name, where its prompt is not it: a UniFi switch's
    /// prompt follows the name with a model code and the firmware.
    pub hostname: Option<String>,
    /// The software release, where the version text's first line is not
    /// it.
    pub software: Option<String>,
    /// What kind of box its system runs on, where these replies say which
    /// system it is and the version text alone did not.
    pub class: Option<crate::types::DeviceClass>,
}

/// Whether an answer to one of [`VERSION_COMMANDS`] is the one to keep: the
/// device answered rather than refused, or its refusal alone names the family.
pub fn identifies(output: &str) -> bool {
    !output.trim().is_empty()
        && (crate::cli::command_was_rejected(output).is_none()
            || family_of(output) != Family::Generic)
}

/// Everything the crawler needs to ask a platform, in one place.
pub trait Dialect: Send + Sync {
    fn family(&self) -> Family;
    /// A short name for a log line and the roadmap.
    fn name(&self) -> &'static str;
    /// The commands that read the routing tables, IPv4 then IPv6.
    fn route_commands(&self) -> &'static [&'static str];
    /// The commands that read a stack or virtual chassis.
    fn stack_commands(&self) -> &'static [&'static str];
    /// The commands that read the default route.
    fn default_route_commands(&self) -> &'static [&'static str];
    /// How per-VRF tables are listed and read.
    fn vrf(&self) -> VrfDialect;
    /// How VXLAN/EVPN is read.
    fn overlay(&self) -> OverlayDialect;
    /// The ways of reading the CDP neighbours, tried until one yields any.
    fn cdp_readings(&self) -> &'static [Reading<Neighbor>];
    /// The ways of reading the LLDP neighbours, the same way.
    fn lldp_readings(&self) -> &'static [Reading<Neighbor>];
    /// The commands that read the ARP table, tried until one yields any;
    /// one parser reads every spelling of it.
    fn arp_commands(&self) -> &'static [&'static str];
    /// The ways of reading the MAC address table.
    fn mac_table_readings(&self) -> &'static [Reading<MacEntry>];
    /// The ways of reading the port channels.
    fn port_channel_readings(&self) -> &'static [Reading<PortChannel>];
    /// The ways of reading the interfaces and their addresses.
    fn interface_readings(&self) -> &'static [Reading<Interface>];
    /// Where policy routing is applied, read with the routing table
    /// so a trace can say it was not evaluated.
    fn policy_route_readings(&self) -> &'static [Reading<crate::policyroutes::PolicyRoute>];
    /// The access points a controller manages, as neighbours it
    /// reported. Empty on anything that is not a controller.
    fn ap_readings(&self) -> &'static [Reading<Neighbor>];
    /// Commands asked after the version because the identity is not
    /// all in it — Junos's `show chassis hardware`. Their answers are handed
    /// to [`Dialect::identity`] in this order.
    fn identity_commands(&self) -> &'static [&'static str];
    /// The model and serials, read the platform's way from the
    /// version text and the answers to `identity_commands`. A default
    /// `Identity` means the ordinary readers decide.
    fn identity(&self, version: &str, extra: &[String]) -> Identity;
    /// The command that turns paging off on this platform, sent once
    /// the platform is known. `connect` has already tried `terminal length
    /// 0` and, if that was refused, `no page`; those two are not sent again.
    fn paging_off(&self) -> Option<&'static str>;
    /// Whether every part of this dialect has met a device of its family.
    /// A dialect built from documentation says so until it has.
    fn verified_against_hardware(&self) -> bool;
    /// What a device of this family is when its model says
    /// nothing the classifier knows. `None` leaves it to the classifier.
    fn default_class(&self) -> Option<crate::types::DeviceClass> {
        None
    }
    /// Whether the ports, VLANs, trunks, spanning tree and counters
    /// are read with Cisco's spellings (which the families that imitate
    /// Cisco answer). A family that does not is asked none of them, rather
    /// than twenty-five rejected commands it will never answer.
    fn reads_cisco_details(&self) -> bool {
        true
    }
    /// The spellings of the listing that states each of the device's own
    /// interfaces' MAC addresses, tried until one gives any. None for a
    /// family whose command line has no such listing under either name: it
    /// would be asked two commands it can only refuse.
    fn own_interface_listings(&self) -> &'static [&'static str] {
        crate::devicelinks::INTERFACE_LISTINGS
    }
    /// Whether this is a device that is asked nothing once it is known
    /// for what it is: none of the lists above holds a command, and the
    /// tables a run asked for are left unread.
    fn asks_nothing(&self) -> bool {
        false
    }
}

/// A Unix shell that is none of the platforms read through one: a host
/// with bash or BusyBox that answered every version spelling a shell runs
/// with "no such program". It has no network command line, so it is asked
/// nothing: its name is the one in its prompt and its address the one it
/// answered on.
struct UnrecognisedShell(crate::cli::Shell);

impl Dialect for UnrecognisedShell {
    /// A host with bash that is none of the platforms read through one is
    /// a server. BusyBox is what small appliances of any kind run.
    fn default_class(&self) -> Option<crate::types::DeviceClass> {
        (self.0 == crate::cli::Shell::Bash).then_some(crate::types::DeviceClass::Server)
    }
    fn family(&self) -> Family {
        Family::Generic
    }
    fn name(&self) -> &'static str {
        "unrecognised Unix shell (asked nothing further)"
    }
    fn route_commands(&self) -> &'static [&'static str] {
        &[]
    }
    fn stack_commands(&self) -> &'static [&'static str] {
        &[]
    }
    fn default_route_commands(&self) -> &'static [&'static str] {
        &[]
    }
    // Never asked: `asks_nothing` stops the reader before either is used.
    fn vrf(&self) -> VrfDialect {
        VrfDialect::Cisco
    }
    fn overlay(&self) -> OverlayDialect {
        OverlayDialect::NxOs
    }
    fn cdp_readings(&self) -> &'static [Reading<Neighbor>] {
        &[]
    }
    fn lldp_readings(&self) -> &'static [Reading<Neighbor>] {
        &[]
    }
    fn arp_commands(&self) -> &'static [&'static str] {
        &[]
    }
    fn mac_table_readings(&self) -> &'static [Reading<MacEntry>] {
        &[]
    }
    fn port_channel_readings(&self) -> &'static [Reading<PortChannel>] {
        &[]
    }
    fn interface_readings(&self) -> &'static [Reading<Interface>] {
        &[]
    }
    fn policy_route_readings(&self) -> &'static [Reading<crate::policyroutes::PolicyRoute>] {
        &[]
    }
    fn ap_readings(&self) -> &'static [Reading<Neighbor>] {
        &[]
    }
    fn identity_commands(&self) -> &'static [&'static str] {
        &[]
    }
    fn identity(&self, _version: &str, _extra: &[String]) -> Identity {
        Identity::default()
    }
    fn paging_off(&self) -> Option<&'static str> {
        None
    }
    fn verified_against_hardware(&self) -> bool {
        true
    }
    fn reads_cisco_details(&self) -> bool {
        false
    }
    fn own_interface_listings(&self) -> &'static [&'static str] {
        &[]
    }
    fn asks_nothing(&self) -> bool {
        true
    }
}

// The sequences, as the crawler asked them, one static per
// distinct sequence so a dialect hands back a slice and nothing allocates.
static CDP: &[Reading<Neighbor>] = &[
    Reading {
        command: "show cdp neighbors detail",
        parse: crate::cdp::parse_cdp_detail,
    },
    // ArubaOS-Switch answers the Cisco form with a table the Cisco
    // parser reads as nothing; asked only then, so a Cisco with no
    // neighbours pays one rejected command and a working estate nothing.
    Reading {
        command: "show cdp neighbors",
        parse: crate::arubasw::parse_cdp_neighbors,
    },
];
static LLDP: &[Reading<Neighbor>] = &[
    Reading {
        command: "show lldp neighbors detail",
        parse: crate::lldp::parse_lldp_detail,
    },
    Reading {
        command: "show lldp info remote-device",
        parse: crate::arubasw::parse_lldp_remote_devices,
    },
];
// OS10 answers `show lldp neighbors` with a four-column table.
static LLDP_DELL: &[Reading<Neighbor>] = &[
    Reading {
        command: "show lldp neighbors detail",
        parse: crate::lldp::parse_lldp_detail,
    },
    Reading {
        command: "show lldp info remote-device",
        parse: crate::arubasw::parse_lldp_remote_devices,
    },
    Reading {
        command: "show lldp neighbors",
        parse: crate::dell::parse_lldp_neighbors,
    },
];
// ArubaOS-Switch spells it `show arp`. By result rather than by
// platform on purpose: a device that answered the first with nothing has
// cost one more command, and a platform string that is wrong costs nothing.
static ARP: &[&str] = &["show ip arp", "show arp"];
// A Nexus keeps a table per VRF and `show ip arp` shows the default one
// alone — which, on a switch reached through `mgmt0` in the management VRF,
// is often empty. Every VRF first; the plain spelling for a release that
// refuses the option.
static ARP_NXOS: &[&str] = &["show ip arp vrf all", "show ip arp"];
static MAC: &[Reading<MacEntry>] = &[
    Reading {
        command: "show mac address-table",
        parse: crate::mac_table::parse_mac_table,
    },
    Reading {
        command: "show mac-address",
        parse: crate::arubasw::parse_mac_address_table,
    },
];
// OS9 spells the table with hyphens; OS10 and the N-series spell it
// as Cisco does but write their ports as `ethernet1/1/6`, so the same
// command is read again by Dell's parser.
static MAC_DELL_OS9: &[Reading<MacEntry>] = &[
    Reading {
        command: "show mac address-table",
        parse: crate::mac_table::parse_mac_table,
    },
    Reading {
        command: "show mac-address",
        parse: crate::arubasw::parse_mac_address_table,
    },
    Reading {
        command: "show mac-address-table",
        parse: crate::dell::parse_mac_address_table,
    },
];
static MAC_DELL: &[Reading<MacEntry>] = &[
    Reading {
        command: "show mac address-table",
        parse: crate::mac_table::parse_mac_table,
    },
    Reading {
        command: "show mac-address",
        parse: crate::arubasw::parse_mac_address_table,
    },
    Reading {
        command: "show mac address-table",
        parse: crate::dell::parse_mac_address_table,
    },
];
// FortiOS rejects the command harmlessly and the parser reads an
// empty answer as no bundles.
static PORT_CHANNELS: &[Reading<PortChannel>] = &[Reading {
    command: "show etherchannel summary",
    parse: crate::etherchannel::parse_etherchannel_summary,
}];
// NX-OS has no `show etherchannel summary`; its own, with one column more.
static PORT_CHANNELS_NXOS: &[Reading<PortChannel>] = &[Reading {
    command: "show port-channel summary",
    parse: crate::etherchannel::parse_nxos_port_channel_summary,
}];
// By platform rather than by result, because a Cisco with no
// bundles is common and should not pay a rejected command for it.
static PORT_CHANNELS_ARUBA: &[Reading<PortChannel>] = &[
    Reading {
        command: "show etherchannel summary",
        parse: crate::etherchannel::parse_etherchannel_summary,
    },
    Reading {
        command: "show trunks",
        parse: crate::arubasw::parse_trunks,
    },
];
// Junos, from its documentation. No CDP on this platform.
static NO_NEIGHBOURS: &[Reading<Neighbor>] = &[];
// AOS-CX, from a real 6200 and ntc's captures.
static LLDP_ARUBACX: &[Reading<Neighbor>] = &[Reading {
    command: "show lldp neighbor-info detail",
    parse: crate::arubacx::parse_lldp_neighbor_info_detail,
}];
static MAC_ARUBACX: &[Reading<MacEntry>] = &[Reading {
    command: "show mac-address-table",
    parse: crate::arubacx::parse_mac_address_table,
}];
// What the collector reads a CX switch with — `show interface`
// names every address and every LAG's members; `show arp all-vrfs` every
// VRF's neighbours.
static INTERFACES_ARUBACX: &[Reading<Interface>] = &[
    Reading {
        command: "show interface",
        parse: crate::arubacx::parse_interfaces,
    },
    Reading {
        command: "show ip interface brief",
        parse: crate::interfaces::parse_ip_interface_brief,
    },
];
static PORT_CHANNELS_ARUBACX: &[Reading<PortChannel>] = &[Reading {
    command: "show interface",
    parse: crate::arubacx::parse_lags,
}];
static ARP_ARUBACX: &[&str] = &["show arp all-vrfs", "show arp"];
static LLDP_JUNOS: &[Reading<Neighbor>] = &[Reading {
    command: "show lldp neighbors",
    parse: crate::junos::parse_lldp_neighbors,
}];
static ARP_JUNOS: &[&str] = &["show arp no-resolve"];
static MAC_JUNOS: &[Reading<MacEntry>] = &[Reading {
    command: "show ethernet-switching table",
    parse: crate::junos::parse_switching_table,
}];
static PORT_CHANNELS_JUNOS: &[Reading<PortChannel>] = &[Reading {
    command: "show lacp interfaces",
    parse: crate::junos::parse_lacp_interfaces,
}];
static INTERFACES_JUNOS: &[Reading<Interface>] = &[Reading {
    command: "show interfaces terse",
    parse: crate::junos::parse_interfaces_terse,
}];
// Arista, from its documentation. EOS has no CDP; its LLDP
// detail is a block per interface; its bundles print in a table of its
// own, with the name first and no group number, read against a capture.
static LLDP_ARISTA: &[Reading<Neighbor>] = &[Reading {
    command: "show lldp neighbors detail",
    parse: crate::arista::parse_lldp_detail,
}];
static PORT_CHANNELS_ARISTA: &[Reading<PortChannel>] = &[Reading {
    command: "show port-channel summary",
    parse: crate::arista::parse_port_channel_summary,
}];
// PAN-OS, from its documentation.
static LLDP_PANOS: &[Reading<Neighbor>] = &[Reading {
    command: "show lldp neighbors all",
    parse: crate::panos::parse_lldp_neighbors,
}];
static ARP_PANOS: &[&str] = &["show arp all"];
static INTERFACES_PANOS: &[Reading<Interface>] = &[Reading {
    command: "show interface all",
    parse: crate::panos::parse_interface_all,
}];
// The ASA, from its documentation.
static ARP_ASA: &[&str] = &["show arp"];
static INTERFACES_ASA: &[Reading<Interface>] = &[Reading {
    command: "show interface ip brief",
    parse: crate::interfaces::parse_ip_interface_brief,
}];
// Gaia. Comware. Huawei. RouterOS.
// The Vyatta lineage. Controllers.
static ARP_GAIA: &[&str] = &["show arp dynamic all"];
static INTERFACES_GAIA: &[Reading<Interface>] = &[Reading {
    command: "show interfaces all",
    parse: crate::gaia::parse_interfaces_all,
}];
static LLDP_COMWARE: &[Reading<Neighbor>] = &[Reading {
    command: "display lldp neighbor-information list",
    parse: crate::comware::parse_lldp_neighbor_list,
}];
// NVIDIA Onyx.
static LLDP_ONYX: &[Reading<Neighbor>] = &[Reading {
    command: "show lldp remote",
    parse: crate::onyx::parse_lldp_remote,
}];
static MAC_ONYX: &[Reading<MacEntry>] = &[Reading {
    command: "show mac-address-table",
    parse: crate::mac_table::parse_mac_table,
}];
static PORT_CHANNELS_ONYX: &[Reading<PortChannel>] = &[Reading {
    command: "show interfaces port-channel summary",
    parse: crate::onyx::parse_port_channel_summary,
}];
static ARP_DISPLAY: &[&str] = &["display arp"];
static MAC_COMWARE: &[Reading<MacEntry>] = &[Reading {
    command: "display mac-address",
    parse: crate::comware::parse_mac_address,
}];
static PORT_CHANNELS_COMWARE: &[Reading<PortChannel>] = &[Reading {
    command: "display link-aggregation verbose",
    parse: crate::comware::parse_link_aggregation,
}];
static INTERFACES_COMWARE: &[Reading<Interface>] = &[Reading {
    command: "display ip interface brief",
    parse: crate::comware::parse_ip_interface_brief,
}];
static LLDP_HUAWEI: &[Reading<Neighbor>] = &[Reading {
    command: "display lldp neighbor brief",
    parse: crate::huawei::parse_lldp_neighbor_brief,
}];
static PORT_CHANNELS_HUAWEI: &[Reading<PortChannel>] = &[Reading {
    command: "display eth-trunk",
    parse: crate::huawei::parse_eth_trunk,
}];
static INTERFACES_HUAWEI: &[Reading<Interface>] = &[Reading {
    command: "display ip interface brief",
    parse: crate::huawei::parse_ip_interface_brief,
}];
static LLDP_ROUTEROS: &[Reading<Neighbor>] = &[Reading {
    command: "/ip neighbor print detail without-paging",
    parse: crate::routeros::parse_neighbors,
}];
static ARP_ROUTEROS: &[&str] = &["/ip arp print without-paging"];
static MAC_ROUTEROS: &[Reading<MacEntry>] = &[Reading {
    command: "/interface bridge host print without-paging",
    parse: crate::routeros::parse_bridge_hosts,
}];
static INTERFACES_ROUTEROS: &[Reading<Interface>] = &[Reading {
    command: "/ip address print without-paging",
    parse: crate::routeros::parse_ip_address,
}];
static LLDP_VYATTA: &[Reading<Neighbor>] = &[Reading {
    command: "show lldp neighbors detail",
    parse: crate::vyatta::parse_lldp_detail,
}];
static INTERFACES_VYATTA: &[Reading<Interface>] = &[Reading {
    command: "show interfaces",
    parse: crate::vyatta::parse_interfaces,
}];
static APS_CISCO: &[Reading<Neighbor>] = &[Reading {
    command: "show ap summary",
    parse: crate::wlc::parse_ap_table,
}];
static APS_ARUBA: &[Reading<Neighbor>] = &[
    Reading {
        command: "show ap database",
        parse: crate::wlc::parse_ap_table,
    },
    Reading {
        command: "show aps",
        parse: crate::wlc::parse_ap_table,
    },
];
// Policy routing, where the platform lists it.
static POLICY_IOS: &[Reading<crate::policyroutes::PolicyRoute>] = &[Reading {
    command: "show ip policy",
    parse: crate::policyroutes::parse_ip_policy,
}];
static POLICY_FORTIOS: &[Reading<crate::policyroutes::PolicyRoute>] = &[Reading {
    command: "show router policy",
    parse: crate::policyroutes::parse_fortios_policy,
}];
static NO_POLICY: &[Reading<crate::policyroutes::PolicyRoute>] = &[];
// Cumulus. SONiC. Both read lldpd's detail first, for the
// management address, and their own summary table when that is refused.
// Cumulus 5's NVUE first — its LLDP detail as JSON, then as
// lldpd's own layout — because a login without root cannot reach lldpd's
// socket there; then lldpctl and NCLU for Cumulus 4; and last the names
// `nv show interface` prints with no address to go on.
static LLDP_CUMULUS: &[Reading<Neighbor>] = &[
    Reading {
        command: "nv show interface lldp-detail -o json",
        parse: crate::nvue::neighbours,
    },
    Reading {
        command: "nv show interface lldp-detail",
        parse: crate::nvue::neighbours,
    },
    Reading {
        command: "lldpctl",
        parse: crate::vyatta::parse_lldp_detail,
    },
    Reading {
        command: "net show lldp",
        parse: crate::cumulus::parse_net_show_lldp,
    },
    Reading {
        command: "nv show interface",
        parse: crate::nvue::neighbours,
    },
];
static ARP_LINUX: &[&str] = &["ip neigh show"];
static MAC_CUMULUS: &[Reading<MacEntry>] = &[Reading {
    command: "bridge fdb show",
    parse: crate::cumulus::parse_bridge_fdb,
}];
static PORT_CHANNELS_CUMULUS: &[Reading<PortChannel>] = &[
    Reading {
        command: "nv show interface -o json",
        parse: crate::nvue::parse_bonds,
    },
    Reading {
        command: "nv show interface bond-members",
        parse: crate::nvue::parse_bond_members,
    },
    Reading {
        command: "net show interface bonds",
        parse: crate::cumulus::parse_bonds,
    },
];
// NVUE's interface list as JSON, then as the table the
// operator captured; Linux's own for Cumulus 4.
static INTERFACES_CUMULUS: &[Reading<Interface>] = &[
    Reading {
        command: "nv show interface -o json",
        parse: crate::nvue::parse_interfaces,
    },
    Reading {
        command: "nv show interface",
        parse: crate::nvue::parse_interfaces,
    },
    Reading {
        command: "ip -4 -o addr show",
        parse: crate::cumulus::parse_ip_addr,
    },
];
static LLDP_SONIC: &[Reading<Neighbor>] = &[
    Reading {
        command: "show lldp neighbors",
        parse: crate::vyatta::parse_lldp_detail,
    },
    Reading {
        command: "show lldp table",
        parse: crate::sonic::parse_lldp_table,
    },
];
static ARP_SONIC: &[&str] = &["show arp"];
static MAC_SONIC: &[Reading<MacEntry>] = &[Reading {
    command: "show mac",
    parse: crate::sonic::parse_mac,
}];
static PORT_CHANNELS_SONIC: &[Reading<PortChannel>] = &[Reading {
    command: "show interfaces portchannel",
    parse: crate::sonic::parse_portchannels,
}];
static INTERFACES_SONIC: &[Reading<Interface>] = &[Reading {
    command: "show ip interfaces",
    parse: crate::sonic::parse_ip_interfaces,
}];
static NO_MACS: &[Reading<MacEntry>] = &[];
static NO_PORT_CHANNELS: &[Reading<PortChannel>] = &[];
static INTERFACES_BRIEF: &[Reading<Interface>] = &[Reading {
    command: "show ip interface brief",
    parse: crate::interfaces::parse_ip_interface_brief,
}];
static NO_INTERFACES: &[Reading<Interface>] = &[];
static PORT_CHANNELS_DELL: &[Reading<PortChannel>] = &[
    Reading {
        command: "show etherchannel summary",
        parse: crate::etherchannel::parse_etherchannel_summary,
    },
    Reading {
        command: "show port-channel summary",
        parse: crate::dell::parse_port_channel_summary,
    },
];

/// One implementation per family, all delegating to what exists. The hint
/// each one hands the command lists is the word those lists already key on.
struct Known {
    family: Family,
    name: &'static str,
    hint: &'static str,
    verified: bool,
    /// `None` where nothing is sent: FortiOS pages nothing this reads,
    /// and RouterOS is asked `without-paging` per command.
    paging_off: Option<&'static str>,
    interfaces: &'static [Reading<Interface>],
}

/// A dialect as read off one banner: the family's command lists, and the
/// two identity predicates the crawler applied to that banner.
struct Chosen {
    known: &'static Known,
    dell: Option<DellOs>,
    aruba_switch: bool,
    /// A Catalyst 9800 is IOS-XE with an AP table.
    wlc_9800: bool,
    /// ArubaOS on an access point: its version text says how long the AP
    /// has been up, a controller's how long the switch has.
    instant_ap: bool,
    /// Which of the platforms that imitate Cisco's commands this is.
    imitator: Option<Imitator>,
    /// [`class_said`] of the version text.
    said_class: Option<crate::types::DeviceClass>,
}

impl Dialect for Chosen {
    fn family(&self) -> Family {
        self.known.family
    }
    fn name(&self) -> &'static str {
        self.known.name
    }
    fn route_commands(&self) -> &'static [&'static str] {
        crate::routes::commands_for(self.known.hint)
    }
    fn stack_commands(&self) -> &'static [&'static str] {
        crate::stacking::commands_for(self.known.hint)
    }
    fn default_route_commands(&self) -> &'static [&'static str] {
        // A small business switch lists its gateway with its addresses.
        if self.imitator == Some(Imitator::SmallBusiness) {
            return &["show ip interface"];
        }
        crate::defaultroute::commands_for(self.known.hint)
    }
    fn vrf(&self) -> VrfDialect {
        crate::vrftables::dialect_for(self.known.hint)
    }
    fn overlay(&self) -> OverlayDialect {
        crate::overlay::dialect_for(self.known.hint)
    }
    fn cdp_readings(&self) -> &'static [Reading<Neighbor>] {
        use Family::*;
        match self.known.family {
            Junos | AristaEos | PanOs | CiscoAsa | Gaia | Comware | HuaweiVrp | RouterOs
            | Vyatta | AireOs | ArubaController | Cumulus | Sonic | ArubaOsCx | Unifi | FortiOs
            | Onyx => NO_NEIGHBOURS,
            _ => CDP,
        }
    }
    fn lldp_readings(&self) -> &'static [Reading<Neighbor>] {
        use Family::*;
        match self.known.family {
            Junos => LLDP_JUNOS,
            ArubaOsCx => LLDP_ARUBACX,
            AristaEos => LLDP_ARISTA,
            PanOs => LLDP_PANOS,
            Comware => LLDP_COMWARE,
            HuaweiVrp => LLDP_HUAWEI,
            RouterOs => LLDP_ROUTEROS,
            Vyatta => LLDP_VYATTA,
            Cumulus => LLDP_CUMULUS,
            Sonic => LLDP_SONIC,
            Onyx => LLDP_ONYX,
            // A UniFi switch's neighbours are in two replies that are read
            // together (`crate::unifi::neighbours`), not in one of a list.
            CiscoAsa | Gaia | AireOs | ArubaController | Unifi => NO_NEIGHBOURS,
            // FortiOS has none of these tables under another platform's
            // name. What it has — a FortiSwitch's LLDP, a FortiGate's
            // managed switches and access points, its interfaces, ARP and
            // MAC tables — is read with its own commands once `get system
            // status` has said which of the two it is.
            FortiOs => NO_NEIGHBOURS,
            _ if self.dell.is_some() => LLDP_DELL,
            _ => LLDP,
        }
    }
    fn arp_commands(&self) -> &'static [&'static str] {
        use Family::*;
        match self.known.family {
            Junos => ARP_JUNOS,
            // Onyx takes the same option.
            CiscoNxOs | Onyx => ARP_NXOS,
            PanOs => ARP_PANOS,
            ArubaOsCx => ARP_ARUBACX,
            CiscoAsa | Vyatta => ARP_ASA,
            Gaia => ARP_GAIA,
            Comware | HuaweiVrp => ARP_DISPLAY,
            RouterOs => ARP_ROUTEROS,
            Cumulus => ARP_LINUX,
            Sonic => ARP_SONIC,
            // A UniFi switch routes nothing; the addresses it saw each MAC
            // use come with its MAC table.
            AireOs | ArubaController | Unifi | FortiOs => &[],
            _ => ARP,
        }
    }
    fn mac_table_readings(&self) -> &'static [Reading<MacEntry>] {
        use Family::*;
        match (self.known.family, self.dell) {
            (Junos, _) => MAC_JUNOS,
            (ArubaOsCx, _) => MAC_ARUBACX,
            (Comware | HuaweiVrp, _) => MAC_COMWARE,
            (RouterOs, _) => MAC_ROUTEROS,
            (Cumulus, _) => MAC_CUMULUS,
            (Sonic, _) => MAC_SONIC,
            (Onyx, _) => MAC_ONYX,
            (PanOs | CiscoAsa | Gaia | Vyatta | AireOs | ArubaController | Unifi | FortiOs, _) => {
                NO_MACS
            }
            (_, Some(DellOs::Os9)) => MAC_DELL_OS9,
            (_, Some(_)) => MAC_DELL,
            _ => MAC,
        }
    }
    fn port_channel_readings(&self) -> &'static [Reading<PortChannel>] {
        use Family::*;
        match self.known.family {
            Junos => PORT_CHANNELS_JUNOS,
            AristaEos => PORT_CHANNELS_ARISTA,
            CiscoNxOs => PORT_CHANNELS_NXOS,
            Comware => PORT_CHANNELS_COMWARE,
            HuaweiVrp => PORT_CHANNELS_HUAWEI,
            Cumulus => PORT_CHANNELS_CUMULUS,
            Sonic => PORT_CHANNELS_SONIC,
            Onyx => PORT_CHANNELS_ONYX,
            // AOS-CX's LAGs are in `show interface`.
            ArubaOsCx => PORT_CHANNELS_ARUBACX,
            PanOs | CiscoAsa | Gaia | RouterOs | Vyatta | AireOs | ArubaController | Unifi
            | FortiOs => NO_PORT_CHANNELS,
            _ if self.aruba_switch => PORT_CHANNELS_ARUBA,
            _ if self.dell.is_some() => PORT_CHANNELS_DELL,
            _ => PORT_CHANNELS,
        }
    }
    fn policy_route_readings(&self) -> &'static [Reading<crate::policyroutes::PolicyRoute>] {
        match self.known.family {
            Family::CiscoIos | Family::CiscoNxOs | Family::Generic => POLICY_IOS,
            Family::FortiOs => POLICY_FORTIOS,
            _ => NO_POLICY,
        }
    }
    fn ap_readings(&self) -> &'static [Reading<Neighbor>] {
        match self.known.family {
            Family::AireOs => APS_CISCO,
            Family::CiscoIos if self.wlc_9800 => APS_CISCO,
            Family::ArubaController => APS_ARUBA,
            _ => NO_NEIGHBOURS,
        }
    }
    fn identity_commands(&self) -> &'static [&'static str] {
        use Family::*;
        match self.known.family {
            Junos => &["show chassis hardware"],
            // Captured from a CX 6200F — the model and serial are
            // here and not in `show version`.
            ArubaOsCx => &["show system"],
            // Its `show version` is an image stamp; a switch in a stack
            // names its model there, and any switch here.
            ArubaOsSwitch => &["show modules"],
            Gaia => &["show asset all"],
            Comware => &["display device manuinfo"],
            HuaweiVrp => &["display esn"],
            RouterOs => &["/system routerboard print"],
            AireOs | ArubaController => &["show inventory"],
            // Cumulus 5 keeps the model and serial in the platform
            // and the release in the version; Cumulus 4 refuses both, at the
            // cost of two lines.
            Cumulus => &["nv show platform", "nv show system version"],
            // The serial is in what the switch reports to its controller.
            Unifi => &[crate::unifi::DUMP],
            Onyx => &["show inventory"],
            _ => self.imitator.map_or(&[], Imitator::identity_commands),
        }
    }
    fn identity(&self, version: &str, extra: &[String]) -> Identity {
        use Family::*;
        let first = extra.first().map(String::as_str).unwrap_or("");
        match self.known.family {
            Junos => Identity {
                model: crate::junos::model_of(version),
                serials: crate::junos::serials_of(first),
                ..Identity::default()
            },
            ArubaOsCx => Identity {
                model: crate::arubacx::model_of(first),
                serials: crate::arubacx::serials_of(first),
                ..Identity::default()
            },
            ArubaOsSwitch => Identity {
                model: crate::arubasw::model_in_modules(first),
                ..Identity::default()
            },
            AristaEos => Identity {
                model: crate::arista::model_of(version),
                serials: Vec::new(),
                ..Identity::default()
            },
            PanOs => Identity {
                model: crate::panos::model_of(version),
                serials: crate::panos::serials_of(version),
                ..Identity::default()
            },
            CiscoAsa => Identity {
                model: crate::asa::model_of(version),
                serials: Vec::new(),
                hostname: crate::asa::threat_defense_name(version),
                ..Identity::default()
            },
            Gaia => Identity {
                model: crate::gaia::model_of(first),
                serials: crate::gaia::serials_of(first),
                ..Identity::default()
            },
            Comware => Identity {
                model: crate::comware::model_of(version),
                serials: crate::comware::serials_of(first),
                ..Identity::default()
            },
            HuaweiVrp => Identity {
                model: crate::huawei::model_of(version),
                serials: crate::huawei::serials_of(first),
                ..Identity::default()
            },
            RouterOs => Identity {
                model: crate::routeros::model_of(first, version),
                serials: crate::routeros::serials_of(first),
                // An access point's order code says so (`RBcAPGi-…`) where
                // its board's name is a word no rule knows.
                class: crate::routeros::order_code_of(first)
                    .map(|code| crate::classify::classify(Some(&code), &[], None))
                    .filter(|c| *c != crate::types::DeviceClass::Unknown),
                ..Identity::default()
            },
            Vyatta => Identity {
                model: crate::vyatta::model_of(version),
                serials: Vec::new(),
                ..Identity::default()
            },
            AireOs => {
                let (model, serials) = crate::wlc::inventory_identity(first);
                Identity {
                    model,
                    serials,
                    ..Identity::default()
                }
            }
            // The inventory names the model in full; the version text
            // shortens it, and is all an access point says.
            ArubaController => Identity {
                model: crate::wlc::aruba_model_in_inventory(first)
                    .or_else(|| crate::wlc::aruba_model_of(version)),
                serials: crate::wlc::aruba_serials_of(first),
                ..Identity::default()
            },
            // The version *is* `net show system` on Cumulus 4;
            // On 5, NVUE's platform and version say it.
            Cumulus => match crate::cumulus::model_of(version) {
                Some(model) => Identity {
                    model: Some(model),
                    serials: crate::cumulus::serials_of(version),
                    ..Identity::default()
                },
                None => {
                    let mut replies = vec![version];
                    replies.extend(extra.iter().map(String::as_str));
                    let id = crate::nvue::identity(&replies);
                    Identity {
                        model: id.model,
                        serials: id.serial.into_iter().collect(),
                        ..Identity::default()
                    }
                }
            },
            Sonic => Identity {
                model: crate::sonic::model_of(version),
                serials: crate::sonic::serials_of(version),
                ..Identity::default()
            },
            // `mca-cli-op info` is the version; `mca-dump` has the serial.
            Unifi => {
                let id = crate::unifi::identity(version, first);
                Identity {
                    model: id.model,
                    serials: id.serial.into_iter().collect(),
                    hostname: id.hostname,
                    software: id.version,
                    ..Identity::default()
                }
            }
            Onyx => {
                let (model, serials) = crate::onyx::inventory_identity(first);
                Identity {
                    model,
                    serials,
                    ..Identity::default()
                }
            }
            _ => self
                .imitator
                .map(|i| i.identity(version, extra))
                .unwrap_or_default(),
        }
    }
    fn interface_readings(&self) -> &'static [Reading<Interface>] {
        self.known.interfaces
    }
    fn paging_off(&self) -> Option<&'static str> {
        self.known.paging_off
    }
    fn verified_against_hardware(&self) -> bool {
        self.known.verified
    }
    fn reads_cisco_details(&self) -> bool {
        use Family::*;
        matches!(
            self.known.family,
            CiscoIos | CiscoNxOs | AristaEos | ArubaOsSwitch | Dell | Generic
        )
    }
    fn own_interface_listings(&self) -> &'static [&'static str] {
        use Family::*;
        match self.known.family {
            // None of these has a `show interface`: a shell runs programs
            // and has no `show`, Comware and VRP say `display`, RouterOS
            // a path, and FortiOS's `show` takes a part of its
            // configuration and nothing else.
            Unifi | Cumulus | Comware | HuaweiVrp | RouterOs | FortiOs => &[],
            _ => crate::devicelinks::INTERFACE_LISTINGS,
        }
    }
    fn default_class(&self) -> Option<crate::types::DeviceClass> {
        use crate::types::DeviceClass;
        match self.known.family {
            // Every one of these is a switch whatever its SKU says.
            Family::Cumulus
            | Family::Sonic
            | Family::ArubaOsCx
            | Family::ArubaOsSwitch
            | Family::Dell
            | Family::Onyx
            | Family::Unifi => Some(DeviceClass::Switch),
            // And this system runs on a wireless controller and nothing
            // else.
            Family::AireOs => Some(DeviceClass::WirelessController),
            // A gateway of the Vyatta line and a RouterOS board route
            // unless the model says it is something else.
            Family::Vyatta | Family::RouterOs => Some(DeviceClass::Router),
            // The same system runs on the access point that conducts an
            // Instant cluster, which says how long the AP has been up.
            Family::ArubaController => Some(if self.instant_ap {
                DeviceClass::AccessPoint
            } else {
                DeviceClass::WirelessController
            }),
            _ => self.said_class,
        }
    }
}

/// What a version text says a device is where neither its family nor its
/// model does. Comware and VRP each run on switches and on routers, and the
/// line that says how long the box has been up says which it is (`HUAWEI
/// S6730-H24X6C Routing Switch uptime is …`, `Huawei AR6280 Router uptime
/// is …`) or names a product line that is one of the two. IOS XR runs on
/// routers.
fn class_said(version: &str) -> Option<crate::types::DeviceClass> {
    use crate::types::DeviceClass;
    if version
        .to_ascii_lowercase()
        .contains("cisco ios xr software")
    {
        return Some(DeviceClass::Router);
    }
    let family = family_of(version);
    if !matches!(family, Family::Comware | Family::HuaweiVrp) {
        return None;
    }
    let product = version
        .lines()
        .find_map(|l| l.trim().split_once(" uptime is ").map(|(head, _)| head))?
        .to_ascii_lowercase();
    let words: Vec<&str> = product.split_whitespace().collect();
    match words.last() {
        Some(&"switch") => return Some(DeviceClass::Switch),
        Some(&"router") => return Some(DeviceClass::Router),
        _ => {}
    }
    let line = |prefixes: &[&str]| {
        words.iter().any(|w| {
            prefixes.iter().any(|p| {
                w.strip_prefix(p)
                    .is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
            })
        })
    };
    if line(&["msr", "ar", "ne", "cx"]) || words.contains(&"atn") {
        Some(DeviceClass::Router)
    } else if family == Family::HuaweiVrp && line(&["s", "ce"]) {
        Some(DeviceClass::Switch)
    } else {
        None
    }
}

/// Verified means every parser this dialect routes to has met a device of
/// this family and the roadmap names it. IOS (the C2960CX, the IOL
/// lab), NX-OS (the fabric) and FortiOS (the bench FortiGate and
/// FortiSwitch) have; the rest were built from guides
/// and say so.
static DIALECTS: &[Known] = &[
    Known {
        family: Family::CiscoNxOs,
        name: "Cisco NX-OS",
        hint: "nx-os",
        verified: true,
        paging_off: Some("terminal length 0"),
        interfaces: INTERFACES_BRIEF,
    },
    Known {
        family: Family::CiscoIos,
        name: "Cisco IOS / IOS-XE",
        hint: "cisco ios",
        verified: true,
        paging_off: Some("terminal length 0"),
        interfaces: INTERFACES_BRIEF,
    },
    Known {
        family: Family::AristaEos,
        name: "Arista EOS",
        hint: "arista",
        verified: false,
        paging_off: Some("terminal length 0"),
        interfaces: INTERFACES_BRIEF,
    },
    Known {
        family: Family::Junos,
        name: "Junos",
        hint: "junos",
        verified: false,
        paging_off: Some("set cli screen-length 0"),
        interfaces: INTERFACES_JUNOS,
    },
    Known {
        family: Family::FortiOs,
        name: "FortiOS",
        hint: "fortios",
        verified: true,
        paging_off: None,
        interfaces: NO_INTERFACES,
    },
    Known {
        family: Family::ArubaOsSwitch,
        name: "ArubaOS-Switch",
        hint: "arubaos-switch",
        verified: true,
        paging_off: Some("no page"),
        interfaces: INTERFACES_BRIEF,
    },
    Known {
        family: Family::ArubaOsCx,
        name: "ArubaOS-CX",
        hint: "arubaos-cx",
        verified: false,
        paging_off: Some("no page"),
        interfaces: INTERFACES_ARUBACX,
    },
    Known {
        family: Family::Dell,
        name: "Dell OS10 / OS9 / OS6",
        hint: "dell",
        verified: false,
        paging_off: Some("terminal length 0"),
        interfaces: INTERFACES_BRIEF,
    },
    // Built from documentation, each says so until it has met a device.
    Known {
        family: Family::PanOs,
        name: "Palo Alto PAN-OS",
        hint: "pan-os",
        verified: false,
        paging_off: Some("set cli pager off"),
        interfaces: INTERFACES_PANOS,
    },
    Known {
        family: Family::CiscoAsa,
        name: "Cisco ASA",
        hint: "cisco asa",
        verified: false,
        paging_off: Some("terminal pager 0"),
        interfaces: INTERFACES_ASA,
    },
    Known {
        family: Family::Gaia,
        name: "Check Point Gaia",
        hint: "gaia",
        verified: false,
        paging_off: Some("set clienv rows 0"),
        interfaces: INTERFACES_GAIA,
    },
    Known {
        family: Family::Comware,
        name: "HPE Comware",
        hint: "comware",
        verified: false,
        paging_off: Some("screen-length disable"),
        interfaces: INTERFACES_COMWARE,
    },
    Known {
        family: Family::HuaweiVrp,
        name: "Huawei VRP",
        hint: "huawei",
        verified: false,
        paging_off: Some("screen-length 0 temporary"),
        interfaces: INTERFACES_HUAWEI,
    },
    Known {
        family: Family::RouterOs,
        name: "MikroTik RouterOS",
        hint: "routeros",
        verified: false,
        paging_off: None,
        interfaces: INTERFACES_ROUTEROS,
    },
    Known {
        family: Family::Vyatta,
        name: "Vyatta (EdgeOS, VyOS)",
        hint: "vyatta",
        verified: false,
        paging_off: Some("terminal length 0"),
        interfaces: INTERFACES_VYATTA,
    },
    Known {
        family: Family::AireOs,
        name: "Cisco AireOS",
        hint: "aireos",
        verified: false,
        paging_off: Some("config paging disable"),
        interfaces: NO_INTERFACES,
    },
    Known {
        family: Family::ArubaController,
        name: "Aruba Mobility / Instant",
        hint: "aruba controller",
        verified: false,
        paging_off: Some("no paging"),
        interfaces: INTERFACES_BRIEF,
    },
    // Linux-shell switches; utilities told not to page.
    Known {
        family: Family::Cumulus,
        name: "NVIDIA Cumulus Linux",
        hint: "cumulus",
        verified: false,
        paging_off: Some("export PAGER=cat VTYSH_PAGER=cat"),
        interfaces: INTERFACES_CUMULUS,
    },
    Known {
        family: Family::Sonic,
        name: "SONiC",
        hint: "sonic",
        verified: false,
        paging_off: Some("export PAGER=cat VTYSH_PAGER=cat"),
        interfaces: INTERFACES_SONIC,
    },
    // Its `terminal length` takes 5 to 999, so 0 is refused.
    Known {
        family: Family::Onyx,
        name: "NVIDIA Onyx",
        hint: "onyx",
        verified: false,
        paging_off: Some("terminal length 999"),
        interfaces: NO_INTERFACES,
    },
    // Read with the commands and the readers the catalog collector reads it
    // with, written against a USW-Lite-8-PoE's replies. Its shell does not
    // page. Its neighbours, MAC table and addresses are asked in
    // `crawl::visit`, by platform, as FortiOS's are.
    Known {
        family: Family::Unifi,
        name: "UniFi switch",
        hint: "unifi",
        verified: true,
        paging_off: None,
        interfaces: NO_INTERFACES,
    },
    Known {
        family: Family::Generic,
        name: "unrecognised (Cisco commands tried)",
        hint: "",
        verified: true,
        paging_off: Some("terminal length 0"),
        interfaces: INTERFACES_BRIEF,
    },
];

/// A version text in lower case, without the line a device names itself
/// on (`SW1 uptime is 8 weeks`): a name can hold any vendor's word, and
/// `SOUTH3C-SW1` is not Comware.
pub(crate) fn without_own_name(version: &str) -> String {
    let names_itself = |line: &str| {
        let mut words = line.split_whitespace();
        words.next().is_some() && words.next() == Some("uptime") && words.next() == Some("is")
    };
    version
        .lines()
        .filter(|l| !names_itself(l))
        .collect::<Vec<_>>()
        .join("\n")
        .to_ascii_lowercase()
}

/// Whether a version text says in as many words that it is IOS or IOS XE,
/// as opposed to holding "cisco" or "ios" somewhere, which IOS XR, a
/// small-business switch and a `BIOS` line all do.
pub fn names_ios(version: &str) -> bool {
    names_ios_in(&without_own_name(version))
}

fn names_ios_in(v: &str) -> bool {
    v.contains("cisco ios software")
        || v.contains("cisco ios xe software")
        || v.contains("cisco ios-xe software")
        || v.contains("cisco internetwork operating system")
}

/// Reads the family off a version banner, the way the parsers already do
/// between them, in one place.
pub fn family_of(version: &str) -> Family {
    let v = without_own_name(version);
    // A UniFi switch's `mca-cli-op info` is a short list of labels with the
    // switch's own name among them, and a name can hold any vendor's word:
    // known by its shape before any word is looked for.
    if crate::unifi::is_switch_info(version) {
        Family::Unifi
    // `Product name: Onyx`, or `MLNX-OS`, whose last letters are another
    // maker's system.
    } else if v.lines().any(|l| {
        l.split_once(':').is_some_and(|(k, name)| {
            k.trim() == "product name"
                && ["onyx", "mlnx-os"]
                    .iter()
                    .any(|n| name.trim().starts_with(n))
        })
    }) {
        Family::Onyx
    // Then: a SONiC on Dell or Mellanox hardware names the
    // hardware maker in its SKU, and must not be taken for that maker's OS.
    } else if v.contains("sonic software version") || v.contains("sonic.") && v.contains("hwsku") {
        Family::Sonic
    // IOS and IOS XE say what they are in as many words, and are believed
    // before another vendor's word is looked for anywhere in the reply.
    } else if names_ios_in(&v) {
        Family::CiscoIos
    } else if v.contains("cumulus linux") {
        Family::Cumulus
    } else if v.contains("nx-os") || v.contains("nexus") {
        Family::CiscoNxOs
    } else if v.contains("arista") || v.contains("veos") {
        Family::AristaEos
    } else if v.contains("junos") || v.contains("juniper") {
        Family::Junos
    } else if crate::fortios::rejected_command(version)
        || v.contains("fortios")
        || v.contains("fortigate")
        || v.contains("fortiswitch")
    {
        Family::FortiOs
    } else if crate::arubasw::is_arubaos_switch(version) {
        Family::ArubaOsSwitch
    } else if v.contains("arubaos-cx") || v.contains("aruba cx") || v.contains("aos-cx") {
        Family::ArubaOsCx
    // `ArubaOS (MODEL: Aruba7005), Version 8.10` / "Aruba Operating
    // System Software" — a controller or an Instant AP, never a switch.
    } else if v.contains("aruba operating system") || v.contains("arubaos (model") {
        Family::ArubaController
    } else if v.contains("dell") || v.contains("os10") || v.contains("powerswitch") {
        Family::Dell
    // Families, each from its own version banner, before the Cisco
    // catch-all because two of them say "Cisco" too.
    // An FTD's own command line reads like an ASA's (`show arp`, `show
    // interface`) and its version says "Threat Defense".
    } else if v.contains("adaptive security appliance") || v.contains("threat defense") {
        Family::CiscoAsa
    } else if v.contains("cisco controller") || v.contains("aireos") {
        Family::AireOs
    } else if v.contains("pan-os")
        || v.contains("palo alto")
        || (v.contains("sw-version:") && v.contains("model:"))
    {
        Family::PanOs
    } else if v.contains("check point") || v.contains("gaia") {
        Family::Gaia
    } else if v.contains("comware") || v.contains("h3c") {
        Family::Comware
    } else if v.contains("huawei") || v.contains("versatile routing platform") {
        Family::HuaweiVrp
    } else if v.contains("routeros") || v.contains("mikrotik") || v.contains("board-name:") {
        Family::RouterOs
    } else if v.contains("vyos")
        || v.contains("vyatta")
        || v.contains("edgeos")
        || v.contains("edgerouter")
        || v.contains("ubiquiti")
    {
        Family::Vyatta
    } else if v.contains("cisco") || v.contains("ios") {
        Family::CiscoIos
    } else {
        Family::Generic
    }
}

/// Which `ssh` command a device of this family runs to reach another
/// device, or `None` when it has no client form Corelens drives
/// and so cannot be a hop origin. Keyed on the family the crawl already
/// identified, because the spelling belongs to the device issuing it.
pub fn hop_dialect_for(family: Family) -> Option<crate::hop::HopDialect> {
    use crate::hop::HopDialect;
    use Family::*;
    match family {
        // Linux shells and hosts: real OpenSSH, with the options that keep
        // the hop off the intermediate's known_hosts.
        Cumulus | Sonic | Vyatta | Gaia => Some(HopDialect::OpenSsh),
        // Cisco's client.
        CiscoIos | CiscoNxOs => Some(HopDialect::CiscoDashL),
        // FortiOS wraps it in `execute`.
        FortiOs => Some(HopDialect::FortiOs),
        // A wireless controller is not a transit device and has no general
        // shell client: reached past, never issued a shell command.
        AireOs | ArubaController => None,
        // Onyx has `slogin` and no `ssh`, which is not driven here.
        Onyx => None,
        // Every other CLI Corelens logs into — Arista, Junos, ArubaOS-CX,
        // ArubaOS-Switch, Dell, Comware, Huawei, RouterOS, PAN-OS, ASA —
        // takes the bare `ssh user@host`, and so does an unrecognised one,
        // which is the safest guess. A device that turns out to spell it
        // differently fails the hop cleanly and the crawl reaches the target
        // directly instead.
        _ => Some(HopDialect::UserAtHost),
    }
}

/// Whose ssh client a device has, from its version banner, for the way it
/// is told another port than 22.
pub fn ssh_client_of(version: &str) -> crate::hop::SshClient {
    use crate::hop::SshClient;
    if names_ios(version) {
        return SshClient::Ios;
    }
    if without_own_name(version).contains("cisco ios xr software") {
        return SshClient::IosXr;
    }
    match family_of(version) {
        Family::AristaEos => SshClient::Eos,
        Family::Junos => SshClient::Junos,
        _ => SshClient::Unread,
    }
}

/// The dialect for a version banner.
pub fn dialect_for(version: &str) -> Box<dyn Dialect> {
    let family = family_of(version);
    let known = DIALECTS
        .iter()
        .find(|d| d.family == family)
        .unwrap_or(&DIALECTS[DIALECTS.len() - 1]);
    Box::new(Chosen {
        known,
        dell: crate::dell::detect(version),
        aruba_switch: crate::arubasw::is_arubaos_switch(version),
        wlc_9800: family == Family::CiscoIos && version.to_ascii_lowercase().contains("c9800"),
        instant_ap: version.to_ascii_lowercase().contains("ap uptime is"),
        imitator: matches!(family, Family::Generic | Family::CiscoIos)
            .then(|| Imitator::of(version).filter(|_| !names_ios(version)))
            .flatten(),
        said_class: class_said(version),
    })
}

/// Every dialect, for a listing.
pub fn all() -> impl Iterator<Item = Box<dyn Dialect>> {
    DIALECTS.iter().map(|known| {
        Box::new(Chosen {
            known,
            dell: (known.family == Family::Dell).then_some(DellOs::Os10),
            aruba_switch: known.family == Family::ArubaOsSwitch,
            wlc_9800: false,
            instant_ap: false,
            imitator: None,
            said_class: None,
        }) as Box<dyn Dialect>
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device prints its own name in its version, on the line that says
    /// how long it has been up, and a name can hold any word: a switch in
    /// building SOUTH, floor 3, closet C is `SOUTH3C-SW1`, and `h3c` is how
    /// Comware was known. The family was taken from a vendor's word found
    /// anywhere, the name included, before the reply's own first line was
    /// believed: such a Cisco switch was asked another vendor's commands,
    /// answered none, and the crawl ended at it with no neighbours.
    #[test]
    fn a_devices_own_name_does_not_decide_what_it_is() {
        for host in [
            "SOUTH3C-SW1",
            "JUNIPER-HALL-SW2",
            "GAIA-CORE",
            "WENDELL-IDF1",
            "ARISTA-ST-SW1",
            "NEXUS-HOUSE-SW3",
            "MIKROTIK-LAB",
            "HUAWEI-ROOM",
        ] {
            let banner = format!(
                "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E4, RELEASE SOFTWARE (fc2)\nROM: Bootstrap program is C2960X boot loader\n\n{host} uptime is 8 weeks, 2 days\nSystem image file is \"flash:/c2960x-universalk9-mz.152-7.E4.bin\"\n"
            );
            assert_eq!(family_of(&banner), Family::CiscoIos, "{host}");
            assert!(
                !dialect_for(&banner).cdp_readings().is_empty(),
                "{host} is still asked for its CDP neighbours"
            );
        }
        // An IOS XE device says so in as many words, and a 9800 is still one.
        assert_eq!(family_of("Cisco IOS XE Software, Version 17.9.4a\nJUNIPER-HALL uptime is 1 day\ncisco C9300-48P"), Family::CiscoIos);
        // What a family is known by on its own first lines still decides it.
        assert_eq!(
            family_of("H3C Comware Software, Version 7.1.070\nH3C S5130 uptime is 2 weeks"),
            Family::Comware
        );
        assert_eq!(family_of("Huawei Versatile Routing Platform Software\nVRP (R) software, Version 8.180\nHUAWEI CE6850 uptime is 3 days"), Family::HuaweiVrp);
        assert_eq!(
            family_of("Cisco Nexus Operating System (NX-OS) Software\nKernel uptime is 5 day(s)"),
            Family::CiscoNxOs
        );
        assert_eq!(
            family_of("Cisco IOS XR Software, Version 7.5.2"),
            Family::CiscoIos
        );
    }

    /// The client a port is typed for is read from what the device says it
    /// is; one whose maker documents no port for it is none of them.
    #[test]
    fn whose_ssh_client_a_device_has_is_read_from_its_version() {
        use crate::hop::SshClient;
        for (version, client) in [
            (
                "Cisco IOS XE Software, Version 17.09.04a\nCisco IOS Software [Cupertino], Catalyst L3 Switch Software",
                SshClient::Ios,
            ),
            (
                "Cisco IOS XR Software, Version 7.5.2\nCopyright (c) 2013-2022 by Cisco Systems, Inc.",
                SshClient::IosXr,
            ),
            (
                "Cisco Nexus Operating System (NX-OS) Software",
                SshClient::Unread,
            ),
            (
                "Arista DCS-7050SX3-48YC8\nSoftware image version: 4.31.2F",
                SshClient::Eos,
            ),
            (
                "Hostname: ACC-J1\nModel: ex3400-24p\nJunos: 21.4R3-S5.4",
                SshClient::Junos,
            ),
            ("something nobody has met", SshClient::Unread),
        ] {
            assert_eq!(ssh_client_of(version), client, "{version}");
        }
    }

    /// `names_ios` is the very test `family_of` believes IOS on before any
    /// other vendor's word: every text it accepts is IOS to `family_of`,
    /// and the catch-all's IOS is one it does not accept.
    #[test]
    fn names_ios_agrees_with_family_of() {
        let named = [
            "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E4, RELEASE SOFTWARE (fc2)\nSOUTH3C-SW1 uptime is 8 weeks",
            "Cisco IOS XE Software, Version 17.9.4a\nJUNIPER-HALL uptime is 1 day\ncisco C9300-48P",
            "Cisco IOS-XE software, Copyright (c) 2005-2023 by cisco Systems, Inc.",
            "Cisco Internetwork Operating System Software\nIOS (tm) C2600 Software",
        ];
        for v in named {
            assert!(names_ios(v), "{v}");
            assert_eq!(family_of(v), Family::CiscoIos, "{v}");
        }
        for v in [
            "Cisco IOS XR Software, Version 7.5.2",
            "Active-image: flash://system/images/image_cbs_ros_3.1.1.7_release_cisco_signed.bin",
            "Fixture Appliance OS 2.4\nBIOS version 1.0.7",
        ] {
            assert!(!names_ios(v), "{v}");
            assert_eq!(
                family_of(v),
                Family::CiscoIos,
                "the crawl's catch-all is unchanged: {v}"
            );
        }
        for v in [
            "Cisco Nexus Operating System (NX-OS) Software",
            "JUNOS 21.4R3",
            "Arista vEOS",
            "Something nobody has met",
        ] {
            assert!(!names_ios(v), "{v}");
        }
    }

    /// EOS's table of bundles has no group number in front of the name,
    /// and was handed to a reader that takes a row only when one stands
    /// there: an Arista switch had no port channels, and what was learned
    /// over an uplink bundle was listed as attached to the switch. The
    /// table is one captured from a switch.
    #[test]
    fn an_arista_switchs_port_channels_are_read() {
        let table = include_str!("../../../resources/templates/tests/arista_eos/show_port-channel_summary/arista_eos_show_port-channel_summary.raw");
        let arista = dialect_for("Arista DCS-7050SX3-48YC8");
        let found = (arista.port_channel_readings()[0].parse)(table);
        let of = |name: &str| {
            found
                .iter()
                .find(|p| p.name == name)
                .unwrap_or_else(|| panic!("{name} is a bundle: {found:?}"))
        };
        assert_eq!(of("Po116").members, vec!["Et16", "Et17"]);
        assert_eq!(of("Po116").protocol, "LACP");
        assert_eq!(
            of("Po125").members,
            vec!["Et25", "Et26", "Et27", "Et28", "Et29"],
            "the fifth is on a line of its own"
        );
        assert_eq!(of("Po105").members, vec!["Et5"]);
        assert!(
            found.iter().all(|p| p.name.starts_with("Po")),
            "the key to the flags is not a bundle: {found:?}"
        );
    }

    #[test]
    fn a_banner_picks_one_family_and_the_generic_one_catches_the_rest() {
        assert_eq!(
            family_of("Cisco Nexus Operating System (NX-OS) Software"),
            Family::CiscoNxOs
        );
        assert_eq!(
            family_of("Cisco IOS Software, C2960X Software"),
            Family::CiscoIos
        );
        assert_eq!(family_of("Arista vEOS"), Family::AristaEos);
        assert_eq!(family_of("JUNOS 21.4R3"), Family::Junos);
        assert_eq!(family_of("Something nobody has met"), Family::Generic);
        // An FTD's `show version`, as Cisco documents it (not a capture).
        assert_eq!(family_of("-------------------[ FTD-1 ]--------------------\nModel                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)"), Family::CiscoAsa);
        assert_eq!(dialect_for("JUNOS 21.4R3").name(), "Junos");
        assert_eq!(
            dialect_for("???").name(),
            "unrecognised (Cisco commands tried)"
        );
    }

    /// The whole point: for a real banner, what the dialect hands back is
    /// exactly what the crawler used to work out from that banner, table by
    /// table, so nothing a device answers changes. FortiOS reads no routes
    /// on purpose and the assertion is equality, not non-emptiness.
    #[test]
    fn a_banner_answers_the_same_commands_it_always_did() {
        let banners = [
            "Cisco Nexus Operating System (NX-OS) Software, nxos.9.3.3.bin",
            "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E4",
            "Cisco IOS XE Software, Version 16.12.05",
            "Arista vEOS, Software image version: 4.28.0F",
            "JUNOS 21.4R3-S1.5",
            "Version: FortiGate-60F v7.6.7,build3510,250101 (GA)",
            "Dell EMC Networking OS10 Enterprise, Version 10.5.4",
            "Something nobody has met",
        ];
        for banner in banners {
            let d = dialect_for(banner);
            assert_eq!(
                d.route_commands(),
                crate::routes::commands_for(banner),
                "routes for {banner}"
            );
            assert_eq!(
                d.stack_commands(),
                crate::stacking::commands_for(banner),
                "stack for {banner}"
            );
            assert_eq!(
                d.default_route_commands(),
                crate::defaultroute::commands_for(banner),
                "default route for {banner}"
            );
            assert_eq!(
                d.vrf(),
                crate::vrftables::dialect_for(banner),
                "vrf for {banner}"
            );
            assert_eq!(
                d.overlay(),
                crate::overlay::dialect_for(banner),
                "overlay for {banner}"
            );
        }
    }

    fn commands<T>(readings: &[Reading<T>]) -> Vec<&'static str> {
        readings.iter().map(|r| r.command).collect()
    }

    /// FortiOS is known from one refusal, and has none of another
    /// platform's tables: its neighbours, addresses, ARP and MAC tables are
    /// read with its own commands by the crawl's FortiOS arm, so the lists
    /// every other family is walked through are empty for it. Nothing
    /// reads its stack command's answer, so the crawl does not send it.
    #[test]
    fn fortios_is_asked_none_of_another_platforms_tables() {
        for refusal in [
            "command parse error before 'version'\nCommand fail. Return code -61",
            "Unknown action 0",
        ] {
            let d = dialect_for(refusal);
            assert_eq!(d.family(), Family::FortiOs, "{refusal}");
            assert!(d.cdp_readings().is_empty(), "cdp");
            assert!(d.lldp_readings().is_empty(), "lldp");
            assert!(d.arp_commands().is_empty(), "arp");
            assert!(d.mac_table_readings().is_empty(), "mac table");
            assert!(d.port_channel_readings().is_empty(), "port channels");
            assert!(d.interface_readings().is_empty(), "interfaces");
            assert!(d.stack_commands().is_empty(), "stack");
            // Its own way out is still asked.
            assert_eq!(
                d.default_route_commands(),
                [
                    "get router info routing-table details 0.0.0.0",
                    "get router info routing-table all"
                ]
            );
        }
    }

    /// The same bar for the identity half: for every banner, the
    /// sequence the dialect hands back is the one `crawl::visit` used to
    /// build inline from `dell::detect` and `arubasw::is_arubaos_switch`,
    /// and each command is read by the parser that always read it.
    #[test]
    fn a_banner_is_asked_for_its_tables_the_way_it_always_was() {
        let banners = [
            "Cisco Nexus Operating System (NX-OS) Software, nxos.9.3.3.bin",
            "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E4",
            "Arista vEOS, Software image version: 4.28.0F",
            "JUNOS 21.4R3-S1.5",
            "Version: FortiGate-60F v7.6.7,build3510,250101 (GA)",
            "Image stamp: /ws/swbuildm/rel_x/code/build/ Boot ROM Version: WC.16.01.0006",
            "Dell EMC Networking OS10 Enterprise, Version 10.5.4",
            "Dell EMC Networking OS9, Real Time Operating System Software",
            "Force10 Networks Real Time Operating System Software",
            "Dell EMC Networking N3048EP-ON",
            "Something nobody has met",
        ];
        for banner in banners {
            let d = dialect_for(banner);
            if !matches!(
                d.family(),
                Family::CiscoIos
                    | Family::CiscoNxOs
                    | Family::ArubaOsSwitch
                    | Family::Dell
                    | Family::Generic
            ) {
                // Their own sequences, asserted below.
                continue;
            }
            let dell = crate::dell::detect(banner);
            let aruba = crate::arubasw::is_arubaos_switch(banner);
            assert_eq!(
                commands(d.cdp_readings()),
                ["show cdp neighbors detail", "show cdp neighbors"],
                "cdp for {banner}"
            );
            let mut lldp = vec!["show lldp neighbors detail", "show lldp info remote-device"];
            if dell.is_some() {
                lldp.push("show lldp neighbors");
            }
            assert_eq!(commands(d.lldp_readings()), lldp, "lldp for {banner}");
            if d.family() == Family::CiscoNxOs {
                assert_eq!(
                    d.arp_commands(),
                    ["show ip arp vrf all", "show ip arp"],
                    "arp for {banner}"
                );
            } else {
                assert_eq!(
                    d.arp_commands(),
                    ["show ip arp", "show arp"],
                    "arp for {banner}"
                );
            }
            let mut mac = vec!["show mac address-table", "show mac-address"];
            match dell {
                Some(DellOs::Os9) => mac.push("show mac-address-table"),
                Some(_) => mac.push("show mac address-table"),
                None => {}
            }
            assert_eq!(
                commands(d.mac_table_readings()),
                mac,
                "mac table for {banner}"
            );
            let mut bundles = vec!["show etherchannel summary"];
            if d.family() == Family::CiscoNxOs {
                // Its own spelling, and no other.
                bundles = vec!["show port-channel summary"];
            } else if aruba {
                bundles.push("show trunks");
            } else if dell.is_some() {
                bundles.push("show port-channel summary");
            }
            assert_eq!(
                commands(d.port_channel_readings()),
                bundles,
                "port channels for {banner}"
            );
        }
        // A Junos is asked its own questions and no Cisco ones.
        let j = dialect_for("JUNOS 21.4R3-S1.5");
        assert!(j.cdp_readings().is_empty(), "Junos has no CDP");
        assert_eq!(commands(j.lldp_readings()), ["show lldp neighbors"]);
        assert_eq!(j.arp_commands(), ["show arp no-resolve"]);
        assert_eq!(
            commands(j.mac_table_readings()),
            ["show ethernet-switching table"]
        );
        assert_eq!(
            commands(j.port_channel_readings()),
            ["show lacp interfaces"]
        );
        assert_eq!(commands(j.interface_readings()), ["show interfaces terse"]);
        assert_eq!(j.paging_off(), Some("set cli screen-length 0"));
        assert_eq!(j.identity_commands(), ["show chassis hardware"]);
        // The same, per family.
        let a = dialect_for("Arista DCS-7050SX3-48YC8");
        assert!(a.cdp_readings().is_empty());
        assert_eq!(commands(a.lldp_readings()), ["show lldp neighbors detail"]);
        assert_eq!(
            commands(a.port_channel_readings()),
            ["show port-channel summary"]
        );
        assert_eq!(
            a.identity("Arista DCS-7050SX3-48YC8\n", &[])
                .model
                .as_deref(),
            Some("DCS-7050SX3-48YC8")
        );
        let pa = dialect_for("model: PA-220\nsw-version: 10.1.6");
        assert_eq!(commands(pa.lldp_readings()), ["show lldp neighbors all"]);
        assert_eq!(pa.arp_commands(), ["show arp all"]);
        assert!(
            pa.mac_table_readings().is_empty()
                && pa.cdp_readings().is_empty()
                && pa.port_channel_readings().is_empty()
        );
        assert_eq!(commands(pa.interface_readings()), ["show interface all"]);
        assert_eq!(pa.route_commands(), ["show routing route"]);
        let asa = dialect_for("Cisco Adaptive Security Appliance Software Version 9.16(4)");
        assert!(asa.lldp_readings().is_empty() && asa.cdp_readings().is_empty());
        assert_eq!(asa.arp_commands(), ["show arp"]);
        assert_eq!(
            commands(asa.interface_readings()),
            ["show interface ip brief"]
        );
        assert_eq!(asa.route_commands(), ["show route"]);
        assert_eq!(asa.default_route_commands(), ["show route"]);
        assert!(asa.stack_commands().is_empty());
        // Each asked only its own questions.
        let g = dialect_for("Product version Check Point Gaia R81.10");
        assert_eq!(
            (
                commands(g.interface_readings()),
                g.arp_commands(),
                g.identity_commands(),
                g.route_commands()
            ),
            (
                vec!["show interfaces all"],
                &["show arp dynamic all"][..],
                &["show asset all"][..],
                &["show route"][..]
            )
        );
        assert!(
            g.lldp_readings().is_empty()
                && g.cdp_readings().is_empty()
                && g.mac_table_readings().is_empty()
        );
        let c = dialect_for("HPE Comware Software, Version 7.1.070");
        assert_eq!(
            (
                commands(c.lldp_readings()),
                commands(c.mac_table_readings()),
                commands(c.port_channel_readings()),
                c.route_commands(),
                c.paging_off()
            ),
            (
                vec!["display lldp neighbor-information list"],
                vec!["display mac-address"],
                vec!["display link-aggregation verbose"],
                &["display ip routing-table"][..],
                Some("screen-length disable")
            )
        );
        let h = dialect_for("Huawei Versatile Routing Platform Software");
        assert_eq!(
            (
                commands(h.lldp_readings()),
                commands(h.port_channel_readings()),
                h.identity_commands(),
                h.paging_off()
            ),
            (
                vec!["display lldp neighbor brief"],
                vec!["display eth-trunk"],
                &["display esn"][..],
                Some("screen-length 0 temporary")
            )
        );
        let m = dialect_for("  board-name: RB5009UG+S+\n  platform: MikroTik");
        assert_eq!(
            (
                commands(m.lldp_readings()),
                m.arp_commands(),
                commands(m.mac_table_readings()),
                commands(m.interface_readings()),
                m.route_commands(),
                m.paging_off()
            ),
            (
                vec!["/ip neighbor print detail without-paging"],
                &["/ip arp print without-paging"][..],
                vec!["/interface bridge host print without-paging"],
                vec!["/ip address print without-paging"],
                &["/ip route print without-paging"][..],
                None
            )
        );
        let v =
            dialect_for("Version:      v2.0.9\nCopyright:    2012-2023 Ubiquiti Networks, Inc.");
        assert_eq!(
            (
                commands(v.lldp_readings()),
                v.arp_commands(),
                commands(v.interface_readings()),
                v.route_commands()
            ),
            (
                vec!["show lldp neighbors detail"],
                &["show arp"][..],
                vec!["show interfaces"],
                &["show ip route", "show ipv6 route"][..]
            )
        );
        assert!(v.stack_commands().is_empty() && v.mac_table_readings().is_empty());
        let w = dialect_for("Product Name..... Cisco Controller");
        assert_eq!(
            (
                commands(w.ap_readings()),
                w.identity_commands(),
                w.paging_off()
            ),
            (
                vec!["show ap summary"],
                &["show inventory"][..],
                Some("config paging disable")
            )
        );
        assert!(
            w.route_commands().is_empty()
                && w.lldp_readings().is_empty()
                && w.arp_commands().is_empty()
        );
        // The Cisco-shaped details are read only where they are answered.
        assert!(dialect_for("Cisco IOS Software").reads_cisco_details());
        assert!(dialect_for("Dell EMC Networking OS10").reads_cisco_details());
        for banner in [
            "JUNOS 21.4R3",
            "model: PA-220\nsw-version: 10.1",
            "HPE Comware Software",
            "platform: MikroTik",
            "Cumulus Linux 4.4.0",
            "SONiC Software Version: SONiC.4\nHwSKU: x",
            "Version: FortiGate-60F v7.6.7",
            "Product Name..... Cisco Controller",
        ] {
            assert!(!dialect_for(banner).reads_cisco_details(), "{banner}");
        }
        let nine = dialect_for(
            "Cisco IOS XE Software, Version 17.9.4a\ncisco C9800-40-K9 (1RU) processor",
        );
        assert_eq!(
            (nine.family(), commands(nine.ap_readings())),
            (Family::CiscoIos, vec!["show ap summary"])
        );
        assert!(
            dialect_for("Cisco IOS XE Software, Version 17.9.4a\ncisco C9300-48P")
                .ap_readings()
                .is_empty(),
            "only a 9800 has an AP table"
        );
        let ar = dialect_for("ArubaOS (MODEL: Aruba7005), Version 8.10.0.9");
        assert_eq!(
            (commands(ar.ap_readings()), ar.paging_off()),
            (vec!["show ap database", "show aps"], Some("no paging"))
        );
        // The predicates are exercised, not just agreed with.
        assert!(crate::arubasw::is_arubaos_switch(banners[5]));
        assert_eq!(crate::dell::detect(banners[7]), Some(DellOs::Os9));
        assert_eq!(crate::dell::detect(banners[8]), Some(DellOs::Os9));
        assert_eq!(crate::dell::detect(banners[9]), Some(DellOs::NSeries));
        assert_eq!(
            family_of(banners[8]),
            Family::Generic,
            "the seam the module doc names"
        );
    }

    /// Each command is read by the parser that read it before: the Cisco
    /// spelling by the Cisco parser, the Aruba by Aruba's, Dell's by Dell's.
    #[test]
    fn each_reading_keeps_its_parser() {
        let d = dialect_for("Dell EMC Networking OS10 Enterprise, Version 10.5.4");
        let parsers: Vec<usize> = d
            .mac_table_readings()
            .iter()
            .map(|r| r.parse as *const () as usize)
            .collect();
        assert_eq!(
            parsers,
            [
                crate::mac_table::parse_mac_table as *const () as usize,
                crate::arubasw::parse_mac_address_table as *const () as usize,
                crate::dell::parse_mac_address_table as *const () as usize
            ]
        );
        let lldp: Vec<usize> = d
            .lldp_readings()
            .iter()
            .map(|r| r.parse as *const () as usize)
            .collect();
        assert_eq!(
            lldp[2],
            crate::dell::parse_lldp_neighbors as *const () as usize
        );
        let cdp: Vec<usize> = d
            .cdp_readings()
            .iter()
            .map(|r| r.parse as *const () as usize)
            .collect();
        assert_eq!(
            cdp,
            [
                crate::cdp::parse_cdp_detail as *const () as usize,
                crate::arubasw::parse_cdp_neighbors as *const () as usize
            ]
        );
        let a = dialect_for("Image stamp: x Boot ROM Version: y");
        assert_eq!(
            a.port_channel_readings()[1].parse as usize,
            crate::arubasw::parse_trunks as *const () as usize
        );
    }

    const UNIFI_INFO: &str = "\nModel:       USW-Lite-8-PoE\nVersion:     7.6.11.17272\nMAC Address: 02:5e:00:00:10:a8\nIP Address:  192.0.2.12\nHostname:    LAB-CISCO-CLOSET\nUptime:      1817665 seconds\nNTP:         Synchronized\n\nStatus:      Connected (http://unifi.example.net:8080/inform)\n";

    /// A UniFi switch is known by what `mca-cli-op info` prints, whatever
    /// word its own name holds, and is asked nothing it has no program
    /// for: no Cisco table, no route, no stack.
    #[test]
    fn a_unifi_switch_is_a_family_of_its_own_and_is_asked_no_network_command() {
        assert_eq!(family_of(UNIFI_INFO), Family::Unifi);
        assert!(identifies(UNIFI_INFO));
        assert!(
            !identifies("-sh: show: not found"),
            "a shell's refusal is not an identity"
        );
        let d = dialect_for(UNIFI_INFO);
        assert_eq!(d.name(), "UniFi switch");
        assert_eq!(d.identity_commands(), ["mca-dump"]);
        assert_eq!(d.paging_off(), None);
        assert_eq!(d.default_class(), Some(crate::types::DeviceClass::Switch));
        assert!(!d.reads_cisco_details());
        let mut sent: Vec<&str> = Vec::new();
        sent.extend(d.cdp_readings().iter().map(|r| r.command));
        sent.extend(d.lldp_readings().iter().map(|r| r.command));
        sent.extend(d.ap_readings().iter().map(|r| r.command));
        sent.extend(d.mac_table_readings().iter().map(|r| r.command));
        sent.extend(d.port_channel_readings().iter().map(|r| r.command));
        sent.extend(d.interface_readings().iter().map(|r| r.command));
        sent.extend(d.policy_route_readings().iter().map(|r| r.command));
        sent.extend(d.arp_commands());
        sent.extend(d.route_commands());
        sent.extend(d.stack_commands());
        sent.extend(d.default_route_commands());
        assert!(sent.is_empty(), "{sent:?}");
        let id = d.identity(UNIFI_INFO, &[r#"{"serial": "025E000010A8"}"#.to_string()]);
        assert_eq!(
            id,
            Identity {
                model: Some("USW-Lite-8-PoE".into()),
                serials: vec!["025E000010A8".into()],
                hostname: Some("LAB-CISCO-CLOSET".into()),
                software: Some("7.6.11.17272".into()),
                class: None,
            }
        );
    }

    /// Comware and VRP run on switches and routers alike, and the line that
    /// says how long the box has been up says which this is; IOS XR runs on
    /// routers. A VRP firewall is left to its model.
    #[test]
    fn a_system_that_runs_on_two_kinds_of_box_says_which_this_is() {
        use crate::types::DeviceClass::{Router, Switch};
        let huawei =
            "Huawei Versatile Routing Platform Software\nVRP (R) software, Version 5.170\n";
        let comware = "HPE Comware Software, Version 7.1.064, Release 0427\n";
        for (text, kind) in [
            (
                format!("{huawei}HUAWEI S6730-H24X6C Routing Switch uptime is 3 days"),
                Some(Switch),
            ),
            (
                format!("{huawei}HUAWEI CE6850-48S4Q-EI uptime is 3 days"),
                Some(Switch),
            ),
            (
                format!("{huawei}Huawei AR6280 Router uptime is 60 weeks"),
                Some(Router),
            ),
            (
                format!("{huawei}HUAWEI NE40E-X2-M8A uptime is 161 days"),
                Some(Router),
            ),
            (
                format!("{huawei}HUAWEI ATN 910C-B uptime is 358 days"),
                Some(Router),
            ),
            (format!("{huawei}HUAWEI USG6555E uptime is 3 days"), None),
            (
                format!("{comware}HPE MSR3012 Router uptime is 2 weeks"),
                Some(Router),
            ),
            (
                format!("{comware}HPE 5130 48G 4SFP+ EI Switch uptime is 2 weeks"),
                Some(Switch),
            ),
            (
                "Cisco IOS XR Software, Version 7.9.2\ncisco NCS-5500 () processor".into(),
                Some(Router),
            ),
        ] {
            assert_eq!(dialect_for(&text).default_class(), kind, "{text}");
        }
    }

    /// NVIDIA Onyx, and the name it had before, whose last letters are
    /// NX-OS's: read with its own commands, and told 999 lines, since it
    /// refuses 0.
    #[test]
    fn an_onyx_switch_is_asked_in_its_own_words() {
        for name in ["Onyx", "MLNX-OS"] {
            let d = dialect_for(&format!(
                "Product name:      {name}\nProduct release:   3.10.4504\nBuild ID:          #1-dev\n"
            ));
            assert_eq!(d.family(), Family::Onyx, "{name}");
            assert_eq!(d.paging_off(), Some("terminal length 999"));
            assert_eq!(d.lldp_readings()[0].command, "show lldp remote");
            assert_eq!(d.default_class(), Some(crate::types::DeviceClass::Switch));
            assert!(d.route_commands().is_empty() && !d.reads_cisco_details());
            assert!(!d.verified_against_hardware());
        }
        let bundles = (dialect_for("Product name:      Onyx").port_channel_readings()[0].parse)(
            "Group Port-      Type       Member Ports\nChannel\n----\n1 Po1(U)         LACP       Eth1/21(P) Eth1/22(P)\n",
        );
        assert_eq!(bundles.len(), 1, "{bundles:?}");
        assert_eq!(bundles[0].members, ["Eth1/21", "Eth1/22"]);
    }

    /// The version spellings are asked in order until one answers, and a
    /// Unix shell that has no `show` is asked only the spellings a shell
    /// runs, its own kind's first. When every spelling was refused there is
    /// no banner: a refusal is not what the device is.
    #[test]
    fn a_shell_is_asked_only_what_a_shell_runs_and_a_refusal_is_no_banner() {
        fn ask(answer: impl Fn(&str) -> &'static str) -> (Vec<&'static str>, VersionProbe) {
            let mut probe = VersionProbe::new();
            while let Some(command) = probe.next_command() {
                probe.answered(answer(command).to_string());
            }
            (probe.asked().to_vec(), probe)
        }

        // BusyBox: its own program next.
        let (asked, probe) = ask(|c| match c {
            "mca-cli-op info" => UNIFI_INFO,
            _ => "-sh: show: not found",
        });
        assert_eq!(asked, ["show version", "mca-cli-op info"]);
        assert_eq!(probe.command(), Some("mca-cli-op info"));
        assert_eq!(family_of(probe.banner()), Family::Unifi);

        // bash: Cumulus's two, then the last program there is.
        let (asked, probe) = ask(|c| match c {
            "nv show system" => "product-name  Cumulus Linux",
            _ => "-bash: show: command not found",
        });
        assert_eq!(asked, ["show version", "net show system", "nv show system"]);
        assert_eq!(family_of(probe.banner()), Family::Cumulus);
        let (asked, probe) = ask(|_| "-bash: show: command not found");
        assert_eq!(
            asked,
            [
                "show version",
                "net show system",
                "nv show system",
                "mca-cli-op info"
            ]
        );
        assert_eq!(probe.banner(), "");
        assert_eq!(probe.command(), None);

        // A network operating system that refuses is asked every spelling,
        // in order, as before.
        let (asked, probe) = ask(|_| "% Invalid input detected at '^' marker.");
        assert_eq!(asked, VERSION_COMMANDS);
        assert_eq!(probe.into_banner(), "", "its refusal is not its banner");
        let (asked, probe) = ask(|c| match c {
            "display version" => "HPE Comware Software, Version 7.1.070",
            _ => "% Unrecognized command found at '^' position.",
        });
        assert_eq!(asked, ["show version", "display version"]);
        assert_eq!(probe.command(), Some("display version"));

        // FortiOS is known from its refusal, at the first spelling; and
        // that refusal says which family and nothing about the box.
        let (asked, probe) = ask(|_| "Unknown action 0");
        assert_eq!(asked, ["show version"]);
        assert_eq!(family_of(probe.banner()), Family::FortiOs);
        assert_eq!(describes(probe.banner()), "");
        assert_eq!(
            describes("Cisco IOS Software, Version 15.2"),
            "Cisco IOS Software, Version 15.2"
        );

        // A device that says nothing at all is asked every spelling too.
        let (asked, probe) = ask(|_| "");
        assert_eq!(asked, VERSION_COMMANDS);
        assert_eq!(probe.banner(), "");
    }

    /// Held in one place: the dialects that have not met a
    /// device are these, by name, and a new one has to be added here on
    /// purpose rather than claimed by omission.
    #[test]
    fn the_unverified_dialects_are_named() {
        let unverified: Vec<&str> = all()
            .filter(|d| !d.verified_against_hardware())
            .map(|d| d.name())
            .collect();
        assert_eq!(
            unverified,
            [
                "Arista EOS",
                "Junos",
                "ArubaOS-CX",
                "Dell OS10 / OS9 / OS6",
                // From documentation, every one of them.
                "Palo Alto PAN-OS",
                "Cisco ASA",
                "Check Point Gaia",
                "HPE Comware",
                "Huawei VRP",
                "MikroTik RouterOS",
                "Vyatta (EdgeOS, VyOS)",
                "Cisco AireOS",
                "Aruba Mobility / Instant",
                "NVIDIA Cumulus Linux",
                "SONiC",
                "NVIDIA Onyx",
            ]
        );
    }

    /// Each new family off the banner its own version command
    /// prints — reconstructed from the vendors' documentation — and
    /// the two that say "Cisco" are told apart from IOS.
    #[test]
    fn the_documentation_built_families_are_read_off_their_banners() {
        let cases = [
            ("Cisco Adaptive Security Appliance Software Version 9.16(4)\nHardware:   ASA5516", Family::CiscoAsa),
            ("Product Name..................................... Cisco Controller\nProduct Version.................................. 8.10.185.0", Family::AireOs),
            ("hostname: fw-1\nmodel: PA-220\nsw-version: 10.1.6", Family::PanOs),
            ("Product version Check Point Gaia R81.10\nOS build 335", Family::Gaia),
            ("HPE Comware Software, Version 7.1.070, Release 6710", Family::Comware),
            ("Huawei Versatile Routing Platform Software\nVRP (R) software, Version 8.180", Family::HuaweiVrp),
            ("  uptime: 1w2d\n  version: 7.14.3 (stable)\n  board-name: RB5009UG+S+\n  platform: MikroTik", Family::RouterOs),
            ("Version:      v2.0.9-hotfix.7\nCopyright:    2012-2023 Ubiquiti Networks, Inc.\nHW model:     EdgeRouter X 5-Port", Family::Vyatta),
            ("Version:          VyOS 1.4.0", Family::Vyatta),
            ("Aruba Operating System Software.\nArubaOS (MODEL: Aruba7005), Version 8.10.0.9", Family::ArubaController),
            ("Cisco IOS XE Software, Version 17.9.4a", Family::CiscoIos),
        ];
        for (banner, family) in cases {
            assert_eq!(family_of(banner), family, "{banner}");
        }
        // What each is told once known, and that the two already tried at
        // login are never sent twice.
        assert_eq!(
            dialect_for("HPE Comware Software").paging_off(),
            Some("screen-length disable")
        );
        assert_eq!(
            dialect_for("Cisco IOS Software").paging_off(),
            Some("terminal length 0")
        );
        assert_eq!(dialect_for("platform: MikroTik").paging_off(), None);
        assert!(dialect_for("Cisco IOS Software")
            .interface_readings()
            .iter()
            .any(|r| r.command == "show ip interface brief"));
        assert!(
            dialect_for("Product Name..... Cisco Controller")
                .interface_readings()
                .is_empty(),
            "nothing is asked until a parser exists"
        );
        // The version spellings, and what counts as an answer.
        assert_eq!(VERSION_COMMANDS[0], "show version");
        assert!(identifies("Cisco IOS Software, Version 15.2"));
        assert!(
            !identifies("% Invalid input detected at '^' marker."),
            "a Cisco refusal is not an identity"
        );
        assert!(
            identifies("Unknown action 0"),
            "FortiOS is known from its refusal alone"
        );
        assert!(!identifies("   "));
    }
}
