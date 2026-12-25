//! What kind of device a MAC most likely is, from what was collected.
//!
//! Each piece of evidence votes for a kind with a weight: what the device
//! said about itself (CDP, LLDP, the DHCP vendor class, how it
//! authenticated) is strong; a name that follows a maker's default pattern
//! and a maker that makes one kind of thing are medium; the power a port
//! gives and a maker that makes many kinds of things are weak. The kind with
//! the most weight wins, the confidence says how much there was and whether
//! another kind came close, and every vote is kept as the evidence, so the
//! engineer can see why and overrule it.
//!
//! A maker alone never decides much: Hewlett Packard makes printers, laptops
//! and switches. Such makers give a hint about the operating system at most.

use serde::{Deserialize, Serialize};

use crate::model::Facts;

/// The kinds a rollout or a refresh groups devices by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    IpPhone,
    AccessPoint,
    Camera,
    Printer,
    Workstation,
    Mobile,
    Server,
    Iot,
    BuildingControl,
    AudioVisual,
    Ups,
    NetworkDevice,
    /// Something the port powers, and nothing more is known.
    PoweredDevice,
    Unknown,
}

impl Kind {
    pub const ALL: [Kind; 14] = [
        Kind::IpPhone,
        Kind::AccessPoint,
        Kind::Camera,
        Kind::Printer,
        Kind::Workstation,
        Kind::Mobile,
        Kind::Server,
        Kind::Iot,
        Kind::BuildingControl,
        Kind::AudioVisual,
        Kind::Ups,
        Kind::NetworkDevice,
        Kind::PoweredDevice,
        Kind::Unknown,
    ];

    /// The name a person reads, in the workbook and the AI's answers.
    pub fn label(self) -> &'static str {
        match self {
            Kind::IpPhone => "IP phone",
            Kind::AccessPoint => "Access point",
            Kind::Camera => "Camera",
            Kind::Printer => "Printer",
            Kind::Workstation => "Workstation",
            Kind::Mobile => "Mobile device",
            Kind::Server => "Server or virtual machine",
            Kind::Iot => "IoT device",
            Kind::BuildingControl => "Building system",
            Kind::AudioVisual => "Audio-visual",
            Kind::Ups => "UPS or power",
            Kind::NetworkDevice => "Network device",
            Kind::PoweredDevice => "Powered device",
            Kind::Unknown => "Unknown",
        }
    }

    /// The kind an engineer's own word names, as the label or the id.
    pub fn parse(s: &str) -> Option<Kind> {
        let s = s.trim();
        Kind::ALL
            .into_iter()
            .find(|k| k.label().eq_ignore_ascii_case(s) || k.id().eq_ignore_ascii_case(s))
    }

    /// The id the table, the settings and the AI use.
    pub fn id(self) -> &'static str {
        match self {
            Kind::IpPhone => "ip_phone",
            Kind::AccessPoint => "access_point",
            Kind::Camera => "camera",
            Kind::Printer => "printer",
            Kind::Workstation => "workstation",
            Kind::Mobile => "mobile",
            Kind::Server => "server",
            Kind::Iot => "iot",
            Kind::BuildingControl => "building_control",
            Kind::AudioVisual => "audio_visual",
            Kind::Ups => "ups",
            Kind::NetworkDevice => "network_device",
            Kind::PoweredDevice => "powered_device",
            Kind::Unknown => "unknown",
        }
    }

    /// How an 802.1X/MAB rollout would usually let this kind in.
    pub fn suggested_auth(self) -> &'static str {
        match self {
            Kind::Workstation => "802.1X",
            Kind::Mobile => "802.1X if managed, otherwise guest",
            Kind::IpPhone => "MAB in the voice domain, or 802.1X once the phones have certificates",
            Kind::AccessPoint => "802.1X supplicant on the AP, or MAB",
            Kind::Server => "Leave out of port authentication, or MAB",
            Kind::NetworkDevice => "Leave out (an uplink, not an endpoint)",
            Kind::Camera
            | Kind::Printer
            | Kind::Iot
            | Kind::BuildingControl
            | Kind::AudioVisual
            | Kind::Ups
            | Kind::PoweredDevice => "MAB",
            Kind::Unknown => "Find out what it is before enforcing",
        }
    }

    /// Whether a rollout would let this kind in by its MAC.
    pub fn mab_candidate(self) -> bool {
        self.suggested_auth() == "MAB" || self == Kind::IpPhone
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Unknown,
    Low,
    Medium,
    High,
    /// The engineer said what it is.
    Confirmed,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Confidence::Unknown => "unknown",
            Confidence::Low => "low",
            Confidence::Medium => "medium",
            Confidence::High => "high",
            Confidence::Confirmed => "confirmed",
        }
    }
}

/// One reason, and how much it counts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub kind: Kind,
    /// 3 strong, 2 medium, 1 weak.
    pub weight: u8,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub kind: Kind,
    pub kind_label: &'static str,
    pub confidence: Confidence,
    /// The operating system, where something says: `Windows`, `Android`, `Apple`...
    pub os: String,
    pub evidence: Vec<Evidence>,
    /// Things that matter to the rollout and are not about the kind: a
    /// private MAC, 802.1X already working, a device behind an uncollected switch.
    pub notes: Vec<String>,
    pub suggested_auth: String,
    pub mab_candidate: bool,
    /// The device authenticated with 802.1X in this run.
    pub dot1x_seen: bool,
}

fn has(hay: &str, needle: &str) -> bool {
    hay.to_ascii_lowercase().contains(needle)
}

fn hex_tail(s: &str, prefix: &str, len: usize) -> bool {
    let up = s.to_ascii_uppercase();
    up.starts_with(prefix)
        && up.len() == prefix.len() + len
        && up[prefix.len()..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Makers that make one kind of thing, or nearly.
const MAKERS: &[(&str, Kind, u8)] = &[
    ("axis communications", Kind::Camera, 2),
    ("hikvision", Kind::Camera, 2),
    ("dahua", Kind::Camera, 2),
    ("hanwha", Kind::Camera, 2),
    ("vivotek", Kind::Camera, 2),
    ("avigilon", Kind::Camera, 2),
    ("mobotix", Kind::Camera, 2),
    ("verkada", Kind::Camera, 2),
    ("lexmark", Kind::Printer, 2),
    ("xerox", Kind::Printer, 2),
    ("ricoh", Kind::Printer, 2),
    ("kyocera", Kind::Printer, 2),
    ("brother industries", Kind::Printer, 2),
    ("seiko epson", Kind::Printer, 2),
    ("konica minolta", Kind::Printer, 2),
    ("zebra technologies", Kind::Printer, 2),
    ("toshiba tec", Kind::Printer, 2),
    ("polycom", Kind::IpPhone, 2),
    ("yealink", Kind::IpPhone, 2),
    ("mitel", Kind::IpPhone, 2),
    ("avaya", Kind::IpPhone, 2),
    ("grandstream", Kind::IpPhone, 2),
    ("snom", Kind::IpPhone, 2),
    ("spectralink", Kind::IpPhone, 2),
    ("ruckus", Kind::AccessPoint, 2),
    ("aerohive", Kind::AccessPoint, 2),
    ("ubiquiti", Kind::AccessPoint, 1),
    ("aruba", Kind::AccessPoint, 1),
    ("vmware", Kind::Server, 2),
    ("xensource", Kind::Server, 2),
    ("nutanix", Kind::Server, 2),
    ("super micro", Kind::Server, 1),
    ("supermicro", Kind::Server, 1),
    ("raspberry pi", Kind::Iot, 2),
    ("espressif", Kind::Iot, 2),
    ("tuya", Kind::Iot, 2),
    ("sonos", Kind::Iot, 2),
    ("roku", Kind::Iot, 2),
    ("nest labs", Kind::Iot, 2),
    ("honeywell", Kind::BuildingControl, 1),
    ("johnson controls", Kind::BuildingControl, 2),
    ("schneider electric", Kind::BuildingControl, 1),
    ("tridium", Kind::BuildingControl, 2),
    ("distech", Kind::BuildingControl, 2),
    ("lutron", Kind::BuildingControl, 2),
    ("trane", Kind::BuildingControl, 2),
    ("crestron", Kind::AudioVisual, 2),
    ("extron", Kind::AudioVisual, 2),
    ("biamp", Kind::AudioVisual, 2),
    ("shure", Kind::AudioVisual, 2),
    ("barco", Kind::AudioVisual, 2),
    ("american power conversion", Kind::Ups, 2),
    ("vertiv", Kind::Ups, 2),
    ("liebert", Kind::Ups, 2),
    ("tripp lite", Kind::Ups, 2),
    ("eaton", Kind::Ups, 1),
    ("dell", Kind::Workstation, 1),
    ("lenovo", Kind::Workstation, 1),
    ("intel corporate", Kind::Workstation, 1),
];

/// The kind of device the facts point to, the confidence, and why.
pub fn profile(f: &Facts) -> Profile {
    let mut ev: Vec<Evidence> = Vec::new();
    let mut os = String::new();
    let mut notes: Vec<String> = Vec::new();
    let mut vote = |kind: Kind, weight: u8, reason: String| {
        ev.push(Evidence {
            kind,
            weight,
            reason,
        })
    };

    // What the device announced on its port.
    if let Some(n) = &f.neighbour {
        let proto = if n.protocol.is_empty() {
            "CDP/LLDP".to_string()
        } else {
            n.protocol.to_ascii_uppercase()
        };
        let caps = n.capabilities.join(" ").to_ascii_lowercase();
        let platform = n.platform.trim();
        let desc = n.description.to_ascii_lowercase();
        if caps.contains("phone") || caps.contains("telephone") {
            vote(Kind::IpPhone, 3, format!("{proto} capability: phone"));
        }
        if has(platform, "ip phone")
            || platform.to_ascii_uppercase().starts_with("CP-")
            || platform.to_ascii_uppercase().starts_with("CISCO CP-")
        {
            vote(Kind::IpPhone, 3, format!("{proto} platform: {platform}"));
        }
        let up = platform.to_ascii_uppercase();
        let up = up.trim_start_matches("CISCO ");
        if up.starts_with("AIR-")
            || up.starts_with("C91")
            || up.starts_with("CW91")
            || caps.contains("wlan")
            || desc.contains("access point")
        {
            vote(
                Kind::AccessPoint,
                3,
                format!(
                    "{proto}: {}",
                    if platform.is_empty() {
                        "WLAN access point"
                    } else {
                        platform
                    }
                ),
            );
        } else if caps.contains("trans-bridge") {
            vote(
                Kind::AccessPoint,
                2,
                format!("{proto} capability: Trans-Bridge"),
            );
        }
        if desc.contains("camera") || desc.contains("axis") {
            vote(
                Kind::Camera,
                3,
                format!("{proto} description names a camera"),
            );
        }
        if desc.contains("printer") || desc.contains("jetdirect") {
            vote(
                Kind::Printer,
                3,
                format!("{proto} description names a printer"),
            );
        }
        let network = (caps.contains("router")
            || caps.contains("switch")
            || (caps.contains("bridge") && !caps.contains("trans-bridge")))
            && !caps.contains("phone")
            && !caps.contains("wlan");
        if network {
            vote(
                Kind::NetworkDevice,
                2,
                format!("{proto} capability: {}", n.capabilities.join(", ")),
            );
        }
        if desc.contains("windows") {
            os = "Windows".into();
            vote(
                Kind::Workstation,
                2,
                format!("{proto} description: Windows"),
            );
        }
    }

    // DHCP option 60, as the switch saw it.
    if let Some(class) = f
        .dhcp_class
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let c = class.to_ascii_lowercase();
        if c.starts_with("msft") {
            os = "Windows".into();
            vote(
                Kind::Workstation,
                3,
                format!("DHCP vendor class {class} (Windows)"),
            );
        } else if c.starts_with("android-dhcp") {
            os = "Android".into();
            vote(
                Kind::Mobile,
                3,
                format!("DHCP vendor class {class} (Android)"),
            );
        } else if c.contains("ip phone")
            || c.contains("polycom")
            || c.contains("yealink")
            || c.contains("mitel")
            || c.contains("avaya")
        {
            vote(Kind::IpPhone, 3, format!("DHCP vendor class {class}"));
        } else if c.contains("cisco ap")
            || c.contains("aironet")
            || c.contains("arubaap")
            || c.contains("aruba ap")
        {
            vote(Kind::AccessPoint, 3, format!("DHCP vendor class {class}"));
        } else if c.contains("jetdirect") || c.contains("printer") {
            vote(Kind::Printer, 3, format!("DHCP vendor class {class}"));
        } else if c.contains("axis") {
            vote(Kind::Camera, 3, format!("DHCP vendor class {class}"));
        } else if c.starts_with("udhcp") {
            os = "Embedded Linux".into();
            vote(
                Kind::Iot,
                1,
                format!("DHCP vendor class {class} (embedded Linux)"),
            );
        } else if c.starts_with("dhcpcd") {
            os = "Linux".into();
        }
    }

    // The names it is known by, where they follow a maker's own pattern.
    let names: Vec<(&str, &str)> = [
        (f.dhcp_host.as_deref(), "DHCP host name"),
        (
            f.neighbour.as_ref().map(|n| n.name.as_str()),
            "announced name",
        ),
        (f.dns_name.as_deref(), "DNS name"),
        (f.local_name.as_deref(), "NetBIOS/mDNS name"),
    ]
    .into_iter()
    .filter_map(|(v, src)| v.map(str::trim).filter(|s| !s.is_empty()).map(|v| (v, src)))
    .collect();
    let mut named: Vec<Kind> = Vec::new();
    for (name, src) in names {
        let short = name.split('.').next().unwrap_or(name);
        let lower = short.to_ascii_lowercase();
        let hit: Option<(Kind, u8, &str)> = if hex_tail(short, "SEP", 12) {
            Some((Kind::IpPhone, 3, "Cisco phone naming"))
        } else if (lower.starts_with("desktop-") || lower.starts_with("laptop-"))
            && short.len() == 15
        {
            os = "Windows".into();
            Some((Kind::Workstation, 2, "Windows default name"))
        } else if lower.contains("iphone") || lower.contains("ipad") {
            os = "Apple".into();
            Some((Kind::Mobile, 2, "Apple mobile name"))
        } else if lower.contains("android")
            || lower.contains("galaxy")
            || lower.starts_with("pixel")
        {
            os = "Android".into();
            Some((Kind::Mobile, 2, "Android name"))
        } else if lower.contains("macbook")
            || lower.contains("imac")
            || lower.contains("mac-mini")
            || lower.contains("macmini")
        {
            os = "Apple".into();
            Some((Kind::Workstation, 2, "Mac name"))
        } else if hex_tail(short, "NPI", 6)
            || hex_tail(short, "HP", 6)
            || hex_tail(short, "BRN", 12)
            || hex_tail(short, "BRW", 12)
        {
            Some((Kind::Printer, 2, "printer default name"))
        } else if lower.starts_with("axis-") {
            Some((Kind::Camera, 2, "Axis default name"))
        } else if lower.contains("printer") || lower.contains("mfp") || lower.contains("copier") {
            Some((Kind::Printer, 1, "name"))
        } else if lower.contains("camera")
            || lower.contains("ipcam")
            || lower.starts_with("cam-")
            || lower.starts_with("cam")
                && lower[3..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit() || c == '-' || c == '_')
        {
            Some((Kind::Camera, 1, "name"))
        } else {
            None
        };
        if let Some((kind, weight, why)) = hit {
            // One name pattern counts once, however many places carry the name.
            if !named.contains(&kind) {
                named.push(kind);
                vote(kind, weight, format!("{src} {name} ({why})"));
            }
        }
    }

    // The maker.
    if let Some(v) = f.vendor.as_deref().filter(|v| !v.is_empty()) {
        let lower = v.to_ascii_lowercase();
        if let Some((_, kind, weight)) = MAKERS.iter().find(|(m, _, _)| lower.contains(m)) {
            vote(*kind, *weight, format!("maker {v}"));
        }
        if lower.contains("apple") && os.is_empty() {
            os = "Apple".into();
        }
        if lower.contains("microsoft") && os.is_empty() {
            os = "Windows or Hyper-V".into();
        }
    }

    // The port: its voice VLAN, its power, how it let the device in.
    let voice = f.port_config.as_ref().and_then(|p| p.voice_vlan.clone());
    if let (Some(v), Some(own)) = (voice.as_deref(), f.vlan.as_deref()) {
        if v == own {
            vote(
                Kind::IpPhone,
                2,
                format!("learned in the port's voice VLAN {v}"),
            );
        }
    }
    if f.behind_phone {
        vote(
            Kind::Workstation,
            2,
            "plugged into the phone on its port, outside the voice VLAN".into(),
        );
    }
    let mut dot1x_seen = false;
    if let Some(a) = &f.auth {
        if a.domain.eq_ignore_ascii_case("voice") {
            vote(Kind::IpPhone, 3, "authenticated in the voice domain".into());
        }
        // `Authz Success`, `Authorized`, `Auth Success`; never `Authz Failed`
        // or `Unauthorized`.
        let st = a.status.to_ascii_lowercase();
        let ok =
            st.contains("success") || (st.contains("authorized") && !st.contains("unauthorized"));
        if a.method.eq_ignore_ascii_case("dot1x") && ok {
            dot1x_seen = true;
            notes.push("802.1X already works for it".into());
        } else if a.method.eq_ignore_ascii_case("mab") && ok {
            notes.push("Let in by MAB now".into());
        } else if !a.method.is_empty() || !a.status.is_empty() {
            notes.push(
                format!("Port authentication: {} {}", a.method, a.status)
                    .trim()
                    .to_string(),
            );
        }
    }
    let powered = f
        .power
        .as_ref()
        .is_some_and(|p| p.watts.is_some_and(|w| w > 0.0))
        && !f.behind_phone;
    if let Some(p) = f.power.as_ref().filter(|_| powered) {
        let d = p.device.to_ascii_lowercase();
        if d.contains("phone") || p.device.to_ascii_uppercase().contains("CP-") {
            vote(Kind::IpPhone, 3, format!("PoE device {}", p.device));
        } else if p.device.to_ascii_uppercase().starts_with("AIR-")
            || d.contains(" ap")
            || d.starts_with("ap")
        {
            vote(Kind::AccessPoint, 3, format!("PoE device {}", p.device));
        }
    }

    if f.randomized {
        notes.push("Private (randomized) MAC: it may change, so MAB cannot rely on it".into());
        vote(
            Kind::Mobile,
            1,
            "private MAC, as phones and laptops use".into(),
        );
    }
    if f.port.is_empty() {
        notes.push("Seen behind a switch that was not collected; its port is not known".into());
    }

    // Count the votes.
    let mut totals: Vec<(Kind, u32, u8)> = Vec::new();
    for e in &ev {
        match totals.iter_mut().find(|t| t.0 == e.kind) {
            Some(t) => {
                t.1 += e.weight as u32;
                t.2 = t.2.max(e.weight);
            }
            None => totals.push((e.kind, e.weight as u32, e.weight)),
        }
    }
    totals.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));
    let (mut kind, mut confidence) = match totals.first() {
        None => (Kind::Unknown, Confidence::Unknown),
        Some(&(k, score, strongest)) => {
            let c = if strongest >= 3 || score >= 4 {
                Confidence::High
            } else if score >= 2 {
                Confidence::Medium
            } else {
                Confidence::Low
            };
            (k, c)
        }
    };
    if let (Some(a), Some(b)) = (totals.first(), totals.get(1)) {
        if b.1 >= 2 && a.1 <= b.1 + 1 {
            confidence = match confidence {
                Confidence::High => Confidence::Medium,
                _ => Confidence::Low,
            };
            notes.push(format!("Also looks like: {}", b.0.label()));
        }
    }
    if powered {
        if kind == Kind::Unknown {
            kind = Kind::PoweredDevice;
            confidence = Confidence::Low;
            ev.push(Evidence {
                kind,
                weight: 1,
                reason: "the port powers it (phone, access point, camera or another PoE device)"
                    .into(),
            });
        } else {
            ev.push(Evidence {
                kind,
                weight: 0,
                reason: "the port powers it".into(),
            });
        }
    }
    if let Some(k) = f.confirmed_kind.as_deref().and_then(Kind::parse) {
        kind = k;
        confidence = Confidence::Confirmed;
    }

    let suggested_auth = if dot1x_seen {
        "802.1X (already working)".to_string()
    } else {
        kind.suggested_auth().to_string()
    };
    Profile {
        kind,
        kind_label: kind.label(),
        confidence,
        os,
        evidence: ev,
        notes,
        mab_candidate: !dot1x_seen && kind.mab_candidate(),
        suggested_auth,
        dot1x_seen,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Auth, Neighbour, PortConfig, Power};

    fn mac(m: &str) -> Facts {
        Facts {
            switch: "SW-TEST-1".into(),
            port: "Gi1/0/5".into(),
            mac: m.into(),
            ..Facts::default()
        }
    }

    /// A phone and the computer plugged into it are two devices on one
    /// port. The port's power, and what is known of a phone there, are the
    /// phone's; the computer was called a phone by them.
    #[test]
    fn a_computer_behind_a_phone_is_no_phone() {
        let on_the_port = |vlan: &str, behind_phone: bool| Facts {
            vlan: Some(vlan.into()),
            behind_phone,
            power: Some(Power {
                watts: Some(6.3),
                class: "2".into(),
                device: "IP Phone".into(),
            }),
            port_config: Some(PortConfig {
                voice_vlan: Some("20".into()),
                ..PortConfig::default()
            }),
            ..mac("02:00:5E:00:53:21")
        };
        let phone = profile(&on_the_port("20", false));
        assert_eq!(
            (phone.kind, phone.confidence),
            (Kind::IpPhone, Confidence::High)
        );
        let computer = profile(&on_the_port("10", true));
        assert_eq!(computer.kind, Kind::Workstation, "{computer:?}");
        assert!(
            !computer.suggested_auth.contains("voice")
                && !computer.evidence.iter().any(|e| e.reason.contains("PoE")),
            "{computer:?}"
        );
    }

    #[test]
    fn a_phone_that_says_so_over_cdp_is_a_phone_with_high_confidence() {
        let mut f = mac("0000.5e00.5301");
        f.neighbour = Some(Neighbour {
            name: "SEP00005E005301".into(),
            platform: "Cisco IP Phone 8845".into(),
            capabilities: vec!["Host".into(), "Phone".into()],
            protocol: "cdp".into(),
            ..Neighbour::default()
        });
        let p = profile(&f);
        assert_eq!(p.kind, Kind::IpPhone);
        assert_eq!(p.confidence, Confidence::High);
        assert!(p.evidence.iter().any(|e| e.reason.contains("platform")));
        assert!(p.mab_candidate);
    }

    #[test]
    fn a_windows_pc_by_its_dhcp_class_and_its_default_name() {
        let mut f = mac("0000.5e00.5302");
        f.dhcp_class = Some("MSFT 5.0".into());
        f.dhcp_host = Some("DESKTOP-AB12CD3".into());
        let p = profile(&f);
        assert_eq!(p.kind, Kind::Workstation);
        assert_eq!(p.confidence, Confidence::High);
        assert_eq!(p.os, "Windows");
        assert_eq!(p.suggested_auth, "802.1X");
        assert!(!p.mab_candidate);
    }

    #[test]
    fn a_maker_that_makes_cameras_is_a_camera_with_medium_confidence() {
        let mut f = mac("0000.5e00.5303");
        f.vendor = Some("Axis Communications".into());
        let p = profile(&f);
        assert_eq!((p.kind, p.confidence), (Kind::Camera, Confidence::Medium));
        assert_eq!(p.suggested_auth, "MAB");
    }

    #[test]
    fn a_maker_that_makes_many_things_decides_nothing() {
        let mut f = mac("0000.5e00.5304");
        f.vendor = Some("Hewlett Packard".into());
        let p = profile(&f);
        assert_eq!((p.kind, p.confidence), (Kind::Unknown, Confidence::Unknown));
        assert_eq!(p.suggested_auth, "Find out what it is before enforcing");
    }

    #[test]
    fn power_alone_says_only_that_the_port_powers_it() {
        let mut f = mac("0000.5e00.5305");
        f.power = Some(Power {
            watts: Some(6.3),
            class: "2".into(),
            device: "Ieee PD".into(),
        });
        let p = profile(&f);
        assert_eq!(
            (p.kind, p.confidence),
            (Kind::PoweredDevice, Confidence::Low)
        );
    }

    #[test]
    fn the_voice_vlan_and_the_voice_domain_make_a_phone() {
        let mut f = mac("0000.5e00.5306");
        f.vlan = Some("20".into());
        f.port_config = Some(PortConfig {
            access_vlan: Some("10".into()),
            voice_vlan: Some("20".into()),
            ..PortConfig::default()
        });
        f.auth = Some(Auth {
            method: "mab".into(),
            status: "Authorized".into(),
            domain: "VOICE".into(),
            username: String::new(),
        });
        let p = profile(&f);
        assert_eq!((p.kind, p.confidence), (Kind::IpPhone, Confidence::High));
        assert!(p.notes.iter().any(|n| n.contains("MAB")));
    }

    #[test]
    fn dot1x_that_works_is_said_and_no_mab_is_suggested() {
        let mut f = mac("0000.5e00.5307");
        f.dhcp_class = Some("MSFT 5.0".into());
        f.auth = Some(Auth {
            method: "dot1x".into(),
            status: "Authorized".into(),
            domain: "DATA".into(),
            username: "EXAMPLE\\not-a-user".into(),
        });
        let p = profile(&f);
        assert!(p.dot1x_seen);
        assert_eq!(p.suggested_auth, "802.1X (already working)");
        assert!(!p.mab_candidate);
    }

    #[test]
    fn two_kinds_that_come_close_lower_the_confidence_and_say_so() {
        let mut f = mac("0000.5e00.5308");
        f.vendor = Some("Axis Communications".into());
        f.dhcp_host = Some("NPI0A1B2C".into());
        let p = profile(&f);
        assert_eq!(p.confidence, Confidence::Low);
        assert!(
            p.notes.iter().any(|n| n.starts_with("Also looks like")),
            "{:?}",
            p.notes
        );
    }

    #[test]
    fn the_engineer_s_word_overrides_the_profile() {
        let mut f = mac("0000.5e00.5309");
        f.vendor = Some("Axis Communications".into());
        f.confirmed_kind = Some("Printer".into());
        let p = profile(&f);
        assert_eq!(
            (p.kind, p.confidence),
            (Kind::Printer, Confidence::Confirmed)
        );
        f.confirmed_kind = Some("building_control".into());
        assert_eq!(profile(&f).kind, Kind::BuildingControl);
    }

    #[test]
    fn a_private_mac_is_noted_for_the_rollout() {
        let mut f = mac("0200.5e00.530a");
        f.randomized = true;
        let p = profile(&f);
        assert_eq!((p.kind, p.confidence), (Kind::Mobile, Confidence::Low));
        assert!(p.notes.iter().any(|n| n.contains("Private")));
    }

    #[test]
    fn an_access_point_by_its_platform() {
        let mut f = mac("0000.5e00.530b");
        f.neighbour = Some(Neighbour {
            platform: "cisco AIR-AP2802I-B-K9".into(),
            capabilities: vec!["Trans-Bridge".into()],
            protocol: "cdp".into(),
            ..Neighbour::default()
        });
        let p = profile(&f);
        assert_eq!(
            (p.kind, p.confidence),
            (Kind::AccessPoint, Confidence::High)
        );
    }
}
