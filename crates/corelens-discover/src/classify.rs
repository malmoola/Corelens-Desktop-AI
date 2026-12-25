//! Deciding what kind of device something is.
//!
//! Three signals, in decreasing order of trust:
//!
//! 1. The platform string. `AIR-CAP2702I` is an access point and nothing else.
//!    This is the strongest signal when it matches, and it is how the Python
//!    crawler decided what to skip.
//! 2. Advertised capabilities. CDP and LLDP both carry these, and a device
//!    that claims Router or Switch usually is one. Weaker than the platform
//!    because a wireless controller claims Switch, and an access point in
//!    bridge mode claims Trans-Bridge.
//! 3. The version or system description, as a last resort for platforms whose
//!    model string says nothing useful.
//!
//! Getting this wrong is not fatal — it changes an icon and whether a device
//! passes a filter — but getting it wrong *consistently* makes the filter
//! useless, so each rule below is anchored to a real product family.

use crate::types::DeviceClass;

/// `C9` then a digit 2–6 then two more digits, as a word: the Catalyst
/// 9200–9600 model numbers, whatever follows.
fn catalyst_9000_model(s: &str) -> bool {
    s.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
        let b = w.as_bytes();
        b.len() >= 5
            && b[0] == b'C'
            && b[1] == b'9'
            && (b'2'..=b'6').contains(&b[2])
            && b[3].is_ascii_digit()
            && b[4].is_ascii_digit()
    })
}

/// Cisco's branch routers by their model numbers, which no family name
/// above holds: `CISCO2811`, `CISCO 3825` (as CDP writes it), `C891F-K9`,
/// `C1111-8P`, `C3945`, or the number alone where that is the whole of what
/// a version line says (`1841`).
/// Many have switch ports beside their own, so nothing else tells them from
/// a switch. The numbers are those of Cisco's data sheets; none is a
/// Catalyst's (`C2960`, `C3650`).
fn cisco_branch_router(s: &str) -> bool {
    const NUMBERS: [u16; 86] = [
        812, 819, 826, 827, 828, 831, 836, 837, 841, 851, 857, 861, 867, 871, 876, 877, 878, 881,
        886, 887, 888, 891, 892, 896, 897, 898, 899, 921, 926, 927, 931, 1101, 1109, 1111, 1112,
        1113, 1116, 1117, 1118, 1121, 1126, 1127, 1128, 1131, 1161, 1711, 1712, 1721, 1751, 1760,
        1801, 1802, 1803, 1811, 1812, 1841, 1861, 1921, 1941, 2610, 2611, 2620, 2621, 2650, 2651,
        2691, 2801, 2811, 2821, 2851, 2901, 2911, 2921, 2951, 3620, 3640, 3725, 3745, 3825, 3845,
        3925, 3945, 7204, 7206, 7301, 7304,
    ];
    let numbered = |rest: &str| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().is_ok_and(|n: u16| NUMBERS.contains(&n))
    };
    let words: Vec<&str> = s
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    numbered(s) && s.chars().all(|c| c.is_ascii_digit())
        || words.windows(2).any(|w| w[0] == "CISCO" && numbered(w[1]))
        || words.iter().any(|w| {
            w.strip_prefix("CISCO")
                .or_else(|| w.strip_prefix('C'))
                .is_some_and(numbered)
        })
}

/// Classifies a device from whatever the neighbour protocol advertised.
///
/// `capabilities` are the raw words: CDP's "Router Switch IGMP", or LLDP's
/// "Bridge Router" / "W" / "Station Only" depending on how the platform
/// renders them.
pub fn classify(
    platform: Option<&str>,
    capabilities: &[String],
    version: Option<&str>,
) -> DeviceClass {
    let platform_up = platform.unwrap_or("").to_ascii_uppercase();
    let version_up = version.unwrap_or("").to_ascii_uppercase();

    if let Some(c) = from_platform(&platform_up) {
        return c;
    }
    // A UniFi OS gateway advertises Bridge and Router like a layer-3
    // switch; its kernel says what it is, and that outranks the bits.
    if version_up.contains("UI-ALPINE") {
        return DeviceClass::Firewall;
    }
    if let Some(c) = from_capabilities(capabilities) {
        return c;
    }
    if let Some(c) = from_platform(&version_up) {
        return c;
    }
    DeviceClass::Unknown
}

/// Model-string rules, most specific first. Order matters: `AIR-CT5520` is a
/// wireless controller, but it also starts with `AIR-`, so controllers are
/// tested before access points.
fn from_platform(s: &str) -> Option<DeviceClass> {
    if s.is_empty() {
        return None;
    }

    // Wireless controllers, before the AIR- access point rule below.
    // Aruba's controllers by their model numbers.
    const WLC: [&str; 10] = [
        "AIR-CT", "C9800", "AIRCT", "WLC", "VWLC", "WISM", "ARUBA70", "ARUBA72", "ARUBA90",
        "ARUBA92",
    ];
    if WLC.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::WirelessController);
    }

    // Access points. The non-Cisco names are here because a real network has
    // them and CDP reports their platform verbatim: a FortiAP advertises
    // "Capabilities: Switch Host", so without the model rule it classifies as a
    // switch and the crawler tries to log into an access point.
    const AP: [&str; 13] = [
        "AIR-",
        "AIR ",
        "C9105",
        "C9115",
        "C9120",
        "C9130",
        "FORTIAP",
        "UAP-",
        "MERAKI MR",
        "IAP-",
        "AP-U",
        // MikroTik's cAP and wAP boards.
        "RBCAP",
        "RBWAP",
    ];
    if AP.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::AccessPoint);
    }

    // Firewalls. FPR is Firepower; ASA covers the 5500 series.
    // Juniper's SRX; A Check Point gateway names itself by
    // its appliance number and the word.
    const FW: [&str; 11] = [
        // Huawei's and Ubiquiti's security gateways.
        "USG",
        "ASA",
        "FPR",
        "FIREPOWER",
        "PALO ALTO",
        "PA-",
        "FORTIGATE",
        "SONICWALL",
        "SRX",
        "CHECK POINT",
        "CHECKPOINT",
    ];
    if FW.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::Firewall);
    }
    // A UniFi OS gateway — a UDM-SE describes itself as
    // Debian on Ubiquiti's `ui-alpine` kernel; the models say it too.
    if s.contains("UI-ALPINE")
        || ["UDM-", "UDM PRO", "UXG-", "UDR"]
            .iter()
            .any(|p| s.starts_with(p) || s.contains(&format!(" {p}")))
    {
        return Some(DeviceClass::Firewall);
    }

    // Phones. SEP is the MAC-derived device ID Cisco phones use — as the
    // whole name, `SEP` and twelve hex digits. Anywhere in a string
    // it was a kernel built in September ("SMP Wed Sep 30").
    const PHONE: [&str; 4] = ["IP PHONE", "CP-", "TELEPRESENCE", "DX80"];
    let sep_name = s.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
        w.len() == 15 && w.starts_with("SEP") && w[3..].chars().all(|c| c.is_ascii_hexdigit())
    });
    if sep_name || PHONE.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::Phone);
    }

    // Cameras.
    const CAMERA: [&str; 3] = ["CIVS-", "IPCAMERA", "AXIS"];
    if CAMERA.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::Camera);
    }

    const PRINTER: [&str; 4] = ["JETDIRECT", "LASERJET", "PRINTER", "KYOCERA"];
    if PRINTER.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::Printer);
    }

    // Routers. ISR/ASR/CSR are router families; "CISCO29" style covers the
    // older bare-numeric platform strings.
    const ROUTER: [&str; 8] = [
        "ISR", "ASR", "CSR", "C8000", "C8200", "C8300", "CISCO19", "CISCO29",
    ];
    if ROUTER.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::Router);
    }

    if cisco_branch_router(s) {
        return Some(DeviceClass::Router);
    }

    // Switches. Catalyst, Nexus, and the WS- Catalyst prefix.
    const SWITCH: [&str; 30] = [
        // And the Catalyst 9600 core (`C9606R`, `C9600X-…`,
        // `C9600-LC-…`), which drew as Unknown on a real estate.
        "WS-C",
        "C9200",
        "C9300",
        "C9400",
        "C9500",
        "C9600",
        "C9606",
        "N9K",
        "N5K",
        "N7K",
        // Seen on a real network: Fortinet and Ubiquiti switches, which
        // advertise a bare Bridge capability and would otherwise be Unknown.
        "FORTISWITCH",
        "UBNT-US",
        "USW-",
        // Older Catalyst families, which name themselves by number rather than
        // with a WS- prefix in a version banner. A real C2960CX classified as
        // Unknown without these.
        "C2960",
        "C3560",
        "C3650",
        "C3750",
        "C3850",
        "C1000",
        "CBS350",
        // Juniper's switches, by their model prefixes.
        "EX2300",
        "EX3400",
        "EX4",
        "EX9",
        "QFX",
        // Arista's, and its virtual one.
        "DCS-",
        "CCS-",
        "VEOS",
        // An Aruba CX product name ends in HPE's abbreviation —
        // "JL727A 6200F 48G CL4 4SFP+370W Swch", from a real 6200F.
        " SWCH",
        // And its LLDP description is "HPE ANW JL727A  ML.10.18.1002"
        // (HPE Aruba Networking), seen from an SN2010.
        "HPE ANW",
    ];
    if SWITCH.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::Switch);
    }
    // A Catalyst 9000 by the shape of its model number — `C9410R`,
    // `C9404R`, `C9407R` — which the family names above do not contain. A
    // real estate's thirty-eight 9400 chassis were Unknown for it. After
    // the controller (C9800) and access point (C91xx) rules.
    if catalyst_9000_model(s) {
        return Some(DeviceClass::Switch);
    }
    // MikroTik's Cloud Router Switch and Cloud Smart Switch (`CRS326-…`,
    // `CSS610-…`) run what its routers run; the board says which it is.
    // `CRS-1` is another maker's router: a digit must follow at once.
    if s.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
        w.strip_prefix("CRS")
            .or_else(|| w.strip_prefix("CSS"))
            .is_some_and(|n| n.len() >= 3 && n.starts_with(|c: char| c.is_ascii_digit()))
    }) {
        return Some(DeviceClass::Switch);
    }
    // Dell, campus and data centre. Written as whole model prefixes
    // rather than "starts with S or Z", because an estate full of PowerEdge
    // would otherwise fill the diagram with switches: `R740` is a server.
    const DELL: [&str; 10] = [
        // Data centre: S-series leaves, Z-series spines, the MX blade fabric.
        "S4048", "S4128", "S4148", "S5212", "S5248", "S5232", "Z9100", "Z9432", "MX9116", "MX5108",
    ];
    if DELL.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::Switch);
    }
    // Campus: the N-series and the PowerConnect it replaced. `N` and three
    // digits, so a hostname like "N1" cannot match.
    if s.contains("POWERCONNECT")
        || s.contains("FORCE10")
        // `get`, not an index: the string is a neighbour's own, and a letter
        // wider than a byte there would put the cut inside it.
        || (s.starts_with('N') && s.get(1..5).is_some_and(|d| d.chars().all(|c| c.is_ascii_digit())))
    {
        return Some(DeviceClass::Switch);
    }

    // "Nexus" and "Catalyst" spelled out, as NX-OS version strings do.
    if s.contains("NEXUS") || s.contains("CATALYST") {
        return Some(DeviceClass::Switch);
    }
    // Systems that run on one kind of box, by their own names: what lldpd
    // sends of a Cumulus or a SONiC switch, a Vyatta or a Viptela router;
    // and Extreme's and Ruckus's switches, in their system descriptions.
    if s.contains("CUMULUS LINUX")
        || s.contains("SONIC SOFTWARE")
        || s.contains("EXTREMEXOS")
        || s.contains("RUCKUS ICX")
    {
        return Some(DeviceClass::Switch);
    }
    if ["VYOS", "EDGEOS", "EDGEROUTER", "VEDGE"]
        .iter()
        .any(|p| s.contains(p))
    {
        return Some(DeviceClass::Router);
    }
    // A model that says what it is. Every rule above is a family
    // prefix, and an estate has families nobody here has heard of — the
    // model `Aruba JL322A 2930M-48G-PoE+ Switch` matched none of them and
    // was drawn as a generic box. Last, so everything specific still wins: a
    // FortiAP saying "Switch" is an access point, and stays one.
    //
    // A whole word, so "switchboard" is not a switch.
    if s.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == "SWITCH")
    {
        return Some(DeviceClass::Switch);
    }
    // A server says which Linux it is: lldpd sends the distribution's name
    // and the kernel. Below everything else, since a switch's or a
    // gateway's system is built on one of these and names itself first; and
    // before the capabilities, since the same lldpd says the server
    // bridges, routes and is a wireless access point all at once.
    const SERVER_SYSTEMS: [&str; 12] = [
        "DEBIAN GNU/LINUX",
        "UBUNTU",
        "RED HAT ENTERPRISE LINUX",
        "CENTOS",
        "ROCKY LINUX",
        "ALMALINUX",
        "FEDORA",
        "SUSE LINUX",
        "ORACLE LINUX",
        "PROXMOX",
        "VMWARE ESX",
        "WINDOWS SERVER",
    ];
    if SERVER_SYSTEMS.iter().any(|p| s.contains(p)) {
        return Some(DeviceClass::Server);
    }

    None
}

/// Capability rules. CDP words are spelled out; LLDP is either spelled out or
/// reduced to single letters (`R` router, `B` bridge, `W` WLAN AP, `T`
/// telephone, `S` station), depending on the platform.
fn from_capabilities(caps: &[String]) -> Option<DeviceClass> {
    let has = |want: &str| caps.iter().any(|c| c.eq_ignore_ascii_case(want));

    // Checked before Bridge/Switch: an access point advertises both.
    if has("Phone") || has("Telephone") || has("T") {
        return Some(DeviceClass::Phone);
    }
    if has("WLAN Access Point") || has("WLAN-Access-Point") || has("W") {
        return Some(DeviceClass::AccessPoint);
    }
    // Bridging before routing, deliberately. A device that does both is a
    // layer-3 switch far more often than it is a router — every Nexus and
    // every Aruba CX advertises Bridge and Router together — and drawing a
    // rack of leaf switches as routers is misleading. A real router advertises
    // routing without bridging.
    if has("Switch") || has("Bridge") || has("B") {
        return Some(DeviceClass::Switch);
    }
    if has("Router") || has("R") {
        return Some(DeviceClass::Router);
    }
    // A device that only bridges is an access point or a media converter far
    // more often than it is a switch.
    if has("Trans-Bridge") {
        return Some(DeviceClass::AccessPoint);
    }
    // "Station Only" is LLDP for "I am an endpoint".
    if has("Station Only") || has("Station") || has("S") {
        return Some(DeviceClass::Endpoint);
    }
    if has("Host") {
        return Some(DeviceClass::Endpoint);
    }
    None
}

/// What a row of a device list says a device is.
///
/// A firewall keeps a list of what it has seen on its networks, each with a
/// type and an operating system it worked out from the traffic. `platform`
/// is the model or family where the list gives one, `kind` its type
/// ("Computer", "Printer", "Switch") and `os` the operating system with its
/// version. The platform and type are read as a neighbour's would be, so a
/// switch, a router, a telephone or an access point the list names is one.
/// After that come the types and operating systems such a list gives the
/// things on a network that are not part of it, and the vendor class a
/// DHCP client sent, which a lease list carries where an operating system
/// would stand: `MSFT 5.0` is a Windows machine, `android-dhcp-14` an
/// Android one. Anything else is unknown: the list's guess is not improved
/// on here, and `Linux` alone says nothing, because a switch and an access
/// point run it as a server and a workstation do.
///
/// One judgment for every engine that reads such a list, so the same row
/// is the same kind of device whichever engine read it.
pub fn class_from_device_list(
    platform: Option<&str>,
    kind: Option<&str>,
    os: Option<&str>,
) -> DeviceClass {
    fn given(text: Option<&str>) -> Option<&str> {
        text.map(str::trim).filter(|t| !t.is_empty())
    }
    let (platform, kind, os) = (given(platform), given(kind), given(os));
    // A DHCP vendor class is no software banner and is not read as one:
    // `android-dhcp-14` holds the letters a desk telephone's model starts
    // with.
    const DHCP_VENDOR_CLASS: [&str; 2] = ["MSFT ", "android-dhcp"];
    let vendor_class = os.is_some_and(|os| DHCP_VENDOR_CLASS.iter().any(|p| os.starts_with(p)));
    let words: Vec<String> = kind.into_iter().map(str::to_string).collect();
    let class = classify(platform, &words, os.filter(|_| !vendor_class));
    if class != DeviceClass::Unknown {
        return class;
    }
    match kind.unwrap_or("").to_ascii_lowercase().as_str() {
        "computer" | "laptop" | "game console" | "smart device" | "voice control" => {
            return DeviceClass::Endpoint
        }
        "printer" => return DeviceClass::Printer,
        "server" => return DeviceClass::Server,
        _ => {}
    }
    // As written, case and all: `iOS` is a telephone's, `IOS` a router's.
    const ENDPOINT_OS: [&str; 7] = [
        "Windows", "iOS", "macOS", "Android", "ChromeOS", "Fire OS", "Orbis OS",
    ];
    if vendor_class || os.is_some_and(|os| ENDPOINT_OS.iter().any(|p| os.starts_with(p))) {
        return DeviceClass::Endpoint;
    }
    DeviceClass::Unknown
}

/// What the maker of a network card implies about the device it is in
///
/// **The last resort, and deliberately the weakest signal.** A crawl that logs
/// in learns the platform, the capabilities and the banner. A device it merely
/// *saw* — a MAC on a switch port, an ARP entry, a DHCP lease, a swept host —
/// arrives with a vendor name from the OUI registry and nothing else, and was
/// therefore drawn as `Unknown`. On a real estate that is most of the picture.
///
/// **An OUI names the maker, not the kind**, and that is the whole difficulty.
/// The rule here is to map only where the maker genuinely implies the kind:
///
/// * Apple builds no access switches, so an Apple card on a port is an
///   endpoint and saying so is safe.
/// * **Hewlett Packard builds printers *and* switches**, so it says nothing,
///   and must keep saying nothing however tempting the printer guess is.
/// * A hypervisor's OUI — VMware, Proxmox, Xen, KVM — is a virtual machine,
///   which is a server.
///
/// Everything unmatched returns `None`, which leaves the device Unknown. That
/// is the honest answer and the same refusal made elsewhere: a wrong
/// class is worse than an absent one, because a wrong one is believed.
pub fn class_from_vendor(vendor: &str) -> Option<DeviceClass> {
    let v = vendor.to_ascii_uppercase();
    let has = |needles: &[&str]| needles.iter().any(|n| v.contains(n));

    // Hypervisors: the card belongs to a virtual machine.
    if has(&[
        "VMWARE",
        "PROXMOX",
        "XENSOURCE",
        "QEMU",
        "PARALLELS",
        "NUTANIX",
        "ORACLE VIRTUALBOX",
        "VIRTUALBOX",
    ]) {
        return Some(DeviceClass::Server);
    }
    // Cameras. Each of these makes cameras and essentially nothing else that
    // turns up on an access port.
    if has(&[
        "AXIS COMMUNICATION",
        "HIKVISION",
        "DAHUA",
        "VIVOTEK",
        "MOBOTIX",
        "ARLO",
        "WYZE",
    ]) {
        return Some(DeviceClass::Camera);
    }
    // Printers. Note the absence of Hewlett Packard, Canon and Epson, which
    // all make other things that appear on networks.
    if has(&[
        "LEXMARK",
        "KYOCERA",
        "ZEBRA TECHNOLOGIES",
        "BROTHER INDUSTRIES",
        "RICOH",
        "SATO CORPORATION",
    ]) {
        return Some(DeviceClass::Printer);
    }
    // Desk phones.
    if has(&[
        "POLYCOM",
        "YEALINK",
        "GRANDSTREAM",
        "SNOM",
        "AVAYA",
        "MITEL",
    ]) {
        return Some(DeviceClass::Phone);
    }
    // Personal computers, phones, consoles and the vast middle of the internet
    // of things. None of these makes infrastructure.
    if has(&[
        "APPLE",
        "SAMSUNG",
        "GOOGLE",
        "AMAZON",
        "MICROSOFT",
        "SONY",
        "LG ELECTRONICS",
        "NINTENDO",
        "ROKU",
        "SONOS",
        "RING",
        "NEST LABS",
        "ESPRESSIF",
        "RASPBERRY PI",
        "TUYA",
        "SHENZHEN BILIAN",
        "AZUREWAVE",
        "LITEON",
        "LITE-ON",
        "MURATA",
        "TEXAS INSTRUMENTS",
        "GIGA-BYTE",
        "ASUSTEK",
        "MSI",
        "HUAWEI DEVICE",
        "XIAOMI",
        "ONEPLUS",
        "MOTOROLA MOBILITY",
        "FITBIT",
        "GARMIN",
        "BOSE",
    ]) {
        return Some(DeviceClass::Endpoint);
    }
    // Everything else — including every maker that builds more than one kind
    // of thing — stays unknown on purpose.
    None
}

#[cfg(test)]
mod tests {

    /// Cisco's branch routers name themselves by number, and many have
    /// switch ports. None of the numbers is a Catalyst's or another
    /// maker's switch.
    #[test]
    fn a_cisco_branch_router_is_a_router_by_its_number() {
        use super::classify;
        use crate::types::DeviceClass::*;
        for router in [
            "CISCO2811",
            "CISCO2911/K9",
            "Cisco C891F-K9",
            "C887VA-K9",
            "C1111-8P",
            "CISCO1841",
            "C3945-SPE150/K9",
            "CISCO7206VXR",
            "1841",
            "2811",
            "cisco CISCO3845",
            // As CDP writes the older ones.
            "Cisco 3825",
            "cisco 2811",
            "Cisco 1841",
            // The 900 series, with four switch ports of its own.
            "C921-4P",
            "Cisco C931-4P",
        ] {
            assert_eq!(classify(Some(router), &[], None), Router, "{router}");
        }
        // A router that also says it bridges, as one with a switch module.
        assert_eq!(
            classify(Some("CISCO2811"), &["Router".into(), "Switch".into()], None),
            Router
        );
        let heard = ["Router", "Switch", "IGMP"].map(String::from);
        assert_eq!(classify(Some("Cisco 3825"), &heard, None), Router);
        for switch in [
            "WS-C2960X-24TS-L",
            "C2960CX",
            "C3650-48PS",
            "C3850-24T",
            "C9300-48P",
            "C1000-24T-4G-L",
        ] {
            assert_eq!(classify(Some(switch), &[], None), Switch, "{switch}");
        }
        for other in ["HP 2810-24G", "HPE 1905", "S1941", "AC1811"] {
            assert_ne!(classify(Some(other), &[], None), Router, "{other}");
        }
    }

    /// A device list's row is one kind of device whichever engine read it:
    /// what the list calls network equipment is that, the types and
    /// operating systems of the things that use a network are endpoints,
    /// and what the list could not say stays unknown.
    #[test]
    fn a_device_lists_row_is_judged_one_way() {
        use super::class_from_device_list as judged;
        use crate::types::DeviceClass::*;
        // Named as network equipment, as a neighbour's words would be.
        assert_eq!(
            judged(None, Some("Switch"), Some("Invented OS 7.6")),
            Switch
        );
        assert_eq!(judged(None, Some("Router"), None), Router);
        assert_eq!(judged(None, Some("Phone"), Some("iOS 17.5")), Phone);
        for platform in ["WS-C2960X-48FPD-L", "AIR-AP2802I-B-K9"] {
            assert_eq!(
                judged(Some(platform), None, None),
                super::classify(Some(platform), &[], None),
                "{platform}"
            );
        }
        // The types of the things on a network that are not part of it.
        for kind in [
            "Computer",
            "Laptop",
            "Game Console",
            "Smart Device",
            "Voice Control",
        ] {
            assert_eq!(judged(None, Some(kind), None), Endpoint, "{kind}");
            assert_eq!(judged(None, Some(&kind.to_uppercase()), None), Endpoint);
        }
        assert_eq!(judged(None, Some("Printer"), None), Printer);
        // Their operating systems, as written.
        for os in [
            "Windows 11",
            "iOS",
            "macOS 14",
            "Android 14",
            "ChromeOS",
            "Fire OS 8",
            "Orbis OS",
        ] {
            assert_eq!(judged(None, None, Some(os)), Endpoint, "{os}");
        }
        // `IOS` is a router's and no telephone's, and blank cells say nothing.
        assert_ne!(judged(None, None, Some("IOS")), Endpoint);
        assert_eq!(judged(Some(" "), Some(""), Some("  ")), Unknown);
        // A type or a system the list's guess does not settle.
        assert_eq!(
            judged(None, Some("Home & Office"), Some("Invented OS")),
            Unknown
        );
    }

    /// What a list calls a server is one, a DHCP vendor class names the
    /// system of the machine that sent it, and `Linux` alone settles
    /// nothing: network equipment runs it too.
    #[test]
    fn a_server_a_dhcp_vendor_class_and_linux_alone_are_judged_one_way() {
        use super::class_from_device_list as judged;
        use crate::types::DeviceClass::*;
        assert_eq!(judged(None, Some("Server"), Some("Debian")), Server);
        assert_eq!(judged(None, Some("server"), None), Server);
        assert_eq!(judged(None, None, Some("MSFT 5.0")), Endpoint);
        assert_eq!(judged(None, None, Some("android-dhcp-14")), Endpoint);
        for os in ["Linux", "Linux 5.15", "linux"] {
            assert_eq!(judged(None, None, Some(os)), Unknown, "{os}");
            assert_eq!(judged(None, Some("Network"), Some(os)), Unknown, "{os}");
        }
        // The type still decides where it says something.
        assert_eq!(judged(None, Some("Computer"), Some("Linux")), Endpoint);
        assert_eq!(judged(None, Some("Switch"), Some("Linux")), Switch);
    }

    /// A platform string is whatever a neighbour says it is. One that
    /// starts with `N` and has a letter wider than a byte where the
    /// N-series rule looks for digits is read, not sliced through.
    #[test]
    fn a_platform_with_a_wide_letter_after_n_is_read_without_a_panic() {
        for s in ["N12\u{800}", "N\u{800}123", "N123\u{e9}", "N\u{1F600}"] {
            assert_eq!(super::from_platform(s), None, "{s:?}");
        }
        assert_eq!(
            super::from_platform("N1524P"),
            Some(super::DeviceClass::Switch)
        );
        assert_eq!(
            super::from_platform("N1"),
            None,
            "a short name is not the series"
        );
    }

    /// The last-resort classifier, and the makers it must refuse.
    #[test]
    fn a_hypervisor_oui_is_a_server() {
        for v in [
            "VMware, Inc.",
            "Proxmox Server Solutions GmbH",
            "XenSource, Inc.",
        ] {
            assert_eq!(class_from_vendor(v), Some(DeviceClass::Server), "{v}");
        }
    }

    #[test]
    fn makers_of_one_kind_of_thing_name_that_kind() {
        assert_eq!(
            class_from_vendor("AXIS COMMUNICATIONS AB"),
            Some(DeviceClass::Camera)
        );
        assert_eq!(
            class_from_vendor("Lexmark International"),
            Some(DeviceClass::Printer)
        );
        assert_eq!(class_from_vendor("Polycom"), Some(DeviceClass::Phone));
        assert_eq!(
            class_from_vendor("Apple, Inc."),
            Some(DeviceClass::Endpoint)
        );
        assert_eq!(
            class_from_vendor("Raspberry Pi Foundation"),
            Some(DeviceClass::Endpoint)
        );
    }

    /// The point of the whole exercise: a maker that builds more than one kind
    /// of thing must stay silent. Guessing "printer" from Hewlett Packard puts
    /// a printer glyph on somebody's core switch.
    #[test]
    fn a_maker_of_several_kinds_of_thing_says_nothing() {
        for v in [
            "Hewlett Packard",
            "Hewlett Packard Enterprise",
            "Cisco Systems, Inc",
            "Canon Inc.",
            "Seiko Epson Corporation",
            "Ubiquiti Inc",
            "Netgear",
            "Fortinet, Inc.",
            "Juniper Networks",
            "Dell Inc.",
            "Intel Corporate",
        ] {
            assert_eq!(class_from_vendor(v), None, "{v} must stay unknown");
        }
    }

    #[test]
    fn an_unknown_or_empty_maker_is_not_a_guess() {
        assert_eq!(class_from_vendor(""), None);
        assert_eq!(class_from_vendor("unknown maker"), None);
        assert_eq!(class_from_vendor("Some Company Nobody Has Heard Of"), None);
    }

    #[test]
    fn matching_ignores_case_and_punctuation_around_the_name() {
        assert_eq!(
            class_from_vendor("apple, inc."),
            Some(DeviceClass::Endpoint)
        );
        assert_eq!(class_from_vendor("VMWARE, INC."), Some(DeviceClass::Server));
    }

    use super::*;

    fn caps(words: &str) -> Vec<String> {
        words.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn a_catalyst_is_a_switch() {
        assert_eq!(
            classify(Some("WS-C2960-24TT-L"), &caps("Switch IGMP"), None),
            DeviceClass::Switch
        );
        assert_eq!(
            classify(Some("C9300-48P"), &caps("Router Switch"), None),
            DeviceClass::Switch
        );
    }

    #[test]
    fn a_nexus_is_a_switch_even_though_it_claims_router() {
        // N9Ks advertise Router and Switch. The platform is the stronger
        // signal, and drawing every leaf switch as a router is misleading.
        assert_eq!(
            classify(Some("N9K-C93180YC-EX"), &caps("Router Switch IGMP"), None),
            DeviceClass::Switch
        );
    }

    #[test]
    fn an_isr_is_a_router() {
        assert_eq!(
            classify(
                Some("ISR4331/K9"),
                &caps("Router Source-Route-Bridge"),
                None
            ),
            DeviceClass::Router
        );
    }

    #[test]
    fn an_access_point_is_not_a_switch() {
        // This is the case the Python crawler special-cased, and the one that
        // matters most: APs are numerous and crawling into them is pointless.
        assert_eq!(
            classify(Some("AIR-CAP2702I-E-K9"), &caps("Trans-Bridge"), None),
            DeviceClass::AccessPoint
        );
        assert_eq!(
            classify(
                Some("AIR-AP3802I-B-K9"),
                &caps("Trans-Bridge Source-Route-Bridge"),
                None
            ),
            DeviceClass::AccessPoint
        );
    }

    #[test]
    fn non_cisco_access_points_are_not_switches() {
        // From a real network: a FortiAP advertises "Capabilities: Switch Host"
        // over CDP, so without the model rule the capability guess wins and the
        // crawler tries to log into an access point.
        assert_eq!(
            classify(Some("FortiAP-U431F"), &caps("Switch Host"), None),
            DeviceClass::AccessPoint
        );
        assert_eq!(
            classify(Some("UAP-AC-PRO"), &caps("Bridge"), None),
            DeviceClass::AccessPoint
        );
    }

    #[test]
    fn non_cisco_switches_are_recognised_by_model() {
        // A Ubiquiti switch seen over LLDP advertises only "B".
        assert_eq!(
            classify(Some("UBNT-USL8L"), &caps("B"), None),
            DeviceClass::Switch
        );
        assert_eq!(
            classify(Some("FortiSwitch-124F"), &caps(""), None),
            DeviceClass::Switch
        );
    }

    #[test]
    fn a_wireless_controller_is_not_an_access_point() {
        // AIR-CT5520 starts with AIR-, so ordering decides this one.
        assert_eq!(
            classify(Some("AIR-CT5520-K9"), &caps("Switch"), None),
            DeviceClass::WirelessController
        );
        assert_eq!(
            classify(Some("C9800-40-K9"), &caps("Router Switch"), None),
            DeviceClass::WirelessController
        );
    }

    #[test]
    fn a_phone_is_a_phone_by_platform_or_capability() {
        assert_eq!(
            classify(Some("Cisco IP Phone 8845"), &caps("Host Phone"), None),
            DeviceClass::Phone
        );
        // LLDP-MED from a third-party handset: no useful platform string.
        assert_eq!(
            classify(None, &caps("Telephone Bridge"), None),
            DeviceClass::Phone
        );
    }

    #[test]
    fn firewalls_are_recognised_across_vendors() {
        assert_eq!(
            classify(Some("ASA5525"), &caps(""), None),
            DeviceClass::Firewall
        );
        assert_eq!(
            classify(Some("FPR-2110"), &caps(""), None),
            DeviceClass::Firewall
        );
        assert_eq!(
            classify(Some("PA-3220"), &caps("Router"), None),
            DeviceClass::Firewall
        );
    }

    #[test]
    fn a_device_that_bridges_and_routes_is_a_switch() {
        // Every layer-3 switch advertises both. Calling them routers turns a
        // rack of leaves into a rack of routers on the diagram.
        assert_eq!(
            classify(None, &caps("Bridge Router"), None),
            DeviceClass::Switch
        );
        assert_eq!(classify(None, &caps("B R"), None), DeviceClass::Switch);
        // Routing without bridging is a router.
        assert_eq!(classify(None, &caps("Router"), None), DeviceClass::Router);
        assert_eq!(
            classify(None, &caps("Router Source-Route-Bridge"), None),
            DeviceClass::Router
        );
    }

    #[test]
    fn lldp_single_letter_capabilities_are_understood() {
        // Several platforms render LLDP capabilities as letters.
        assert_eq!(classify(None, &caps("R"), None), DeviceClass::Router);
        assert_eq!(classify(None, &caps("B"), None), DeviceClass::Switch);
        assert_eq!(classify(None, &caps("W"), None), DeviceClass::AccessPoint);
        assert_eq!(classify(None, &caps("T"), None), DeviceClass::Phone);
    }

    #[test]
    fn a_workstation_is_an_endpoint() {
        assert_eq!(
            classify(None, &caps("Station Only"), None),
            DeviceClass::Endpoint
        );
        assert_eq!(classify(None, &caps("Host"), None), DeviceClass::Endpoint);
    }

    #[test]
    fn the_version_string_is_a_last_resort() {
        // Some platforms advertise no model at all.
        assert_eq!(
            classify(
                None,
                &[],
                Some("Cisco Nexus Operating System (NX-OS) Software")
            ),
            DeviceClass::Switch
        );
    }

    #[test]
    fn nothing_useful_yields_unknown_rather_than_a_guess() {
        // A wrong class is worse than an honest one: it makes a filter lie.
        assert_eq!(classify(None, &[], None), DeviceClass::Unknown);
        assert_eq!(
            classify(Some(""), &caps("IGMP"), None),
            DeviceClass::Unknown
        );
    }
    /// A real 2930M reported
    /// `Aruba JL322A 2930M-48G-PoE+ Switch` and was drawn as a generic
    /// device, because every switch rule was a model *prefix* and none of
    /// them was its.
    /// The Catalyst 9600 — a core switch (`C9606R`, `C9600X-*`,
    /// `C9600-LC-*`) — was Unknown, so a core drew as a generic box and a
    /// neighbour of the same model was not followed.
    #[test]
    fn a_catalyst_9400_chassis_is_a_switch() {
        for model in [
            "C9410R",
            "C9404R",
            "C9407R",
            "cisco C9410R (X86) processor",
            "C9300X-48HX",
            "C9200L-24P-4G",
        ] {
            assert_eq!(
                classify(Some(model), &[], None),
                DeviceClass::Switch,
                "{model}"
            );
        }
        // The controller and the access points share the prefix and keep
        // their own kinds.
        assert_eq!(
            classify(Some("C9800-40-K9"), &[], None),
            DeviceClass::WirelessController
        );
        assert_eq!(
            classify(Some("C9120AXI-B"), &[], None),
            DeviceClass::AccessPoint
        );
    }

    #[test]
    fn a_catalyst_9600_is_a_switch() {
        for model in [
            "C9606R",
            "C9600X-LC-32CD",
            "C9600-LC-48YL",
            "cisco C9606R (X86) processor",
        ] {
            assert_eq!(
                classify(Some(model), &[], None),
                DeviceClass::Switch,
                "{model}"
            );
        }
        // The rest of the 9000 range still classifies, and a 9800 is still a controller.
        for (model, class) in [
            ("C9300X-12Y", DeviceClass::Switch),
            ("C9500-48Y4C", DeviceClass::Switch),
            ("C9800-CL", DeviceClass::WirelessController),
        ] {
            assert_eq!(classify(Some(model), &[], None), class, "{model}");
        }
    }

    #[test]
    fn a_model_that_says_switch_is_a_switch() {
        for model in [
            "Aruba JL322A 2930M-48G-PoE+ Switch",
            "Aruba JL693A 2930F-24G-PoE+ Switch",
            "HP 5406Rzl2 Switch",
        ] {
            assert_eq!(
                classify(Some(model), &[], None),
                DeviceClass::Switch,
                "{model}"
            );
        }
    }

    /// A 6200 as an SN2010 hears it over LLDP. With
    /// no capabilities to go on — a CDP-only or capability-less report —
    /// the description alone was Unknown.
    #[test]
    fn an_aruba_cx_described_as_hpe_anw_is_a_switch() {
        assert_eq!(
            classify(None, &[], Some("HPE ANW JL727A  ML.10.18.1002")),
            DeviceClass::Switch
        );
        assert_eq!(
            classify(
                None,
                &caps("Bridge Router"),
                Some("HPE ANW JL727A  ML.10.18.1002")
            ),
            DeviceClass::Switch
        );
    }

    /// A UDM-SE, as an SN2010 heard it over LLDP. Its
    /// kernel's build date says "Sep 30", and `SEP` is a Cisco phone's name.
    #[test]
    fn a_build_date_in_september_is_not_a_phone_and_a_unifi_gateway_is_a_firewall() {
        let udm = "Debian GNU/Linux 13 (trixie) Linux 4.19.152-ui-alpine #4.19.152 SMP Wed Sep 30 07:53:38 CST 2026 aarch64";
        assert_eq!(
            classify(None, &caps("Bridge Router"), Some(udm)),
            DeviceClass::Firewall
        );
        // The collector hands the description over as the platform.
        assert_eq!(
            classify(Some(udm), &caps("Bridge Router"), None),
            DeviceClass::Firewall
        );
        assert_eq!(
            classify(None, &caps("Bridge"), Some("Linux 6.1 SMP Tue Sep 12 2026")),
            DeviceClass::Switch
        );
        assert_eq!(
            classify(Some("SEP00112233AABB"), &[], None),
            DeviceClass::Phone,
            "a Cisco phone's own name still is"
        );
        assert_eq!(
            classify(Some("Cisco IP Phone 8851"), &[], None),
            DeviceClass::Phone
        );
    }

    #[test]
    fn the_word_switch_does_not_outrank_what_a_thing_actually_is() {
        // A FortiAP advertises "Switch" among its capabilities, and plenty of
        // gear has the word in a description. The specific rules run first and
        // must keep winning.
        assert_eq!(
            classify(Some("FortiAP-231F Switch"), &[], None),
            DeviceClass::AccessPoint
        );
        assert_eq!(
            classify(Some("AIR-CT5520 switch"), &[], None),
            DeviceClass::WirelessController
        );
        assert_eq!(
            classify(Some("PA-440 switch"), &[], None),
            DeviceClass::Firewall
        );
        // And a word on its own is not a model.
        assert_eq!(
            classify(Some("switchboard"), &[], None),
            DeviceClass::Unknown
        );
    }
    /// Dell's campus and data-centre lines, which named themselves by
    /// model and matched nothing: an S5248F-ON is a leaf switch and a Z9432F
    /// is a spine, and both drew as generic boxes.
    #[test]
    fn dell_switches_are_switches_campus_and_data_centre_alike() {
        for model in [
            // Data centre: S-series leaves, Z-series spines, MX blade fabric.
            "S4048-ON",
            "S4148F-ON",
            "S5248F-ON",
            "S5232F-ON",
            "Z9100-ON",
            "Z9432F-ON",
            "MX9116n Fabric Switching Engine",
            "MX5108n Ethernet Switch",
            // Campus: N-series and the PowerConnect it replaced.
            "N3048EP-ON",
            "N2048",
            "N1148T-ON",
            "PowerConnect 5548",
            // Force10, which is where the S-series came from.
            "Force10 S4810",
        ] {
            assert_eq!(
                classify(Some(model), &[], None),
                DeviceClass::Switch,
                "{model}"
            );
        }
    }

    #[test]
    fn a_dell_server_is_not_a_dell_switch() {
        // The same estate is full of PowerEdge, and "R740" must not become a
        // switch because it starts with a letter and a number.
        assert_ne!(
            classify(Some("PowerEdge R740"), &[], None),
            DeviceClass::Switch
        );
        assert_ne!(classify(Some("iDRAC9"), &[], None), DeviceClass::Switch);
    }
}
