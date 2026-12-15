//! One device asked who is on its ports, and nobody gone to.
//!
//! A crawl asks a device for its neighbours and then visits them. This asks
//! and stops: the CDP and LLDP tables of the one address somebody chose,
//! handed back as they were read. It exists so a diagram somebody drew can
//! be checked against the devices on it — which port each drawn link is
//! really on, and which drawn links no device reports — without one new
//! address being contacted. What is done with the answer is the caller's;
//! nothing here follows a neighbour.
//!
//! With them, where the family prints one, its own port table — for what
//! each port is made of (copper, an SFP, a QSFP), which is how a drawn link
//! is told from another of a different kind.
//!
//! **What is asked is a list, and the list is checked.** After the version,
//! [`questions`] is every command that may be sent, and its test fails if
//! any is not a neighbour table or the port table, or is anything but a
//! read. No ARP, MAC or route table is asked for.
//!
//! No reader here is new: the dialect's own CDP and LLDP spellings, merged
//! the way a crawl merges them, each as verified as its dialect says.
//!
//! A UniFi switch is asked its own three questions instead, as a crawl
//! asks them: its neighbours are in two replies read together, and its
//! shell has none of the other commands. And no family is asked for an
//! interface listing its command line does not have.
use crate::dialect::{dialect_for, Dialect, Family};
use crate::ssh::Device;
use crate::types::Neighbor;

/// What one device said about who is on its ports.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLinks {
    /// Its own name, off its prompt.
    pub hostname: String,
    /// The family its version identified, in words.
    pub family: String,
    /// Its chassis serials, where its version states them.
    pub serials: Vec<String>,
    /// Who it reports, by which of its ports and theirs.
    pub neighbors: Vec<Neighbor>,
    /// What each of its ports is made of, where it printed a port table:
    /// the port, and the type as the device words it (`10/100/1000BaseTX`,
    /// `SFP-10GBase-SR`, `QSFP-100G-SR4`). Empty where it printed none.
    pub ports: Vec<PortMedia>,
    /// Its MAC address table, where it keeps one: which port learned which
    /// address. How a device that speaks neither CDP nor LLDP — an FTD — is
    /// found on a switch's port.
    pub macs: Vec<crate::mac_table::MacEntry>,
    /// Its own interfaces' MAC addresses, from its interface listing.
    pub own: Vec<crate::ifmacs::OwnMac>,
    /// Every command sent, in order, so whoever asked can say what was.
    pub commands: Vec<String>,
    /// True where the family's readers were built from documentation.
    pub unverified: bool,
}

/// The interface listing, each way a platform spells it, tried until one
/// gives any address. Read-only, and the same listing an engineer types.
pub const INTERFACE_LISTINGS: &[&str] = &["show interface", "show interfaces"];

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortMedia {
    pub port: String,
    pub media: String,
    pub speed: String,
}

/// The device's own port table, as this family spells it — asked only of
/// the families that answer it Cisco's way.
pub fn port_question(version: &str) -> Option<&'static str> {
    port_question_of(dialect_for(version).as_ref())
}

fn port_question_of(dialect: &dyn Dialect) -> Option<&'static str> {
    dialect
        .reads_cisco_details()
        .then(|| crate::vlans::commands_for(dialect.family())[2])
}

/// A UniFi switch's questions: what it reports to its controller (each
/// neighbour's port and address, and what each of its own ports is made
/// of), each neighbour's name, and its MAC table.
const UNIFI_QUESTIONS: [&str; 3] = [crate::unifi::DUMP, crate::unifi::LLDP, crate::unifi::MACS];

/// Every command that may be sent after the version: this family's
/// spellings of its two neighbour tables. A later spelling is sent only
/// when the one before it read as nothing.
pub fn questions(version: &str) -> Vec<String> {
    questions_of(dialect_for(version).as_ref())
}

fn questions_of(dialect: &dyn Dialect) -> Vec<String> {
    if dialect.family() == Family::Unifi {
        return UNIFI_QUESTIONS.iter().map(|c| c.to_string()).collect();
    }
    let mut asked: Vec<String> = dialect
        .cdp_readings()
        .iter()
        .chain(dialect.lldp_readings())
        .map(|r| r.command.to_string())
        .collect();
    asked.extend(port_question_of(dialect).map(str::to_string));
    asked.extend(
        dialect
            .mac_table_readings()
            .iter()
            .map(|r| r.command.to_string()),
    );
    asked.extend(
        dialect
            .own_interface_listings()
            .iter()
            .map(|c| c.to_string()),
    );
    asked
}

/// A UniFi switch, asked its own way: the two replies that hold its
/// neighbours read as one list, its MAC table on the same port names, and
/// each port's medium and speed from the reply already in hand. It has no
/// interface listing, and a switch's own addresses place no cable.
async fn read_unifi(device: &mut Device, info: &str, mut commands: Vec<String>) -> DeviceLinks {
    let mut ask = |command: &'static str| {
        commands.push(command.to_string());
        command
    };
    let dump = device
        .run(ask(crate::unifi::DUMP))
        .await
        .unwrap_or_default();
    let names = device
        .run(ask(crate::unifi::LLDP))
        .await
        .unwrap_or_default();
    let macs = device
        .run(ask(crate::unifi::MACS))
        .await
        .unwrap_or_default();
    let identity = crate::unifi::identity(info, &dump);
    let dialect = dialect_for(info);
    DeviceLinks {
        // Its prompt follows its name with a model code and its firmware.
        hostname: identity
            .hostname
            .unwrap_or_else(|| device.hostname().to_string()),
        family: dialect.name().to_string(),
        serials: identity.serial.into_iter().collect(),
        neighbors: crate::unifi::neighbours(&dump, &names),
        ports: crate::unifi::ports(&dump, "")
            .into_iter()
            .map(|p| PortMedia {
                port: p.port,
                media: p.media,
                speed: p.speed,
            })
            .collect(),
        macs: crate::unifi::mac_entries(&macs),
        own: Vec::new(),
        commands,
        unverified: !dialect.verified_against_hardware(),
    }
}

/// Asks `device` who is on its ports. The session is left open for the
/// caller to close. A table the device refuses is an empty one, not an
/// error: a device with no CDP has still answered for LLDP.
pub async fn read(device: &mut Device) -> DeviceLinks {
    let hostname = device.hostname().to_string();
    let mut probe = crate::dialect::VersionProbe::new();
    while let Some(command) = probe.next_command() {
        probe.answered(device.run(command).await.unwrap_or_default());
    }
    let mut commands: Vec<String> = probe.asked().iter().map(|c| c.to_string()).collect();
    // The dialect the version spellings came to, which for a shell that
    // had none of them is the one that asks nothing more: read off an
    // empty banner again it would be the unrecognised one, whose commands
    // such a shell refuses one by one.
    let dialect = probe.dialect();
    let version = probe.into_banner();
    if dialect.family() == Family::Unifi {
        return read_unifi(device, &version, commands).await;
    }
    let mut tables: Vec<Vec<Neighbor>> = Vec::new();
    for readings in [dialect.cdp_readings(), dialect.lldp_readings()] {
        let mut found = Vec::new();
        for reading in readings {
            commands.push(reading.command.to_string());
            let out = device.run(reading.command).await.unwrap_or_default();
            found = (reading.parse)(&out);
            if !found.is_empty() {
                break;
            }
        }
        tables.push(found);
    }
    // What each port is made of. A device that refuses the table has still
    // answered for its neighbours.
    let mut ports = Vec::new();
    if let Some(command) = port_question_of(dialect.as_ref()) {
        commands.push(command.to_string());
        let out = device.run(command).await.unwrap_or_default();
        ports = crate::vlans::parse_interface_status(&out)
            .into_iter()
            .map(|p| PortMedia {
                port: p.port,
                media: p.media,
                speed: p.speed,
            })
            .collect();
    }
    // Where CDP and LLDP say nothing — a firewall speaks neither — the
    // cable is told by MAC address: the switch's table of what each port
    // learned, and the other device's own interfaces' addresses. Every one
    // a read, from the platform's own list of how to ask.
    let mut macs = Vec::new();
    for reading in dialect.mac_table_readings() {
        commands.push(reading.command.to_string());
        let out = device.run(reading.command).await.unwrap_or_default();
        macs = (reading.parse)(&out);
        if !macs.is_empty() {
            break;
        }
    }
    // The ARP table is not read. Behind an anycast gateway any switch may
    // answer for an address, so what it says of whose a MAC address is
    // cannot be relied on; a device's own interface listing can.
    let mut own = Vec::new();
    for command in dialect.own_interface_listings() {
        commands.push(command.to_string());
        let out = device.run(command).await.unwrap_or_default();
        own = crate::ifmacs::parse_interface_macs(&out);
        if !own.is_empty() {
            break;
        }
    }
    let lldp = tables.pop().unwrap_or_default();
    let cdp = tables.pop().unwrap_or_default();
    DeviceLinks {
        hostname,
        family: dialect.name().to_string(),
        serials: crate::crawl::serials_in_version(&version),
        neighbors: crate::crawl::merge_neighbors(cdp, lldp),
        ports,
        macs,
        own,
        commands,
        unverified: !dialect.verified_against_hardware(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialect::Dialect;

    #[test]
    fn every_platform_is_asked_its_neighbour_tables_then_what_places_a_mac_and_only_to_read() {
        let mut checked = 0;
        for dialect in crate::dialect::all() {
            let d: &dyn Dialect = dialect.as_ref();
            let neighbours: Vec<&str> = d
                .cdp_readings()
                .iter()
                .chain(d.lldp_readings())
                .map(|r| r.command)
                .collect();
            for a in &neighbours {
                let l = a.to_ascii_lowercase();
                assert!(
                    // Cumulus 5 prints its LLDP neighbours in its interface
                    // listing; that one command is the table there.
                    ["cdp", "lldp", "neighbo", "remote-device"]
                        .iter()
                        .any(|w| l.contains(w))
                        || l == "nv show interface",
                    "{}: `{a}` does not read a neighbour table",
                    d.name()
                );
            }
            // Beyond them, only what tells where a MAC address is: the MAC
            // table and the device's own interfaces. Never its routes or
            // its ARP table, and nothing that is not a read.
            let mut asked = neighbours.clone();
            asked.extend(d.mac_table_readings().iter().map(|r| r.command));
            asked.extend(d.own_interface_listings());
            let mut never: Vec<&str> = Vec::new();
            never.extend(d.route_commands());
            never.extend(d.arp_commands());
            never.extend(d.default_route_commands());
            never.extend(d.policy_route_readings().iter().map(|r| r.command));
            for a in &asked {
                assert!(!never.contains(a), "{}: `{a}` reads the routes", d.name());
                let words: Vec<String> = a
                    .to_ascii_lowercase()
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                    .map(str::to_string)
                    .collect();
                for word in [
                    "configure",
                    "conf",
                    "set",
                    "delete",
                    "write",
                    "reload",
                    "clear",
                    "copy",
                    "no",
                ] {
                    assert!(
                        !words.iter().any(|w| w == word),
                        "{}: `{a}` is not a read",
                        d.name()
                    );
                }
                checked += 1;
            }
        }
        assert!(checked > 40, "only {checked} commands were checked");
    }

    /// A UniFi switch is asked its own three reads, and a family whose
    /// command line has no `show interface` is not asked for one.
    #[test]
    fn a_family_is_asked_only_what_its_command_line_has() {
        let unifi = questions(
            "Model:       USW-Lite-8-PoE\nMAC Address: 02:5e:00:00:10:a8\nHostname:    LAB-USW\n",
        );
        assert_eq!(unifi, ["mca-dump", "swctrl lldp show", "swctrl mac show"]);
        // Each a read the collection's catalog lists for the switch.
        let catalog = include_str!("../../../resources/catalog/unifi.yaml");
        for c in &unifi {
            assert!(
                catalog.lines().any(|l| l.trim() == format!("cmd: {c}")),
                "`{c}` is not in the catalog"
            );
        }
        for dialect in crate::dialect::all() {
            let d: &dyn Dialect = dialect.as_ref();
            let has_none = matches!(
                d.family(),
                Family::Unifi
                    | Family::Cumulus
                    | Family::Comware
                    | Family::HuaweiVrp
                    | Family::RouterOs
                    | Family::FortiOs
            );
            assert_eq!(
                d.own_interface_listings().is_empty(),
                has_none,
                "{}",
                d.name()
            );
            if d.family() != Family::Unifi {
                let asked = questions_of(d);
                assert_eq!(
                    asked
                        .iter()
                        .any(|c| c.starts_with("show interface") && !c.ends_with("status")),
                    !has_none,
                    "{}: {asked:?}",
                    d.name()
                );
            }
        }
    }

    #[test]
    fn the_cisco_questions_are_the_two_tables_a_crawl_reads() {
        let asked = questions("Cisco IOS Software, C2960X Software, Version 15.2(7)E");
        assert_eq!(
            asked.first().map(String::as_str),
            Some("show cdp neighbors detail")
        );
        assert!(
            asked.iter().any(|c| c == "show lldp neighbors detail"),
            "{asked:?}"
        );
        // Then its own port table, its MAC table and its interfaces; never
        // its ARP table.
        assert!(
            asked.iter().any(|c| c == "show interfaces status"),
            "{asked:?}"
        );
        assert!(asked.iter().any(|c| c.starts_with("show mac")), "{asked:?}");
        assert!(!asked.iter().any(|c| c.contains("arp")), "{asked:?}");
        assert_eq!(asked.last().map(String::as_str), Some("show interfaces"));
        // Every one of them a read the backup's own rule would let through.
        for c in &asked {
            assert!(
                crate::showcmd::check_read_only(c).is_ok(),
                "`{c}` is not a read"
            );
        }
    }
}
