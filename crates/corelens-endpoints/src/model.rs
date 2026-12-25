//! What is known about one connected device, and what is made of it.

use serde::{Deserialize, Serialize};

use crate::profile::Profile;

/// What a switch said about a device that CDP or LLDP announced on its port:
/// an IP phone, an access point, a camera that speaks LLDP-MED.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Neighbour {
    /// The name it gave itself (CDP device ID, LLDP system name).
    #[serde(default)]
    pub name: String,
    /// CDP's platform, or LLDP's model where the device sends one.
    #[serde(default)]
    pub platform: String,
    /// LLDP's system description, or CDP's software version line.
    #[serde(default)]
    pub description: String,
    /// The capabilities it claims, as the switch printed them
    /// (`Phone`, `Host`, `Trans-Bridge`, `WLAN Access Point`, `Telephone`...).
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Where the device said so: `cdp` or `lldp`.
    #[serde(default)]
    pub protocol: String,
}

/// The power a port gives the device on it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Power {
    /// Watts drawn now.
    pub watts: Option<f64>,
    /// The class the device asked for, as the switch printed it (`2`, `4`, `n/a`).
    #[serde(default)]
    pub class: String,
    /// The device the switch named on the port, where it names one
    /// (Cisco prints a phone's or an access point's model here).
    #[serde(default)]
    pub device: String,
}

/// How the port let the device in, where it asked at all.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Auth {
    /// `dot1x`, `mab` or `webauth`; empty where the switch did not say.
    #[serde(default)]
    pub method: String,
    /// As the switch printed it: `Authorized`, `Unauthorized`, `Running`...
    #[serde(default)]
    pub status: String,
    /// `DATA` or `VOICE`, where the switch says which.
    #[serde(default)]
    pub domain: String,
    /// The identity it authenticated as. It names a person as often as a
    /// machine, so it is shown and exported only when asked for.
    #[serde(default)]
    pub username: String,
}

/// How a switch port is set up, as far as a refresh or a rollout cares.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortConfig {
    /// `access`, `trunk` or as printed.
    #[serde(default)]
    pub mode: String,
    pub access_vlan: Option<String>,
    pub voice_vlan: Option<String>,
    /// 802.1X configured on the port.
    pub dot1x: Option<bool>,
    /// MAC authentication bypass configured on the port.
    pub mab: Option<bool>,
    pub port_security: Option<bool>,
    /// `connected`, `notconnect`, `disabled`, `err-disabled`...
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub speed: String,
    #[serde(default)]
    pub duplex: String,
    /// `10/100/1000BaseTX`, `SFP-10GBase-SR`...
    #[serde(default)]
    pub media: String,
    #[serde(default)]
    pub description: String,
}

/// Whether a device is new, moved or gone since the run before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Seen in the run before, on the same port.
    #[default]
    Same,
    /// Not seen in the run before.
    New,
    /// Seen in the run before on another port or switch.
    Moved,
    /// Seen in the run before and not in this one.
    Gone,
    /// There is no run before to say.
    Unknown,
}

/// Everything collected about one MAC on one port.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    /// The switch as the project names it.
    pub switch: String,
    /// Its management address, where known.
    #[serde(default)]
    pub switch_address: String,
    /// Empty where the device sits behind a switch nobody collected.
    #[serde(default)]
    pub port: String,
    pub mac: String,
    pub ip: Option<String>,
    /// Further addresses the switch saw for it (IPv6 from device tracking).
    #[serde(default)]
    pub other_ips: Vec<String>,
    pub vlan: Option<String>,
    /// A locally administered MAC: a phone's or a laptop's private address.
    #[serde(default)]
    pub randomized: bool,
    /// The maker the MAC's first half belongs to.
    pub vendor: Option<String>,
    /// DHCP option 12, as the switch's device sensor or snooping saw it.
    pub dhcp_host: Option<String>,
    /// DHCP option 60: `MSFT 5.0`, `android-dhcp-13`, `Cisco Systems, Inc. IP Phone CP-8845`.
    pub dhcp_class: Option<String>,
    /// The name a reverse DNS lookup gave.
    pub dns_name: Option<String>,
    /// The name it answered with over NetBIOS or mDNS, where that was asked.
    pub local_name: Option<String>,
    pub neighbour: Option<Neighbour>,
    pub power: Option<Power>,
    pub auth: Option<Auth>,
    pub port_config: Option<PortConfig>,
    /// It is plugged into the phone on its port: another device there is in
    /// the port's voice VLAN and this one is not. What the port powers and
    /// lets in as a phone is that one.
    #[serde(default)]
    pub behind_phone: bool,
    /// What the engineer said this is, kept across runs; it overrides the profile.
    pub confirmed_kind: Option<String>,
    /// The engineer's own fields, kept across runs by MAC.
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub notes: String,
    /// Milliseconds since the epoch.
    pub first_seen: Option<i64>,
    pub last_seen: Option<i64>,
    #[serde(default)]
    pub status: Status,
    /// Where it was the run before, for a moved device.
    #[serde(default)]
    pub was: String,
}

/// One connected device as the table, the workbook and the AI see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedDevice {
    #[serde(flatten)]
    pub facts: Facts,
    /// The best name known, and where it came from.
    pub name: String,
    pub name_source: String,
    pub profile: Profile,
}

/// One switch port, used or not: the port map a refresh is sized from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortRow {
    pub switch: String,
    pub port: String,
    #[serde(default)]
    pub config: PortConfig,
    pub power: Option<Power>,
    /// How many devices were learned on it in this run.
    #[serde(default)]
    pub devices: usize,
    /// Whether it leads to another switch, router, firewall or access
    /// point rather than to end devices.
    #[serde(default)]
    pub uplink: bool,
}

impl Facts {
    /// The best name known for the device and where it came from. A name
    /// the device gave itself comes first, then the network's own records.
    pub fn best_name(&self) -> (String, &'static str) {
        let pick = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        if let Some(n) = pick(&self.dhcp_host) {
            return (n, "dhcp");
        }
        if let Some(n) = self
            .neighbour
            .as_ref()
            .map(|n| n.name.trim())
            .filter(|s| !s.is_empty())
        {
            let p = self
                .neighbour
                .as_ref()
                .map(|n| n.protocol.as_str())
                .unwrap_or("");
            return (n.to_string(), if p == "lldp" { "lldp" } else { "cdp" });
        }
        if let Some(n) = pick(&self.dns_name) {
            return (n, "dns");
        }
        if let Some(n) = pick(&self.local_name) {
            return (n, "netbios/mdns");
        }
        (String::new(), "")
    }
}
