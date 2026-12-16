//! The one table that maps a device's platform to each source's naming.
//!
//! `aliases` are the names the rest of the application uses for it: the
//! discovery catalog's OS names (`cisco_ios`, `fortios`, `panos`, `aoscx`
//! …) and Diagnose's (`fortinet`, `paloalto_panos` …). The NVD CPE
//! vendor and product of each were confirmed against NVD's CPE dictionary.

use crate::version;

#[derive(Debug, PartialEq, Eq)]
pub struct Platform {
    /// This crate's own name for it.
    pub id: &'static str,
    pub label: &'static str,
    pub aliases: &'static [&'static str],
    /// The platform the built-in dataset files it under.
    pub builtin: Option<&'static str>,
    /// Cisco openVuln's OS type.
    pub cisco: Option<&'static str>,
    /// NVD's CPE prefix, part through product (`cpe:2.3:o:cisco:ios_xe`).
    pub nvd: Option<&'static str>,
    /// Palo Alto Networks' own advisories cover it.
    pub paloalto: bool,
}

const fn p(
    id: &'static str,
    label: &'static str,
    aliases: &'static [&'static str],
    builtin: Option<&'static str>,
    cisco: Option<&'static str>,
    nvd: Option<&'static str>,
    paloalto: bool,
) -> Platform {
    Platform {
        id,
        label,
        aliases,
        builtin,
        cisco,
        nvd,
        paloalto,
    }
}

pub static PLATFORMS: &[Platform] = &[
    p(
        "cisco_ios",
        "Cisco IOS",
        &["cisco_ios", "ios"],
        Some("cisco_ios"),
        Some("ios"),
        Some("cpe:2.3:o:cisco:ios"),
        false,
    ),
    p(
        "cisco_xe",
        "Cisco IOS XE",
        &["cisco_xe", "cisco_iosxe", "ios_xe", "iosxe"],
        Some("cisco_ios"),
        Some("iosxe"),
        Some("cpe:2.3:o:cisco:ios_xe"),
        false,
    ),
    p(
        "cisco_nxos",
        "Cisco NX-OS",
        &["cisco_nxos", "nxos", "nx-os"],
        Some("cisco_nxos"),
        Some("nxos"),
        Some("cpe:2.3:o:cisco:nx-os"),
        false,
    ),
    p(
        "cisco_asa",
        "Cisco ASA",
        &["cisco_asa", "asa"],
        Some("cisco_asa"),
        Some("asa"),
        Some("cpe:2.3:a:cisco:adaptive_security_appliance_software"),
        false,
    ),
    p(
        "cisco_ftd",
        "Cisco Firepower Threat Defense",
        &["cisco_ftd", "ftd"],
        None,
        Some("ftd"),
        Some("cpe:2.3:a:cisco:firepower_threat_defense"),
        false,
    ),
    p(
        "cisco_fmc",
        "Cisco Firepower Management Center",
        &["cisco_fmc", "fmc"],
        None,
        Some("fmc"),
        Some("cpe:2.3:a:cisco:firepower_management_center"),
        false,
    ),
    p(
        "cisco_iosxr",
        "Cisco IOS XR",
        &["cisco_iosxr", "cisco_xr", "iosxr"],
        None,
        None,
        None,
        false,
    ),
    p(
        "fortios",
        "Fortinet FortiOS",
        &["fortios", "fortinet", "fortinet_fortios"],
        Some("fortinet"),
        None,
        Some("cpe:2.3:o:fortinet:fortios"),
        false,
    ),
    p(
        "panos",
        "Palo Alto Networks PAN-OS",
        &["panos", "paloalto_panos", "pan-os"],
        Some("paloalto_panos"),
        None,
        Some("cpe:2.3:o:paloaltonetworks:pan-os"),
        true,
    ),
    p(
        "junos",
        "Juniper Junos OS",
        &["juniper_junos", "junos", "juniper"],
        Some("juniper_junos"),
        None,
        Some("cpe:2.3:o:juniper:junos"),
        false,
    ),
    p(
        "aoscx",
        "HPE Aruba Networking AOS-CX",
        &["aoscx", "aruba_aoscx", "aruba_os_cx", "arubaos-cx"],
        None,
        None,
        Some("cpe:2.3:o:hpe:arubaos-cx"),
        false,
    ),
    p(
        "aoss",
        "HPE Aruba Networking AOS-S",
        &[
            "aoss",
            "aruba_aoss",
            "aruba_procurve",
            "hp_procurve",
            "arubaos-switch",
        ],
        None,
        None,
        Some("cpe:2.3:o:hpe:arubaos-switch"),
        false,
    ),
    p(
        "aruba_os",
        "HPE Aruba Networking ArubaOS",
        &["aruba_os", "arubaos", "aruba_osswitch_controller"],
        None,
        None,
        Some("cpe:2.3:o:arubanetworks:arubaos"),
        false,
    ),
    p(
        "arista_eos",
        "Arista EOS",
        &["arista_eos", "eos"],
        None,
        None,
        Some("cpe:2.3:o:arista:eos"),
        false,
    ),
];

pub fn by_id(id: &str) -> Option<&'static Platform> {
    PLATFORMS.iter().find(|p| p.id == id)
}

fn by_alias(name: &str) -> Option<&'static Platform> {
    let n = name.trim().to_ascii_lowercase();
    PLATFORMS
        .iter()
        .find(|p| p.id == n || p.aliases.contains(&n.as_str()))
}

/// The platform of a device: the name given where it is one of the
/// table's, else what its vendor, model and software say. Cisco's IOS
/// name covers IOS XE too; the version's numbering tells them apart.
pub fn identify(
    given: Option<&str>,
    vendor: &str,
    model: &str,
    software: &str,
    version: Option<&str>,
) -> Option<&'static Platform> {
    let xe_or_ios = |p: &'static Platform| -> &'static Platform {
        if p.id == "cisco_ios" && version.is_some_and(version::is_ios_xe) {
            by_id("cisco_xe").unwrap_or(p)
        } else {
            p
        }
    };
    if let Some(p) = given.filter(|g| !g.trim().is_empty()).and_then(by_alias) {
        return Some(xe_or_ios(p));
    }
    let text = format!("{vendor} {model} {software}").to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let model_l = model.trim().to_ascii_lowercase();
    let vendor_l = vendor.trim().to_ascii_lowercase();
    let id = if has(&["ios-xe", "ios xe", "iosxe"]) {
        "cisco_xe"
    } else if has(&["ios xr", "ios-xr", "iosxr"]) {
        "cisco_iosxr"
    } else if has(&["nx-os", "nxos"]) {
        "cisco_nxos"
    } else if has(&["adaptive security appliance"])
        || (vendor_l.contains("cisco") && model_l.starts_with("asa"))
    {
        "cisco_asa"
    } else if has(&["firepower threat defense", "secure firewall threat defense"]) {
        "cisco_ftd"
    } else if has(&[
        "firepower management center",
        "secure firewall management center",
    ]) {
        "cisco_fmc"
    } else if has(&["cisco ios", "ios software", "ios (tm)"]) {
        "cisco_ios"
    } else if has(&["fortios", "fortigate"]) || vendor_l.contains("fortinet") {
        "fortios"
    } else if has(&["pan-os", "palo alto"]) {
        "panos"
    } else if has(&["junos"]) || vendor_l.contains("juniper") {
        "junos"
    } else if has(&["arubaos-cx", "aos-cx", "aruba os-cx"]) {
        "aoscx"
    } else if has(&["arubaos-switch", "aos-s ", "procurve"]) {
        "aoss"
    } else if has(&["arubaos"]) {
        "aruba_os"
    } else if has(&["arista"]) {
        "arista_eos"
    } else {
        return None;
    };
    by_id(id).map(xe_or_ios)
}
