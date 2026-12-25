//! Parser for `show lldp neighbors detail`.
//!
//! LLDP matters because CDP is Cisco-only. A mixed estate — Aruba, Juniper,
//! HP, a Palo Alto, anything virtual — is invisible to a CDP-only crawl, and
//! the gap is silent: the neighbours simply are not listed.
//!
//! The output is close enough to CDP's to share the entry-splitting idea and
//! different enough to need its own field names. Cisco's LLDP output uses
//! "Local Intf" / "Port id" / "System Name" / "System Description", and
//! renders capabilities as either words or single letters depending on the
//! platform.

use crate::classify::classify;
use crate::types::{DeviceAddress, DeviceClass, Neighbor, Protocol};

/// Splits `show lldp neighbors detail` into entries and parses each.
///
/// Never fails, for the same reason the CDP parser does not: a crawl must not
/// abort because one switch printed something unexpected.
pub fn parse_lldp_detail(output: &str) -> Vec<Neighbor> {
    split_entries(output)
        .iter()
        .filter_map(|b| parse_entry(b))
        .collect()
}

fn split_entries(output: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = String::new();
    for line in output.lines() {
        let t = line.trim();
        if t.len() >= 4 && t.chars().all(|c| c == '-') {
            if !current.trim().is_empty() {
                blocks.push(std::mem::take(&mut current));
            }
            continue;
        }
        // "Total entries displayed: 3" belongs to no entry.
        let lower = t.to_ascii_lowercase();
        if lower.starts_with("total entries displayed") || lower.starts_with("total lldp entries") {
            continue;
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        blocks.push(current);
    }
    blocks
}

fn field<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let trimmed = line.trim_start();
    let head = trimmed.get(..label.len())?;
    if !head.eq_ignore_ascii_case(label) {
        return None;
    }
    let after = trimmed[label.len()..].trim_start();
    after.strip_prefix(':').map(|v| v.trim())
}

fn parse_entry(block: &str) -> Option<Neighbor> {
    let mut chassis_id: Option<String> = None;
    let mut peer_mac: Option<String> = None;
    let mut system_name: Option<String> = None;
    let mut local_interface = None;
    let mut remote_interface = None;
    let mut port_description = None;
    let mut description: Option<String> = None;
    let mut capabilities: Vec<String> = Vec::new();
    let mut addresses: Vec<DeviceAddress> = Vec::new();
    let mut med_device_type: Option<String> = None;
    let mut in_description = false;

    for line in block.lines() {
        if in_description {
            let t = line.trim();
            // The description is free text and runs until the next known
            // field. Only its first line is kept, like the CDP version banner.
            if t.is_empty() {
                continue;
            }
            if known_label(line) {
                in_description = false;
            } else {
                if description.is_none() {
                    description = Some(t.to_string());
                }
                continue;
            }
        }

        if let Some(v) = field(line, "Local Intf")
            .or_else(|| field(line, "Local Interface"))
            .or_else(|| field(line, "Local Port id"))
        {
            local_interface = non_empty(v);
        } else if let Some(v) = field(line, "Port id").or_else(|| field(line, "Port ID")) {
            remote_interface = non_empty(v);
        } else if let Some(v) =
            field(line, "Port Description").or_else(|| field(line, "Port Descr"))
        {
            port_description = non_empty(v);
        } else if let Some(v) = field(line, "Chassis id").or_else(|| field(line, "Chassis ID")) {
            chassis_id = non_empty(v);
        } else if let Some(v) = field(line, "Peer Source MAC") {
            // The MAC the frames came from: IOS-XE prints it last.
            peer_mac = non_empty(v);
        } else if let Some(v) = field(line, "System Name") {
            system_name = non_empty(v);
        } else if field(line, "System Description").is_some() {
            in_description = true;
        } else if let Some(v) =
            field(line, "Enabled Capabilities").or_else(|| field(line, "System Capabilities"))
        {
            capabilities = split_capabilities(v);
        } else if let Some(v) = field(line, "Device type") {
            // Under `MED Information`: what an LLDP-MED device says it is.
            med_device_type = non_empty(v);
        } else if let Some(ip) = management_address(line) {
            // LLDP's management address is exactly that, so it is marked as
            // such and an AddressPreference::Management can find it.
            if !addresses.iter().any(|a| a.ip == ip) {
                addresses.push(DeviceAddress::management(ip));
            }
        }
    }

    // A neighbour with neither a name nor a chassis id is not a neighbour.
    let device_id = system_name.clone().or_else(|| chassis_id.clone())?;
    let short_name = crate::cdp::short_name(&device_id);

    let platform = platform_from_description(description.as_deref());
    // A device that advertises no capabilities and no description can
    // still have said what it is, in LLDP-MED.
    let class = match classify(
        banner_words(description.as_deref())
            .or_else(|| classing_words(description.as_deref()))
            .as_deref(),
        &capabilities,
        description.as_deref(),
    ) {
        DeviceClass::Unknown => med_device_type
            .as_deref()
            .and_then(class_from_med_device_type)
            .unwrap_or(DeviceClass::Unknown),
        known => known,
    };
    // A port ID that is a bare MAC is the port's address, not its name: on
    // a link's end it reads as a port called `025e.0000.0007`. With no
    // description to prefer, the neighbour's port has no name; the MAC is
    // kept as one an ARP table may know the neighbour by.
    if port_description.is_none() && remote_interface.as_deref().is_some_and(is_bare_mac) {
        let mac = remote_interface.take();
        peer_mac = peer_mac.or(mac);
    }

    let remote_interface = far_port(remote_interface, port_description);

    Some(Neighbor {
        // FortiOS and LLDP do not advertise one.
        serial: None,
        device_id,
        short_name,
        addresses,
        local_interface,
        remote_interface,
        platform,
        capabilities,
        version: description,
        class,
        discovered_by: Protocol::Lldp,
        vendor: chassis_id
            .as_deref()
            .and_then(crate::oui::vendor)
            .map(str::to_string),
        chassis_id,
        peer_mac,
        address_source: None,
    })
}

/// The class an LLDP-MED device type names. `Endpoint Class I` is from a
/// Catalyst's captured output for a workstation. The rest follows
/// ANSI/TIA-1057's definitions, not a capture: class II is a media
/// endpoint, class III a communication device, which is a phone, and
/// `Network Connectivity` a switch, an access point or a bridge, which the
/// type alone does not tell apart.
fn class_from_med_device_type(device_type: &str) -> Option<DeviceClass> {
    let t = device_type.trim().to_ascii_lowercase();
    let class = t.strip_prefix("endpoint class")?.trim();
    match class {
        "iii" | "3" => Some(DeviceClass::Phone),
        "i" | "ii" | "1" | "2" => Some(DeviceClass::Endpoint),
        _ => None,
    }
}

/// The port on the far end of a cable, from the two things a neighbour
/// says of it. "Port id" on many platforms is a MAC address or an ifIndex,
/// and the readable port is in "Port Description" then. Where the port id
/// names the port it is the port: a described port's Port Description is
/// what somebody typed on it (`to CORE-1 1/1/3`), which names no port of
/// the neighbour's at all. For the same reason a number, which is an
/// ifIndex or a port of a switch that numbers them, gives way only to a
/// description that reads like a port; beside free text it is no name a
/// person can use, and the port has none. Every reader of a neighbour
/// table reads the pair this way.
pub(crate) fn far_port(port_id: Option<String>, description: Option<String>) -> Option<String> {
    let said = |t: Option<String>| t.and_then(|t| non_empty(&t));
    let (port_id, description) = (said(port_id), said(description));
    match port_id {
        Some(id) if names_a_port(&id) => Some(id),
        Some(id) if id.chars().all(|c| c.is_ascii_digit()) => match description {
            None => Some(id),
            Some(d) => reads_like_a_port(&d).then_some(d),
        },
        id => description.or(id),
    }
}

/// What the vendors begin a port's name with, before its number.
const PORT_WORDS: &[&str] = &[
    "ae",
    "agg",
    "be",
    "bond",
    "bridge-aggregation",
    "bundle-ether",
    "combo",
    "et",
    "eth",
    "eth-trunk",
    "ether",
    "ethernet",
    "fa",
    "fastethernet",
    "fi",
    "fivegigabitethernet",
    "fo",
    "fortygigabitethernet",
    "fortygige",
    "ge",
    "gi",
    "gig",
    "gigabitethernet",
    "hu",
    "hundredgigabitethernet",
    "hundredgige",
    "internal",
    "lag",
    "lan",
    "ma",
    "management",
    "me",
    "meth",
    "mge",
    "mgmt",
    "po",
    "port",
    "port-channel",
    "sfp",
    "sfp-sfpplus",
    "sfpplus",
    "te",
    "tengigabitethernet",
    "tengige",
    "trk",
    "tw",
    "twe",
    "twentyfivegige",
    "twogigabitethernet",
    "wan",
    "wlan",
    "x",
    "xe",
    "xge",
    "xgigabitethernet",
];

/// Whether a description could be a port's name, and not what somebody
/// typed on it: a number, with its slots or without (`25`, `1/1/3`, `1:4`);
/// a word ports are called by and a number (`ge-0/1/0`, `Port 1`, `swp1s0`,
/// `enp3s0`); a word of any kind and a number with a slot
/// (`10GE1/0/1`); or a module's letter and a number (`A1`). The far
/// device's own name (`DIST-1`) and `uplink2` have a number in them too and
/// are none of these.
pub fn reads_like_a_port(description: &str) -> bool {
    let t = description.trim().to_ascii_lowercase();
    let t = match t.strip_prefix("port ") {
        Some(rest) => rest.trim(),
        None => t.as_str(),
    };
    if t.is_empty() || t.contains(char::is_whitespace) {
        return false;
    }
    // `10GE1/0/1`: a speed before the word is part of the word.
    let speed = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let after = &t[speed..];
    let is_number = |n: &str| {
        n.starts_with(|c: char| c.is_ascii_digit())
            && n.ends_with(|c: char| c.is_ascii_digit())
            && n.chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '/' | ':' | '.' | '-'))
    };
    if is_number(t) {
        return !t.contains('.') && !t.contains('-');
    }
    let at = after
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(after.len());
    let (word, number) = (after[..at].trim_end_matches('-'), &after[at..]);
    if speed == 0 {
        // The kernel's own names carry letters after the number.
        if matches!(word, "swp" | "ens" | "enp" | "eno" | "enx" | "qsfp") && !number.is_empty() {
            return true;
        }
        if word.len() == 1
            && ('a'..='l').contains(&word.chars().next().unwrap_or_default())
            && number.len() <= 2
            && number.chars().all(|c| c.is_ascii_digit())
            && !number.is_empty()
            && !after[..at].ends_with('-')
        {
            return true;
        }
    }
    is_number(number)
        && ((speed == 0 && PORT_WORDS.contains(&word))
            || (number.contains('/')
                && word.chars().all(|c| c.is_ascii_alphabetic())
                && !word.is_empty()))
}

/// Whether a port ID is a port's name: not a MAC, not a bare number (an
/// ifIndex, or a port number the description spells out), and not the
/// word `Port` a UniFi switch sends for every port. The collector's
/// builder reads a port ID the same way.
fn names_a_port(port_id: &str) -> bool {
    let t = port_id.trim();
    !t.is_empty()
        && !is_bare_mac(t)
        && !t.chars().all(|c| c.is_ascii_digit())
        && !t.eq_ignore_ascii_case("port")
}

/// What a Cisco IOS or IOS-XE banner says before its version clause, for
/// the classifier: `Cisco IOS Software [Cupertino], C9800 Software
/// (C9800_IOSXE-K9)`. The first clause alone names the operating system,
/// not the box, and a Catalyst 9800 advertises Bridge and Router like a
/// layer-3 switch; the image clause is what tells them apart, and it is
/// what the collector, which classes on the whole description line, reads
/// too.
fn banner_words(desc: Option<&str>) -> Option<String> {
    let desc = desc?.trim();
    if !desc.starts_with("Cisco IOS Software") {
        return None;
    }
    let (text, version) = described(desc);
    version.map(|_| text)
}

/// Whether a port ID is a MAC address and nothing else, in any of the
/// ways one is written.
fn is_bare_mac(port_id: &str) -> bool {
    port_id
        .chars()
        .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.' | '-' | ' '))
        // An ArubaOS-Switch prints one with spaces: `aa bb cc 00 11 22`.
        && crate::arp::normalise_mac(&port_id.trim().replace(' ', "-")).is_some()
}

fn non_empty(v: &str) -> Option<String> {
    (!v.trim().is_empty()).then(|| v.trim().to_string())
}

/// Labels that end a free-text System Description block.
fn known_label(line: &str) -> bool {
    const LABELS: [&str; 9] = [
        "Peer Source MAC",
        "Time remaining",
        "System Capabilities",
        "Enabled Capabilities",
        "Management Addresses",
        "Auto Negotiation",
        "Physical media",
        "Media Attachment",
        "Vlan ID",
    ];
    LABELS
        .iter()
        .any(|l| field(line, l).is_some() || line.trim_start().starts_with(l))
}

/// Capabilities appear as "B,R" on some platforms and "Bridge Router" on
/// others, so both separators are accepted.
pub(crate) fn split_capabilities(v: &str) -> Vec<String> {
    v.split([',', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// "IP: 10.1.1.2" under a "Management Addresses" heading, or an inline
/// "Management Address: 10.1.1.2". Only IPv4: the subnet filter is IPv4, and
/// an address it cannot filter is worse than none.
pub(crate) fn management_address(line: &str) -> Option<String> {
    let t = line.trim();
    let lower = t.to_ascii_lowercase();
    if !(lower.starts_with("ip:")
        || lower.starts_with("ipv4:")
        || lower.starts_with("management address")
        || lower.starts_with("ip address"))
    {
        return None;
    }
    let (_, value) = t.split_once(':')?;
    value
        .trim()
        .parse::<std::net::Ipv4Addr>()
        .ok()
        .map(|v| v.to_string())
}

/// LLDP has no platform field: the platform is the model its system
/// description names, without the version that stands beside it. See
/// [`model_and_version`].
pub(crate) fn platform_from_description(desc: Option<&str>) -> Option<String> {
    let (model, _) = model_and_version(desc?);
    (!model.is_empty()).then_some(model)
}

/// The start of a system description, up to its first comma, which is what
/// the classifier is given as a platform. Kept apart from the model: a
/// class was always decided from these words and still is.
pub(crate) fn classing_words(desc: Option<&str>) -> Option<String> {
    let head = desc?.split(',').next()?.trim();
    (!head.is_empty()).then(|| head.to_string())
}

/// A system description as a model and, where it says one, a version.
///
/// `FortiSwitch-124F v7.4.3,build0830,240305 (GA)` is one word and a
/// version: a `FortiSwitch-124F` on `v7.4.3,build0830,240305 (GA)`. An IOS
/// banner, `Cisco IOS Software, C3560CX Software (...), Version 15.2(7)E4,
/// RELEASE SOFTWARE (fc2)`, gives its version in a clause of its own, and
/// what stands before that clause is what it is; a description cut off
/// inside the word (`..., V`, as a controller that keeps a fixed length
/// relays it) ends before that clause too, with no version. Such a banner
/// names its model in a clause of its own, the word before `Software
/// (<image>)`: `C3560CX`, and that word is the model, with the version
/// clause or without it. Anything else is left whole.
///
/// Every engine that reads a description reads it this way, so the same
/// description is the same model whichever engine heard it.
pub fn model_and_version(description: &str) -> (String, Option<String>) {
    let (text, version) = described(description);
    (model_in_banner(&text).unwrap_or(text), version)
}

/// The model a software banner names: in `Cisco IOS Software, C2960CX
/// Software (C2960CX-UNIVERSALK9-M)`, the word that stands alone before
/// `Software` in a clause of its own. A model has a number in it and is
/// longer than three characters, which is what tells it from the
/// software's name (`IOS-XE Software`, `Catalyst L3 Switch Software`): the
/// rule a `show version` banner is read by. A text with no such clause
/// names none.
fn model_in_banner(text: &str) -> Option<String> {
    text.split(',').map(str::trim).find_map(|clause| {
        let (word, rest) = clause.split_once(' ')?;
        let rest = rest.trim_start();
        let is_software = rest == "Software" || rest.starts_with("Software (");
        (is_software && word.len() > 3 && word.chars().any(|c| c.is_ascii_digit()))
            .then(|| word.to_string())
    })
}

/// A description's text and, where it says one, its version: see
/// [`model_and_version`].
fn described(description: &str) -> (String, Option<String>) {
    let t = description.trim();
    if let Some((word, rest)) = t.split_once(char::is_whitespace) {
        let rest = rest.trim();
        let number = rest.strip_prefix(['v', 'V']).unwrap_or(rest);
        let first = number.split([' ', ',']).next().unwrap_or("");
        if first.starts_with(|c: char| c.is_ascii_digit()) && first.contains('.') {
            return (
                word.trim_end_matches([',', ';']).to_string(),
                Some(rest.to_string()),
            );
        }
    }
    let clauses: Vec<&str> = t.split(',').collect();
    for (i, clause) in clauses.iter().enumerate().skip(1) {
        let version = clause
            .trim()
            .strip_prefix("Version ")
            .map(|v| v.split_whitespace().next().unwrap_or(""))
            .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()));
        if let Some(v) = version {
            return (
                clauses[..i].join(",").trim().to_string(),
                Some(v.to_string()),
            );
        }
        let cut_off = i + 1 == clauses.len()
            && !clause.trim().is_empty()
            && "Version".starts_with(clause.trim());
        if cut_off {
            return (clauses[..i].join(",").trim().to_string(), None);
        }
    }
    (t.to_string(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A port is called by its name and never by what somebody typed on
    /// it; what says nothing a person can use is no name.
    #[test]
    fn the_far_port_is_a_port_s_name_and_not_its_description() {
        let far = |id: &str, description: &str| {
            far_port(Some(id.to_string()), Some(description.to_string()))
        };
        assert_eq!(
            far("gi1/1/28", "to CX-CORE-1 1/1/3").as_deref(),
            Some("gi1/1/28")
        );
        // An ifIndex, with the port's name beside it, free text or nothing.
        assert_eq!(far("561", "ge-0/1/0").as_deref(), Some("ge-0/1/0"));
        assert_eq!(far("561", "uplink to distribution switch"), None);
        assert_eq!(far("561", "").as_deref(), Some("561"));
        // One word with a number in it, and no port: the far device's own
        // name, which is what is most often typed on an uplink.
        for typed in ["DIST-1", "SW-MDF-01", "uplink2", "R1", "core1", "192.0.2.1"] {
            assert_eq!(far("561", typed), None, "{typed}");
        }
        for port in [
            "xe-0/0/47",
            "Ethernet1/1",
            "10GE1/0/1",
            "XGigabitEthernet0/0/1",
            "1/1/3",
            "1:25",
            "swp1s0",
            "enp3s0",
            "port24",
            "Trk1",
            "lag256",
            "A1",
            "Po10",
            "ether1",
            "sfp-sfpplus1",
            "wan1",
            "Eth-Trunk1",
        ] {
            assert_eq!(far("561", port).as_deref(), Some(port), "{port}");
        }
        // A switch that numbers its ports, and one that says so in words.
        assert_eq!(far("49", "49").as_deref(), Some("49"));
        assert_eq!(far("1", "Port 1").as_deref(), Some("Port 1"));
        assert_eq!(far("Port", "Port 2").as_deref(), Some("Port 2"));
        // A MAC names nothing: whatever else there is, is all there is.
        assert_eq!(far("02:00:5e:00:53:01", "eth0").as_deref(), Some("eth0"));
        assert_eq!(
            far("aa bb cc 00 11 33", "WAN PORT").as_deref(),
            Some("WAN PORT")
        );
        assert_eq!(far("", "").as_deref(), None);
    }

    /// A description gives its model and its version apart, and the
    /// platform is the model alone: a word and a version, a banner with
    /// its version in a clause, and a banner cut off before it, whose
    /// model is the one the text names.
    #[test]
    fn a_description_gives_its_model_apart_from_its_version() {
        let both = |d: &str| {
            let (model, version) = model_and_version(d);
            (model, version.unwrap_or_default())
        };
        assert_eq!(
            both("InventedSwitch-224E v7.6.1,build1047,241217 (GA)"),
            (
                "InventedSwitch-224E".into(),
                "v7.6.1,build1047,241217 (GA)".into()
            )
        );
        assert_eq!(
            both("Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), Version 15.2(7)E4, RELEASE SOFTWARE (fc2)"),
            ("C2960CX".into(), "15.2(7)E4".into())
        );
        // Cut off inside the word, as a controller that keeps a fixed
        // length relays it.
        assert_eq!(
            both("Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), V"),
            ("C2960CX".into(), String::new())
        );
        // A banner whose software has a name and no model in it.
        assert_eq!(
            both("Cisco IOS Software, IOS-XE Software, Version 17.9.4, RELEASE SOFTWARE"),
            (
                "Cisco IOS Software, IOS-XE Software".into(),
                "17.9.4".into()
            )
        );
        // One word, and words with no version among them, are left whole.
        assert_eq!(both("UBNT-USL8L"), ("UBNT-USL8L".into(), String::new()));
        assert_eq!(
            both("Invented Networks, Inc. ex2300-48t Ethernet Switch, kernel 18.1R3.3"),
            (
                "Invented Networks, Inc. ex2300-48t Ethernet Switch, kernel 18.1R3.3".into(),
                String::new()
            )
        );
        for (description, platform) in [
            (
                "InventedSwitch-224E v7.6.1,build1047,241217 (GA)",
                "InventedSwitch-224E",
            ),
            (
                "Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), V",
                "C2960CX",
            ),
        ] {
            assert_eq!(
                platform_from_description(Some(description)).as_deref(),
                Some(platform)
            );
        }
        assert_eq!(platform_from_description(Some("  ")), None);
        assert_eq!(platform_from_description(None), None);
    }

    /// Cisco IOS `show lldp neighbors detail`.
    const IOS: &str = r#"
------------------------------------------------
Local Intf: Gi1/0/12
Chassis id: 001a.2b3c.4d5e
Port id: 001a.2b3c.4d60
Port Description: GigabitEthernet1/0/1
System Name: ARUBA-SW-01

System Description:
ArubaOS-CX GL_10.09.1010, Aruba 6300M 48G

Time remaining: 97 seconds
System Capabilities: B,R
Enabled Capabilities: B
Management Addresses:
    IP: 10.20.30.40
Auto Negotiation - supported, enabled

------------------------------------------------
Local Intf: Gi1/0/7
Chassis id: 0011.2233.4455
Port id: 0011.2233.4456
System Name: SEP001122334455

System Description:
Cisco IP Phone 8845, V1, sip88xx.12-8-1-0001-27

Time remaining: 143 seconds
System Capabilities: B,T
Enabled Capabilities: B,T
Management Addresses:
    IP: 10.3.3.9

Total entries displayed: 2
"#;

    /// NX-OS `show lldp neighbors detail`: "Local Port id" rather than
    /// "Local Intf", and a one-line "Management Address" rather than a
    /// "Management Addresses" heading with an "IP:" under it.
    const NXOS: &str = r#"
Chassis id: 00de.fb12.3456
Port id: Ethernet1/1
Local Port id: Eth1/2
Port Description: Ethernet1/1
System Name: N9K-LEAF-2
System Description: Cisco Nexus Operating System (NX-OS) Software 9.3(3)

Time remaining: 103 seconds
System Capabilities: B, R
Enabled Capabilities: B, R
Management Address: 10.2.2.5
Management Address IPV6: not advertised
Vlan ID: 1

Total entries displayed: 1
"#;

    #[test]
    fn parses_nxos_lldp_with_its_different_labels() {
        let all = parse_lldp_detail(NXOS);
        assert_eq!(all.len(), 1, "{all:?}");
        let n = &all[0];
        assert_eq!(n.short_name, "N9K-LEAF-2");
        assert_eq!(n.local_interface.as_deref(), Some("Eth1/2"));
        assert_eq!(n.remote_interface.as_deref(), Some("Ethernet1/1"));
        assert_eq!(n.address(), Some("10.2.2.5"));
        // Bridge and Router: a switch that also routes is still a switch.
        assert_eq!(n.class, DeviceClass::Switch);
    }

    #[test]
    fn parses_a_third_party_switch_cdp_would_have_missed() {
        // The reason LLDP is here at all: an Aruba switch is invisible to CDP.
        let all = parse_lldp_detail(IOS);
        let n = &all[0];
        assert_eq!(n.device_id, "ARUBA-SW-01");
        assert_eq!(n.local_interface.as_deref(), Some("Gi1/0/12"));
        assert_eq!(n.discovered_by, Protocol::Lldp);
        assert_eq!(n.addresses[0].ip, "10.20.30.40");
        assert!(n.addresses[0].is_management, "LLDP says so explicitly");
    }

    #[test]
    fn the_readable_port_beats_the_mac_address() {
        // "Port id" is a MAC on many platforms; the description is the port a
        // human recognises, and it is what belongs on a link label.
        let n = &parse_lldp_detail(IOS)[0];
        assert_eq!(n.remote_interface.as_deref(), Some("GigabitEthernet1/0/1"));
    }

    #[test]
    fn falls_back_to_port_id_when_there_is_no_description() {
        let text = "\
------------------------------------------------
Local Intf: Gi1/0/3
Chassis id: aabb.ccdd.eeff
Port id: xe-0/0/1
System Name: JUNIPER-1
";
        let n = &parse_lldp_detail(text)[0];
        assert_eq!(n.remote_interface.as_deref(), Some("xe-0/0/1"));
    }

    #[test]
    fn letter_capabilities_classify_correctly() {
        let all = parse_lldp_detail(IOS);
        // B,R on an Aruba switch.
        assert_eq!(all[0].class, DeviceClass::Switch);
        // B,T is a phone, and must not be classified as a switch because it
        // also bridges — a phone with a PC port does.
        assert_eq!(all[1].class, DeviceClass::Phone);
    }

    #[test]
    fn the_description_stops_at_the_next_field() {
        let n = &parse_lldp_detail(IOS)[0];
        let d = n.version.as_deref().unwrap();
        assert!(d.starts_with("ArubaOS-CX"));
        assert!(!d.contains("Time remaining"), "description leaked: {d}");
    }

    #[test]
    fn a_chassis_id_stands_in_for_a_missing_system_name() {
        let text = "\
------------------------------------------------
Local Intf: Gi1/0/9
Chassis id: 00de.ad00.beef
Port id: 1
";
        let n = &parse_lldp_detail(text)[0];
        assert_eq!(n.device_id, "00de.ad00.beef");
    }

    /// A Catalyst's entry for a Juniper EX that advertises no management
    /// address, from a real switch with every value replaced by a
    /// documentation one. Its chassis MAC and the MAC its frames came from
    /// are the two keys left to find its address by.
    const JUNIPER_WITHOUT_ADDRESS: &str = "\
------------------------------------------------
Local Intf: Te1/0/9
Chassis id: 0200.5e00.532a
Port id: 610
Port Description: xe-0/1/0
System Name: ex-sw-01

System Description:
Juniper Networks, Inc. ex2300-48t Ethernet Switch, kernel JUNOS 18.1R3.3, Build date: 2019-01-01 00:00:00 UTC Copyright (c) 1996-2019 Juniper Networks, Inc.

Time remaining: 101 seconds
System Capabilities: B,R
Enabled Capabilities: B,R
Management Addresses - not advertised
Auto Negotiation - not supported
Physical media capabilities - not advertised
Media Attachment Unit type - not advertised
Vlan ID: - not advertised

Peer Source MAC: 0200.5e00.53f7

Total entries displayed: 1
";

    #[test]
    fn a_neighbour_with_no_address_keeps_both_its_macs() {
        let all = parse_lldp_detail(JUNIPER_WITHOUT_ADDRESS);
        assert_eq!(all.len(), 1);
        let n = &all[0];
        assert_eq!(n.short_name, "ex-sw-01");
        assert!(n.addresses.is_empty(), "{:?}", n.addresses);
        assert_eq!(n.chassis_id.as_deref(), Some("0200.5e00.532a"));
        assert_eq!(n.peer_mac.as_deref(), Some("0200.5e00.53f7"));
        assert_eq!(n.local_interface.as_deref(), Some("Te1/0/9"));
        assert_eq!(n.remote_interface.as_deref(), Some("xe-0/1/0"));
    }

    /// A Catalyst's entry for a workstation that speaks LLDP-MED and
    /// advertises next to nothing else: no system name, no capabilities, no
    /// port description, and its own MAC as its port ID.
    const MED_ENDPOINT: &str = "\
------------------------------------------------
Local Intf: Gi0/7
Chassis id: DESK-PC-07
Port id: 025e.0000.0007
Port Description - not advertised
System Name - not advertised
System Description - not advertised

Time remaining: 3253 seconds
System Capabilities - not advertised
Enabled Capabilities - not advertised
Management Addresses - not advertised
Auto Negotiation - supported, enabled
Physical media capabilities:
    1000baseT(FD)
Media Attachment Unit type - not advertised
Vlan ID: - not advertised

MED Information:

    MED Codes:
          (NP) Network Policy, (LI) Location Identification
          (PS) Power Source Entity, (PD) Power Device
          (IN) Inventory

    Inventory information - not advertised
    Capabilities: 
    Device type: Endpoint Class I
    Network Policies - not advertised
    Power requirements - not advertised
    Location - not advertised

Total entries displayed: 1
";

    #[test]
    fn an_lldp_med_endpoint_is_an_endpoint_and_its_mac_is_not_a_port_name() {
        let all = parse_lldp_detail(MED_ENDPOINT);
        assert_eq!(all.len(), 1, "{all:?}");
        let n = &all[0];
        assert_eq!(n.short_name, "DESK-PC-07");
        assert_eq!(n.class, DeviceClass::Endpoint, "it said what it is");
        assert_eq!(n.remote_interface, None, "a MAC is not a port's name");
        assert_eq!(
            n.peer_mac.as_deref(),
            Some("025e.0000.0007"),
            "kept, as what an ARP table knows it by"
        );
        assert!(n.capabilities.is_empty(), "{:?}", n.capabilities);
    }

    /// A Catalyst 9000 access stack on IOS-XE 17, reconstructed from
    /// public output; sources in `reconstructed/catalyst9000/README.md`.
    const CATALYST_9000: &str =
        include_str!("../reconstructed/catalyst9000/show_lldp_neighbors_detail.txt");

    #[test]
    fn reads_a_catalyst_9000_on_ios_xe_17() {
        let all = parse_lldp_detail(CATALYST_9000);
        assert_eq!(all.len(), 4, "{all:#?}");

        let b = &all[0];
        assert_eq!(b.short_name, "C9K-CORE-B");
        assert_eq!(b.local_interface.as_deref(), Some("Twe1/1/1"));
        assert_eq!(b.class, DeviceClass::Switch);
        assert_eq!(b.address(), Some("192.0.2.12"));
        assert_eq!(b.chassis_id.as_deref(), Some("0200.5e00.5300"));
        // Straight after `Vlan ID`, with no blank line between.
        assert_eq!(b.peer_mac.as_deref(), Some("0200.5e00.5301"));
        assert_eq!(
            b.version.as_deref(),
            Some("Cisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_IOSXE), Version 17.9.4, RELEASE SOFTWARE (fc5)")
        );

        assert_eq!(all[1].local_interface.as_deref(), Some("Twe2/1/1"));
        assert_eq!(all[3].local_interface.as_deref(), Some("Tw1/0/13"));
        assert_eq!(all[3].class, DeviceClass::Switch);
    }

    #[test]
    fn a_port_id_that_names_the_port_beats_the_ports_description() {
        // IOS-XE sends a described port's description as its Port
        // Description: the far port is the port id, not that text.
        let all = parse_lldp_detail(CATALYST_9000);
        assert_eq!(all[0].remote_interface.as_deref(), Some("Twe1/0/1"));
        assert_eq!(all[1].remote_interface.as_deref(), Some("Twe1/0/2"));
        assert_eq!(all[2].remote_interface.as_deref(), Some("Te0/1/0"));
    }

    #[test]
    fn a_catalyst_9800_over_lldp_is_a_wireless_controller() {
        // It advertises Bridge and Router like a layer-3 switch; its
        // banner names the controller.
        let wlc = &parse_lldp_detail(CATALYST_9000)[2];
        assert_eq!(wlc.short_name, "C9K-WLC-1");
        assert_eq!(wlc.platform.as_deref(), Some("C9800"));
        assert_eq!(wlc.class, DeviceClass::WirelessController);
        // The virtual one, by the banner a real capture carries.
        let cl = "\
------------------------------------------------
Local Intf: Te1/0/47
Chassis id: 0200.5e00.5341
Port id: Gi1
Port Description: GigabitEthernet1
System Name: wlc-cl

System Description:
Cisco IOS Software [IOSXE], C9800-CL Software (C9800-CL-K9_IOSXE), Version 17.15.6, RELEASE SOFTWARE (fc2)

Time remaining: 95 seconds
System Capabilities: B,R
Enabled Capabilities: R
";
        assert_eq!(
            parse_lldp_detail(cl)[0].class,
            DeviceClass::WirelessController
        );
    }

    #[test]
    fn the_totals_line_is_not_an_entry() {
        assert_eq!(parse_lldp_detail(IOS).len(), 2);
    }

    #[test]
    fn garbage_yields_no_neighbours() {
        assert!(parse_lldp_detail("").is_empty());
        assert!(parse_lldp_detail("% LLDP is not enabled").is_empty());
    }
}
