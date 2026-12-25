//! One device asked what it is, and nothing else.
//!
//! A crawl logs in to a device, reads what it is, then asks it who its
//! neighbours are and goes to them. Some networks may not be walked that
//! way. This is the part of the reading that names the box — its model, its
//! serials, its software, how long it has been up, the members of its stack,
//! and the addresses on its own interfaces — asked of the one address
//! somebody chose, with no question about any other device and no address
//! followed afterwards.
//!
//! **What is asked is a list, and the list is checked.** [`questions`] is
//! every command sent once the version has answered, and its test fails if a
//! neighbour, ARP, MAC-table or route command is ever among them. The
//! device's own interface table is asked for, because the addresses it
//! answers on are part of what it is.
//! Nothing is written to the device: every command is a `show`, a `display`,
//! a `get` or a print.
//!
//! No reader here is new. The version, identity and stack parsers are the
//! ones a crawl uses, with whatever each says about having met hardware.

use crate::dialect::{dialect_for, Family};
use crate::ssh::Device;
use crate::stacking::StackInfo;

/// What one device said about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// The name in the device's own prompt.
    pub hostname: String,
    /// The family its version text names, as a crawl would call it.
    pub family: String,
    pub model: Option<String>,
    /// Every chassis serial, in the order the device lists them.
    pub serials: Vec<String>,
    /// The software it runs: the version text's own first line.
    pub software: Option<String>,
    /// The chassis's base MAC, where the platform prints one.
    pub mac: Option<String>,
    pub uptime_seconds: Option<u64>,
    /// The addresses on its own interfaces that are up, the one it was
    /// reached on marked as its management address.
    pub addresses: Vec<crate::types::DeviceAddress>,
    /// The members, where this is several boxes answering as one.
    pub stack: Option<StackInfo>,
    /// Every command that was sent, in order — shown to whoever asked.
    pub commands: Vec<String>,
    /// True where a reader that produced any of this has met no hardware.
    pub unverified: bool,
}

/// Every command sent after the version has answered, for the platform that
/// version names. The whole of what a device is asked beyond
/// [`crate::dialect::VERSION_COMMANDS`].
pub fn questions(version: &str) -> Vec<String> {
    let dialect = dialect_for(version);
    let mut asked: Vec<String> = Vec::new();
    if let Some(paging) = dialect.paging_off() {
        // `connect` has already tried these two.
        if paging != "terminal length 0" && paging != "no page" {
            asked.push(paging.to_string());
        }
    }
    asked.extend(dialect.identity_commands().iter().map(|c| c.to_string()));
    if crate::arubasw::is_arubaos_switch(version) {
        asked.push(ARUBA_SYSTEM.to_string());
    }
    if crate::fortios::rejected_command(version) {
        asked.push(FORTI_STATUS.to_string());
        asked.push(FORTI_PERFORMANCE.to_string());
    } else {
        asked.extend(dialect.stack_commands().iter().map(|c| c.to_string()));
    }
    asked
}

/// The spellings of the device's own interface table, tried in order until
/// one reads. Sent after [`questions`].
pub fn interface_questions(version: &str) -> Vec<String> {
    if crate::fortios::rejected_command(version) {
        return vec![FORTI_INTERFACES.to_string()];
    }
    let mut asked: Vec<String> = dialect_for(version)
        .interface_readings()
        .iter()
        .map(|r| r.command.to_string())
        .collect();
    if crate::arubasw::is_arubaos_switch(version) {
        asked.push(ARUBA_IP.to_string());
    }
    asked
}

/// What an answer to one of [`interface_questions`] says, if it reads.
fn interfaces_in(
    version: &str,
    command: &str,
    answer: &str,
    reached_on: &str,
) -> Vec<crate::types::DeviceAddress> {
    if command == FORTI_INTERFACES && crate::fortios::rejected_command(version) {
        let mut found = crate::fortios::parse_system_interface(answer);
        for a in &mut found {
            a.is_management = a.ip == reached_on;
        }
        return found;
    }
    if command == ARUBA_IP && crate::arubasw::is_arubaos_switch(version) {
        return crate::interfaces::addresses_from(
            &crate::arubasw::parse_show_ip(answer),
            reached_on,
        );
    }
    dialect_for(version)
        .interface_readings()
        .iter()
        .find(|r| r.command == command)
        .map(|r| crate::interfaces::addresses_from(&(r.parse)(answer), reached_on))
        .unwrap_or_default()
}

const ARUBA_IP: &str = "show ip";
const FORTI_INTERFACES: &str = "get system interface";

const ARUBA_SYSTEM: &str = "show system";
const FORTI_STATUS: &str = "get system status";
const FORTI_PERFORMANCE: &str = "get system performance status";

/// Asks `device` what it is. The session is left open for the caller to
/// close; a command that fails is an empty answer, not an error, because a
/// device that will not print its stack table has still said its serial.
pub async fn read(device: &mut Device, reached_on: &str) -> DeviceInfo {
    let hostname = device.hostname().to_string();
    // Every spelling until one identifies the platform; none of a
    // device's refusals is kept as what it is.
    let mut probe = crate::dialect::VersionProbe::new();
    while let Some(command) = probe.next_command() {
        probe.answered(device.run(command).await.unwrap_or_default());
    }
    let mut commands: Vec<String> = probe.asked().iter().map(|c| c.to_string()).collect();
    let version = probe.into_banner();
    // A FIPS-CC FortiGate holds a banner open and reads the next command as
    // the answer to it; on a box with no banner this sends nothing.
    if crate::fortios::rejected_command(&version) && crate::fortios::fips_banner_pending(&version) {
        let _ = device.run("a").await;
    }
    let mut answers = Vec::new();
    for command in questions(&version) {
        let out = device.run(&command).await.unwrap_or_default();
        commands.push(command.clone());
        answers.push((command, out));
    }
    // Its own interface table: the first spelling that reads, and no more.
    for command in interface_questions(&version) {
        let out = device.run(&command).await.unwrap_or_default();
        commands.push(command.clone());
        let read = !interfaces_in(&version, &command, &out, reached_on).is_empty();
        answers.push((command, out));
        if read {
            break;
        }
    }
    let mut info = from_answers(&hostname, reached_on, &version, &answers);
    info.commands = commands;
    info
}

/// Reads what was answered. Pure, so it is tested without a device.
pub fn from_answers(
    hostname: &str,
    reached_on: &str,
    version: &str,
    answers: &[(String, String)],
) -> DeviceInfo {
    let dialect = dialect_for(version);
    let answer = |command: &str| {
        answers
            .iter()
            .find(|(c, _)| c == command)
            .map(|(_, a)| a.as_str())
            .unwrap_or("")
    };
    let identity_answers: Vec<String> = dialect
        .identity_commands()
        .iter()
        .map(|c| answer(c).to_string())
        .collect();
    let identity = dialect.identity(version, &identity_answers);

    let aruba_switch = crate::arubasw::is_arubaos_switch(version);
    let aruba = if aruba_switch {
        crate::arubasw::parse_system(answer(ARUBA_SYSTEM))
    } else {
        Default::default()
    };
    let forti = crate::fortios::rejected_command(version)
        .then(|| crate::fortios::parse_system_status(answer(FORTI_STATUS)));

    // The first stack table that reads. Kept whole for the model an
    // ArubaOS-Switch states nowhere else; reported as a stack only when it
    // is more than one box.
    let table = dialect
        .stack_commands()
        .iter()
        .find_map(|c| crate::stacking::parse_any(answer(c)));
    let stack = table.clone().filter(StackInfo::is_really_stacked);

    let nvue =
        (dialect.family() == Family::Cumulus && crate::nvue::is_cumulus(version)).then(|| {
            let mut replies = vec![version];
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

    // What a UniFi switch reports to its controller, asked as its identity.
    let unifi_dump = (dialect.family() == Family::Unifi)
        .then(|| identity_answers.first().map(String::as_str).unwrap_or(""));
    // A refusal that names the family (FortiOS's) says nothing else of
    // the box: no model, serial or software is read out of it.
    let said = crate::dialect::describes(version);
    let model = match &forti {
        Some(s) if s.model.is_some() => s.model.clone(),
        _ if aruba_switch => table
            .as_ref()
            .and_then(crate::arubasw::model_of)
            .or_else(|| identity.model.clone()),
        _ if crate::dell::detect(version).is_some() => {
            crate::dell::model_of(version).or_else(|| crate::crawl::model_in_version(version))
        }
        _ if identity.model.is_some() => identity.model.clone(),
        // The model the reply names, or none: never its first line.
        _ => crate::crawl::model_in_version(said),
    }
    // Written as a run of either engine writes it.
    .as_deref()
    .and_then(crate::model::written);
    let serials = if aruba_switch {
        aruba.serials.clone()
    } else if let Some(serial) = forti.as_ref().and_then(|s| s.serial.clone()) {
        vec![serial]
    } else if !identity.serials.is_empty() {
        identity.serials.clone()
    } else {
        crate::crawl::serials_in_version(said)
    };
    // The release alone, in the form a crawl writes it, and never a line
    // of the reply as the device wrote it.
    let software = forti
        .as_ref()
        .and_then(|s| s.version.as_deref())
        .or(nvue.as_deref())
        .or(aruba.software_revision.as_deref())
        .or(identity.software.as_deref())
        .and_then(crate::release::release_named)
        .or_else(|| crate::release::release_in(said));
    let uptime_seconds = match &forti {
        Some(_) => crate::uptime::parse_uptime(answer(FORTI_PERFORMANCE)),
        None => crate::uptime::parse_uptime(version),
    };
    DeviceInfo {
        hostname: forti
            .as_ref()
            .and_then(|s| s.hostname.clone())
            .filter(|_| hostname.is_empty())
            // The device's own name where it states one apart from its
            // prompt.
            .or_else(|| identity.hostname.clone())
            // An FTD's prompt names nothing; its version does.
            .or_else(|| {
                hostname
                    .trim()
                    .is_empty()
                    .then(|| crate::cli::name_in_version(version))?
            })
            .unwrap_or_else(|| {
                if crate::cli::counts_commands_in_its_prompt(version) {
                    crate::cli::without_command_count(hostname).to_string()
                } else {
                    hostname.to_string()
                }
            }),
        family: dialect.name().to_string(),
        model,
        serials,
        software,
        mac: aruba
            .base_mac
            .clone()
            .or_else(|| base_mac(version))
            .or_else(|| {
                unifi_dump
                    .and_then(|dump| crate::unifi::identity(version, dump).base_mac)
                    .as_deref()
                    .and_then(crate::arp::normalise_mac)
            }),
        uptime_seconds,
        addresses: interface_questions(version)
            .iter()
            .map(|c| interfaces_in(version, c, answer(c), reached_on))
            .find(|found| !found.is_empty())
            // A UniFi switch's are in the two replies that name it.
            .or_else(|| unifi_dump.map(|dump| crate::unifi::addresses(version, dump, reached_on)))
            .unwrap_or_default(),
        unverified: !dialect.verified_against_hardware()
            || stack.as_ref().is_some_and(|s| s.unverified),
        stack,
        commands: Vec::new(),
    }
}

/// `Base Ethernet MAC Address : 00:11:22:33:44:55`, as IOS prints it in its
/// version. The first one: on a stack that is the active member's.
fn base_mac(version: &str) -> Option<String> {
    version.lines().find_map(|line| {
        let (label, value) = line.split_once(':')?;
        label
            .trim()
            .eq_ignore_ascii_case("Base Ethernet MAC Address")
            .then(|| crate::arp::normalise_mac(value.trim()))
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialect::Dialect;

    /// A two-member stack in the shape IOS prints its version. Made up.
    const IOS: &str = "\
Cisco IOS Software, IOS-XE Software, Catalyst L3 Switch Software, Version 16.12.4
EXAMPLE-SW uptime is 2 weeks, 1 day, 3 hours, 4 minutes
cisco C9300-48P (X86) processor with 1331521K bytes of memory.
Base Ethernet MAC Address       : 00:11:22:33:44:55
Model Number                    : C9300-48P
System Serial Number            : FOC0000TEST

Switch 02
---------
Base Ethernet MAC Address       : 00:11:22:33:44:66
System Serial Number            : FOC0001TEST
";

    /// FortiOS is known by how it refuses `show version`. Where its
    /// status then names no model or release, the refusal's own words were
    /// taken for both.
    #[test]
    fn a_refusal_is_not_a_model_a_release_or_a_serial() {
        for refusal in [
            "Unknown action 0",
            "FW-EDGE # show version\ncommand parse error before 'version'\nCommand fail. Return code -61",
        ] {
            let info = from_answers("FW-EDGE", "192.0.2.1", refusal, &[]);
            assert_eq!(info.family, "FortiOS", "{refusal}");
            assert_eq!(info.model, None, "{refusal}");
            assert_eq!(info.software, None, "{refusal}");
            assert!(info.serials.is_empty(), "{refusal}");
        }
    }

    /// A UniFi switch's prompt is its name, a model code and its firmware;
    /// its own two replies say who it is.
    #[test]
    fn a_unifi_switch_is_named_by_what_it_says_not_by_its_prompt() {
        let version = "\nModel:       USW-Lite-8-PoE\nVersion:     7.6.11.17272\nMAC Address: 02:5e:00:00:10:a8\nIP Address:  192.0.2.12\nHostname:    LAB-USW\nUptime:      1817665 seconds\n";
        assert_eq!(
            questions(version),
            vec!["mca-dump"],
            "its serial is in what it reports to its controller, and it has no stack"
        );
        assert!(interface_questions(version).is_empty());
        let dump = r#"{
        "hostname": "LAB-USW",
        "if_table": [
                {
                        "ip": "192.0.2.12",
                        "mac": "02:5e:00:00:10:a8",
                        "name": "eth0",
                        "netmask": "255.255.255.0"
                }
        ],
        "serial": "025E000010A8"
}
"#;
        let info = from_answers(
            "LAB-USW-US.7.6.11",
            "192.0.2.12",
            version,
            &[("mca-dump".to_string(), dump.to_string())],
        );
        assert_eq!(info.hostname, "LAB-USW");
        assert_eq!(info.family, "UniFi switch");
        assert_eq!(info.model.as_deref(), Some("USW-Lite-8-PoE"));
        assert_eq!(info.software.as_deref(), Some("7.6.11.17272"));
        assert_eq!(info.serials, vec!["025E000010A8"]);
        assert_eq!(info.mac.as_deref(), Some("025e000010a8"));
        assert_eq!(info.uptime_seconds, Some(1_817_665));
        assert_eq!(
            info.addresses,
            vec![crate::types::DeviceAddress::management("192.0.2.12").on("eth0")]
        );
        assert!(!info.unverified);
    }

    #[test]
    fn a_version_alone_names_the_box() {
        let info = from_answers("EXAMPLE-SW", "192.0.2.1", IOS, &[]);
        assert_eq!(info.hostname, "EXAMPLE-SW");
        assert_eq!(info.model.as_deref(), Some("C9300-48P"));
        assert_eq!(info.serials, vec!["FOC0000TEST", "FOC0001TEST"]);
        assert!(info.software.as_deref().unwrap_or("").contains("16.12.4"));
        assert_eq!(
            info.mac.as_deref(),
            crate::arp::normalise_mac("00:11:22:33:44:55").as_deref()
        );
        assert_eq!(
            info.uptime_seconds,
            Some(((2 * 7 + 1) * 24 + 3) * 3600 + 4 * 60)
        );
        assert_eq!(info.stack, None, "no stack table was answered");
    }

    #[test]
    fn a_fortigate_is_read_from_its_status() {
        let refused = "Unknown action 0\nCommand fail. Return code -1\n";
        let status = "Version: FortiGate-60F v7.0.0,build0000\nSerial-Number: FGT0000TEST\nHostname: EXAMPLE-FW\n";
        let asked = questions(refused);
        assert_eq!(asked, vec![FORTI_STATUS, FORTI_PERFORMANCE]);
        let info = from_answers(
            "EXAMPLE-FW",
            "192.0.2.1",
            refused,
            &[(FORTI_STATUS.to_string(), status.to_string())],
        );
        assert_eq!(info.serials, vec!["FGT0000TEST"]);
        assert!(info.software.is_some());
    }

    /// The point of the thing: whatever the platform, nothing it is asked is
    /// a question about another device or about the network around it.
    #[test]
    fn no_platform_is_asked_about_its_neighbours_or_its_tables() {
        let mut checked = 0;
        for dialect in crate::dialect::all() {
            let d: &dyn Dialect = dialect.as_ref();
            let mut asked: Vec<String> = Vec::new();
            asked.extend(d.paging_off().map(str::to_string));
            asked.extend(d.identity_commands().iter().map(|c| c.to_string()));
            asked.extend(d.stack_commands().iter().map(|c| c.to_string()));
            asked.extend(
                [
                    ARUBA_SYSTEM,
                    ARUBA_IP,
                    FORTI_STATUS,
                    FORTI_PERFORMANCE,
                    FORTI_INTERFACES,
                ]
                .map(str::to_string),
            );
            // Its own interface table is asked for; that is the one table that is.
            asked.extend(d.interface_readings().iter().map(|r| r.command.to_string()));
            asked.extend(
                crate::dialect::VERSION_COMMANDS
                    .iter()
                    .map(|c| c.to_string()),
            );

            let mut never: Vec<&str> = Vec::new();
            never.extend(d.cdp_readings().iter().map(|r| r.command));
            never.extend(d.lldp_readings().iter().map(|r| r.command));
            never.extend(d.ap_readings().iter().map(|r| r.command));
            never.extend(d.mac_table_readings().iter().map(|r| r.command));
            never.extend(d.port_channel_readings().iter().map(|r| r.command));
            never.extend(d.policy_route_readings().iter().map(|r| r.command));
            never.extend(d.arp_commands());
            never.extend(d.route_commands());
            never.extend(d.default_route_commands());
            // A platform may read two tables off one command; the interface
            // table is the one that is wanted.
            never.retain(|c| !d.interface_readings().iter().any(|r| r.command == *c));
            for a in &asked {
                assert!(
                    !never.contains(&a.as_str()),
                    "{}: `{a}` reads a table, not an identity",
                    d.name()
                );
                // Whole words: `/system routerboard print` names hardware.
                let l = a.to_ascii_lowercase();
                let words: Vec<&str> = l
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                    .collect();
                for word in [
                    "cdp",
                    "lldp",
                    "neighbor",
                    "neighbors",
                    "neighbour",
                    "neighbours",
                    "arp",
                    "address-table",
                    "mac-address",
                    "route",
                    "routes",
                    "ssh",
                    "telnet",
                    "ping",
                    "traceroute",
                    "configure",
                    "conf",
                ] {
                    assert!(
                        !words.contains(&word),
                        "{}: `{a}` is not an identity question ({word})",
                        d.name()
                    );
                }
            }
            checked += 1;
        }
        assert!(checked > 5, "the dialects were not walked");
    }

    #[test]
    fn its_own_interface_addresses_are_read_and_the_one_dialled_is_management() {
        let brief = "\
Interface              IP-Address      OK? Method Status                Protocol
Vlan10                 192.0.2.1       YES NVRAM  up                    up
Vlan20                 198.51.100.1    YES NVRAM  up                    up
Vlan30                 203.0.113.1     YES NVRAM  administratively down down
GigabitEthernet1/0/1   unassigned      YES unset  up                    up
";
        let command = interface_questions(IOS)
            .into_iter()
            .next()
            .expect("IOS has an interface table");
        let info = from_answers(
            "EXAMPLE-SW",
            "192.0.2.1",
            IOS,
            &[(command, brief.to_string())],
        );
        let got: Vec<(&str, Option<&str>, bool)> = info
            .addresses
            .iter()
            .map(|a| (a.ip.as_str(), a.interface.as_deref(), a.is_management))
            .collect();
        assert_eq!(
            got,
            vec![
                ("192.0.2.1", Some("Vlan10"), true),
                ("198.51.100.1", Some("Vlan20"), false)
            ]
        );
    }

    #[test]
    fn what_is_asked_is_what_the_list_says() {
        // An IOS device: its stack table and nothing about anything else.
        let asked = questions(IOS);
        assert!(asked.iter().any(|c| c.contains("switch")), "{asked:?}");
        assert!(asked.iter().all(|c| c.starts_with("show ")), "{asked:?}");
    }
}
