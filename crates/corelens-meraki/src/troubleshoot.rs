//! Troubleshooting one network, one client or one port, read-only.
//!
//! Every call here is a GET on the same [`Client`] as the rest of the crate,
//! so the host rule, the rate gate and the retry rules are the ones already
//! in force. Each answer is typed and deliberately partial: a field this
//! does not name is never held, which is how the SSID settings come back
//! without their pre-shared key and the RADIUS servers without their
//! shared secret. Those fields are not dropped after reading; they are
//! never deserialised.
//!
//! Identifiers that go into a path (a network id, a client id, a serial, a
//! port) are checked to be identifiers first, and query values are
//! percent-encoded: a value from a person or a model never changes which
//! endpoint is asked.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::Network;
use crate::{Client, Error, Result};

/// The longest window the client and wireless endpoints take: 31 days.
pub const MAX_TIMESPAN: u32 = 2_678_400;
/// One day, the default window for the questions asked here.
pub const DAY: u32 = 86_400;
/// How many rows of a long list are kept as examples.
const SAMPLES: usize = 50;

/// An identifier as a path segment: letters, digits, `-`, `_`, `.` and
/// `:` only, and not empty. Anything else is refused rather than escaped.
pub fn segment<'a>(what: &str, value: &'a str) -> Result<&'a str> {
    let v = value.trim();
    let ok = !v.is_empty()
        && v.len() <= 64
        && v != "."
        && v != ".."
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'));
    if ok {
        Ok(v)
    } else {
        Err(Error::Refused(format!("{value:?} is not a {what}")))
    }
}

/// Percent-encodes a query value.
pub fn enc(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn window(timespan: Option<u32>) -> String {
    timespan.unwrap_or(DAY).clamp(300, MAX_TIMESPAN).to_string()
}

/// A MAC address in the colon form the Dashboard filters on, or `None`.
pub fn normal_mac(raw: &str) -> Option<String> {
    let hex: String = raw.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    let separators_ok = raw
        .chars()
        .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '-' | '.'));
    if hex.len() != 12 || !separators_ok {
        return None;
    }
    let lower = hex.to_ascii_lowercase();
    Some(
        lower
            .as_bytes()
            .chunks(2)
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect::<Vec<_>>()
            .join(":"),
    )
}

/// How a client is looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientQuery {
    Mac(String),
    Ip(String),
    /// The description the Dashboard keeps for it (its name or hostname).
    Name(String),
}

/// A client as the network sees it. Every field is optional because half
/// of them are absent on half the clients.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MerakiClient {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub os: Option<String>,
    /// A number on some networks, a name on others.
    #[serde(default)]
    pub vlan: Option<Value>,
    #[serde(default)]
    pub named_vlan: Option<String>,
    #[serde(default)]
    pub ssid: Option<String>,
    #[serde(default)]
    pub switchport: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub first_seen: Option<Value>,
    #[serde(default)]
    pub last_seen: Option<Value>,
    #[serde(default)]
    pub recent_device_serial: Option<String>,
    #[serde(default)]
    pub recent_device_name: Option<String>,
    #[serde(default)]
    pub recent_device_connection: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

/// Where a wireless client's connection attempts ended over a window.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionCounts {
    #[serde(default)]
    pub assoc: u64,
    #[serde(default)]
    pub auth: u64,
    #[serde(default)]
    pub dhcp: u64,
    #[serde(default)]
    pub dns: u64,
    #[serde(default)]
    pub success: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientConnectionStats {
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub connection_stats: ConnectionCounts,
}

/// One traffic class's average latency, in milliseconds.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LatencyClass {
    #[serde(default)]
    pub avg: Option<f64>,
}

/// Latency per traffic class: `backgroundTraffic`, `bestEffortTraffic`,
/// `videoTraffic`, `voiceTraffic`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientLatencyStats {
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub latency_stats: BTreeMap<String, LatencyClass>,
}

/// One wireless connectivity event of one client.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConnectivityEvent {
    #[serde(default)]
    pub occurred_at: Option<String>,
    #[serde(default)]
    pub band: Option<String>,
    #[serde(default)]
    pub ssid_number: Option<u32>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub subtype: Option<String>,
    #[serde(default)]
    pub severity: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub channel: Option<u32>,
    #[serde(default)]
    pub rssi: Option<i64>,
    #[serde(default)]
    pub device_serial: Option<String>,
}

/// One failed wireless connection.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FailedConnection {
    #[serde(default)]
    pub ssid_number: Option<u32>,
    #[serde(default)]
    pub vlan: Option<Value>,
    #[serde(default)]
    pub client_mac: Option<String>,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub radio: Option<Value>,
    /// `assoc`, `auth`, `dhcp` or `dns`.
    #[serde(default)]
    pub failure_step: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub ts: Option<String>,
}

/// What narrows the failed connections asked for.
#[derive(Debug, Clone, Default)]
pub struct FailureFilter {
    pub ssid: Option<u32>,
    /// An access point's serial.
    pub serial: Option<String>,
    pub client_id: Option<String>,
    pub timespan: Option<u32>,
}

/// The failed connections of a network, counted.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FailureSummary {
    pub total: u64,
    /// By failure step: `assoc`, `auth`, `dhcp`, `dns`.
    pub by_step: BTreeMap<String, u64>,
    pub by_ssid: BTreeMap<String, u64>,
    /// By access point serial.
    pub by_ap: BTreeMap<String, u64>,
    pub by_vlan: BTreeMap<String, u64>,
    /// The first of them, as examples.
    pub samples: Vec<FailedConnection>,
    /// Every one, for the analyses that count by more than one key.
    #[serde(skip)]
    pub all: Vec<FailedConnection>,
}

/// One entry of the network's event log.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEvent {
    #[serde(default)]
    pub occurred_at: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_description: Option<String>,
    #[serde(default)]
    pub client_mac: Option<String>,
    #[serde(default)]
    pub device_serial: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub ssid_number: Option<u32>,
    #[serde(default)]
    pub ssid_name: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct EventPage {
    #[serde(default)]
    events: Vec<NetworkEvent>,
}

/// A family of events, matched by the words in an event's type, category
/// and description rather than by a fixed list of type names, which
/// differ between product lines and firmware.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventTopic {
    Dot1x,
    Radius,
    Dhcp,
}

impl EventTopic {
    pub fn parse(raw: &str) -> Option<EventTopic> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "8021x" | "802.1x" | "dot1x" => Some(EventTopic::Dot1x),
            "radius" => Some(EventTopic::Radius),
            "dhcp" => Some(EventTopic::Dhcp),
            _ => None,
        }
    }

    pub fn matches(self, e: &NetworkEvent) -> bool {
        let text = format!(
            "{} {} {}",
            e.kind.as_deref().unwrap_or(""),
            e.category.as_deref().unwrap_or(""),
            e.description.as_deref().unwrap_or("")
        )
        .to_ascii_lowercase();
        match self {
            EventTopic::Dot1x => {
                text.contains("8021x") || text.contains("802.1x") || text.contains("eap")
            }
            EventTopic::Radius => text.contains("radius"),
            EventTopic::Dhcp => text.contains("dhcp"),
        }
    }
}

/// What narrows the event log.
#[derive(Debug, Clone, Default)]
pub struct EventFilter {
    /// `wireless`, `appliance`, `switch`, … Needed on a network of more
    /// than one product.
    pub product_type: Option<String>,
    /// Exact event type names, passed to the Dashboard.
    pub included_event_types: Vec<String>,
    pub client_mac: Option<String>,
    pub device_serial: Option<String>,
    /// Kept after reading.
    pub topics: Vec<EventTopic>,
    /// At most this many events are read (one page).
    pub per_page: Option<u32>,
}

/// One utilisation sample of one radio.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UtilisationSample {
    #[serde(default)]
    pub start_time: Option<String>,
    #[serde(default)]
    pub end_time: Option<String>,
    #[serde(default)]
    pub utilization_total: Option<f64>,
    #[serde(default, rename = "utilization80211")]
    pub utilization_80211: Option<f64>,
    #[serde(default, rename = "utilizationNon80211")]
    pub utilization_non_80211: Option<f64>,
}

/// One access point's channel utilisation over the window: `wifi0` is the
/// 2.4 GHz radio and `wifi1` the 5 GHz one.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApUtilisation {
    #[serde(default)]
    pub serial: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub wifi0: Vec<UtilisationSample>,
    #[serde(default)]
    pub wifi1: Vec<UtilisationSample>,
}

impl ApUtilisation {
    /// The average total utilisation of a radio over the window, in percent.
    pub fn average(samples: &[UtilisationSample]) -> Option<f64> {
        let v: Vec<f64> = samples.iter().filter_map(|s| s.utilization_total).collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    }

    /// … and the part of it that was not Wi-Fi.
    pub fn average_non_wifi(samples: &[UtilisationSample]) -> Option<f64> {
        let v: Vec<f64> = samples
            .iter()
            .filter_map(|s| s.utilization_non_80211)
            .collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    }
}

/// One signal quality sample.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SignalSample {
    #[serde(default)]
    pub start_ts: Option<String>,
    #[serde(default)]
    pub end_ts: Option<String>,
    #[serde(default)]
    pub snr: Option<f64>,
    #[serde(default)]
    pub rssi: Option<f64>,
}

/// One access point's signal quality, averaged over the window.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApSignal {
    pub serial: String,
    pub snr: Option<f64>,
    pub rssi: Option<f64>,
    pub samples: usize,
}

/// A reserved range of a VLAN's DHCP pool.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReservedRange {
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub comment: Option<String>,
}

/// An appliance VLAN with its DHCP settings. Fixed assignments name
/// clients, so only how many there are is kept.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApplianceVlan {
    #[serde(default)]
    pub id: Value,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub subnet: Option<String>,
    #[serde(default)]
    pub appliance_ip: Option<String>,
    /// `Run a DHCP server`, `Relay DHCP to another server` or `Do not
    /// respond to DHCP requests`.
    #[serde(default)]
    pub dhcp_handling: Option<String>,
    /// `30 minutes`, `1 hour`, `4 hours`, `12 hours`, `1 day`, `1 week`.
    #[serde(default)]
    pub dhcp_lease_time: Option<String>,
    #[serde(default)]
    pub dhcp_relay_server_ips: Vec<String>,
    #[serde(default)]
    pub reserved_ip_ranges: Vec<ReservedRange>,
    #[serde(default)]
    pub dns_nameservers: Option<String>,
    #[serde(default, skip_serializing)]
    fixed_ip_assignments: Option<serde_json::Map<String, Value>>,
    /// How many fixed assignments the VLAN has.
    #[serde(default)]
    pub fixed_assignments: usize,
}

impl ApplianceVlan {
    /// The VLAN id as text.
    pub fn vlan_id(&self) -> String {
        match &self.id {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        }
    }

    /// How many addresses the subnet gives out, before reservations: the
    /// subnet less the network, broadcast and appliance addresses.
    pub fn pool_size(&self) -> Option<u64> {
        let (_, len) = self.subnet.as_deref()?.split_once('/')?;
        let len: u32 = len.trim().parse().ok().filter(|l| *l <= 30)?;
        Some((1u64 << (32 - len)).saturating_sub(3))
    }

    /// How many addresses the reserved ranges take out of the pool.
    pub fn reserved(&self) -> u64 {
        let ip = |s: &str| s.trim().parse::<std::net::Ipv4Addr>().ok().map(u32::from);
        self.reserved_ip_ranges
            .iter()
            .filter_map(|r| Some((ip(&r.start)?, ip(&r.end)?)))
            .map(|(a, b)| u64::from(b.saturating_sub(a)) + 1)
            .sum()
    }
}

/// One RADIUS server of an SSID. Its shared secret is not a field here.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RadiusServer {
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub port: Option<u32>,
    #[serde(default)]
    pub radsec_enabled: Option<bool>,
}

/// Fast roaming, as an SSID has it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Dot11r {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub adaptive: Option<bool>,
}

/// An SSID's authentication and RADIUS settings. No pre-shared key and no
/// RADIUS secret: neither is a field, so neither is ever read into one.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SsidAuth {
    #[serde(default)]
    pub number: u32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub auth_mode: Option<String>,
    #[serde(default)]
    pub encryption_mode: Option<String>,
    #[serde(default)]
    pub wpa_encryption_mode: Option<String>,
    #[serde(default)]
    pub radius_enabled: Option<bool>,
    #[serde(default)]
    pub radius_servers: Vec<RadiusServer>,
    #[serde(default)]
    pub radius_accounting_enabled: Option<bool>,
    #[serde(default)]
    pub radius_accounting_servers: Vec<RadiusServer>,
    #[serde(default)]
    pub radius_failover_policy: Option<String>,
    #[serde(default)]
    pub radius_load_balancing_policy: Option<String>,
    #[serde(default)]
    pub radius_fallback_enabled: Option<bool>,
    #[serde(default)]
    pub radius_server_timeout: Option<u32>,
    #[serde(default)]
    pub radius_server_attempts_limit: Option<u32>,
    #[serde(default)]
    pub ip_assignment_mode: Option<String>,
    #[serde(default)]
    pub use_vlan_tagging: Option<bool>,
    #[serde(default)]
    pub default_vlan_id: Option<u32>,
    #[serde(default)]
    pub band_selection: Option<String>,
    #[serde(default)]
    pub min_bitrate: Option<f64>,
    #[serde(default)]
    pub dot11r: Option<Dot11r>,
    #[serde(default)]
    pub visible: Option<bool>,
}

impl SsidAuth {
    /// Whether its authentication mode needs a RADIUS server named on it.
    pub fn needs_radius(&self) -> bool {
        self.auth_mode
            .as_deref()
            .is_some_and(|m| m.contains("radius") && m != "8021x-localradius")
    }
}

/// PoE as a port status has it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PortPoe {
    #[serde(default)]
    pub is_allocated: Option<bool>,
}

/// A switch port's status over the window.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PortStatus {
    #[serde(default)]
    pub port_id: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub is_uplink: Option<bool>,
    #[serde(default)]
    pub errors: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub speed: Option<String>,
    #[serde(default)]
    pub duplex: Option<String>,
    #[serde(default)]
    pub poe: Option<PortPoe>,
    #[serde(default)]
    pub power_usage_in_wh: Option<f64>,
    #[serde(default)]
    pub client_count: Option<u64>,
    #[serde(default)]
    pub cdp: Option<Value>,
    #[serde(default)]
    pub lldp: Option<Value>,
}

/// A port's configured VLANs, from its settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PortConfig {
    #[serde(default)]
    pub port_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub vlan: Option<u32>,
    #[serde(default)]
    pub allowed_vlans: Option<String>,
}

/// One packet counter of a port.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PacketCount {
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub sent: Option<u64>,
    #[serde(default)]
    pub recv: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PortPackets {
    #[serde(default)]
    port_id: String,
    #[serde(default)]
    packets: Vec<PacketCount>,
}

/// A client a device has seen, with the switch port it was on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceClient {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub dhcp_hostname: Option<String>,
    #[serde(default)]
    pub mdns_name: Option<String>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(default)]
    pub vlan: Option<Value>,
    #[serde(default)]
    pub switchport: Option<String>,
}

/// A switch port, all at once: its status, its counters, CRC errors
/// picked out, and the clients on it.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SwitchPortReport {
    pub serial: String,
    pub port_id: String,
    pub status: Option<PortStatus>,
    pub config: Option<PortConfig>,
    pub packets: Vec<PacketCount>,
    pub crc_errors: Option<u64>,
    pub clients: Vec<DeviceClient>,
    /// What could not be read, and why.
    pub notes: Vec<String>,
}

/// One point of an uplink's loss and latency.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LossPoint {
    #[serde(default)]
    pub ts: Option<String>,
    #[serde(default)]
    pub loss_percent: Option<f64>,
    #[serde(default)]
    pub latency_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LossSeries {
    #[serde(default)]
    network_id: Option<String>,
    #[serde(default)]
    serial: String,
    #[serde(default)]
    uplink: String,
    #[serde(default)]
    ip: Option<String>,
    #[serde(default)]
    time_series: Vec<LossPoint>,
}

/// One uplink's loss and latency, averaged and at worst, over the window.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UplinkQuality {
    pub serial: String,
    pub uplink: String,
    /// The address the appliance measured against.
    pub ip: Option<String>,
    pub loss_avg: Option<f64>,
    pub loss_max: Option<f64>,
    pub latency_avg: Option<f64>,
    pub latency_max: Option<f64>,
}

/// One uplink of an appliance.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UplinkInterface {
    #[serde(default)]
    pub interface: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(default)]
    pub gateway: Option<String>,
    #[serde(default)]
    pub public_ip: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UplinkStatus {
    #[serde(default)]
    pub network_id: Option<String>,
    #[serde(default)]
    pub serial: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub uplinks: Vec<UplinkInterface>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MerakiVpnPeer {
    #[serde(default)]
    pub network_id: Option<String>,
    #[serde(default)]
    pub network_name: Option<String>,
    #[serde(default)]
    pub reachability: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThirdPartyVpnPeer {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub public_ip: Option<String>,
    #[serde(default)]
    pub reachability: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VpnStatus {
    #[serde(default)]
    pub network_id: Option<String>,
    #[serde(default)]
    pub network_name: Option<String>,
    #[serde(default)]
    pub device_serial: Option<String>,
    #[serde(default)]
    pub device_status: Option<String>,
    #[serde(default)]
    pub vpn_mode: Option<String>,
    #[serde(default)]
    pub meraki_vpn_peers: Vec<MerakiVpnPeer>,
    #[serde(default)]
    pub third_party_vpn_peers: Vec<ThirdPartyVpnPeer>,
}

/// A network's way out: each appliance uplink's state, its loss and
/// latency, and the VPN peers.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UplinkReport {
    pub network_id: String,
    pub statuses: Vec<UplinkStatus>,
    pub quality: Vec<UplinkQuality>,
    pub vpn: Vec<VpnStatus>,
    pub notes: Vec<String>,
}

fn stats(v: &[f64]) -> (Option<f64>, Option<f64>) {
    if v.is_empty() {
        return (None, None);
    }
    let avg = v.iter().sum::<f64>() / v.len() as f64;
    let max = v.iter().cloned().fold(f64::MIN, f64::max);
    (Some((avg * 10.0).round() / 10.0), Some(max))
}

impl Client {
    /// One network, by id: its name, products and organisation.
    pub async fn network(&self, network_id: &str) -> Result<Network> {
        let nid = segment("network id", network_id)?;
        self.get(&format!("/networks/{nid}"), &[]).await
    }

    /// Clients of a network matching a MAC, an address or a name, seen in
    /// the window (a week when not given).
    pub async fn find_clients(
        &self,
        network_id: &str,
        query: &ClientQuery,
        timespan: Option<u32>,
    ) -> Result<Vec<MerakiClient>> {
        let nid = segment("network id", network_id)?;
        let filter = match query {
            ClientQuery::Mac(m) => (
                "mac",
                normal_mac(m)
                    .ok_or_else(|| Error::Refused(format!("{m:?} is not a MAC address")))?,
            ),
            ClientQuery::Ip(ip) => {
                let ok = ip.trim().parse::<std::net::IpAddr>().is_ok();
                if !ok {
                    return Err(Error::Refused(format!("{ip:?} is not an IP address")));
                }
                ("ip", ip.trim().to_string())
            }
            ClientQuery::Name(n) => {
                let n = n.trim();
                if n.is_empty() || n.len() > 128 {
                    return Err(Error::Refused(
                        "a name to look for is 1 to 128 characters".into(),
                    ));
                }
                ("description", n.to_string())
            }
        };
        self.get(
            &format!("/networks/{nid}/clients"),
            &[
                ("timespan", window(timespan.or(Some(7 * DAY)))),
                ("perPage", "50".into()),
                (filter.0, enc(&filter.1)),
            ],
        )
        .await
    }

    /// One client of a network, in full.
    pub async fn client_details(&self, network_id: &str, client_id: &str) -> Result<MerakiClient> {
        let nid = segment("network id", network_id)?;
        let cid = segment("client id", client_id)?;
        self.get(&format!("/networks/{nid}/clients/{cid}"), &[])
            .await
    }

    /// Where a wireless client's connection attempts ended.
    pub async fn client_connection_stats(
        &self,
        network_id: &str,
        client_id: &str,
        timespan: Option<u32>,
    ) -> Result<ClientConnectionStats> {
        let nid = segment("network id", network_id)?;
        let cid = segment("client id", client_id)?;
        self.get(
            &format!("/networks/{nid}/wireless/clients/{cid}/connectionStats"),
            &[("timespan", window(timespan))],
        )
        .await
    }

    /// A wireless client's latency per traffic class.
    pub async fn client_latency_stats(
        &self,
        network_id: &str,
        client_id: &str,
        timespan: Option<u32>,
    ) -> Result<ClientLatencyStats> {
        let nid = segment("network id", network_id)?;
        let cid = segment("client id", client_id)?;
        self.get(
            &format!("/networks/{nid}/wireless/clients/{cid}/latencyStats"),
            &[("timespan", window(timespan))],
        )
        .await
    }

    /// A wireless client's connectivity events, newest first, one page.
    pub async fn client_events(
        &self,
        network_id: &str,
        client_id: &str,
        timespan: Option<u32>,
    ) -> Result<Vec<ConnectivityEvent>> {
        let nid = segment("network id", network_id)?;
        let cid = segment("client id", client_id)?;
        self.get(
            &format!("/networks/{nid}/wireless/clients/{cid}/connectivityEvents"),
            &[
                ("timespan", window(timespan)),
                ("perPage", "100".into()),
                ("sortOrder", "descending".into()),
            ],
        )
        .await
    }

    /// The network's failed wireless connections, counted by step, SSID,
    /// access point and VLAN.
    pub async fn wireless_failures(
        &self,
        network_id: &str,
        filter: &FailureFilter,
    ) -> Result<FailureSummary> {
        let nid = segment("network id", network_id)?;
        let mut q = vec![("timespan", window(filter.timespan))];
        if let Some(s) = filter.ssid {
            if s > 14 {
                return Err(Error::Refused(format!("SSID {s} is not 0 to 14")));
            }
            q.push(("ssid", s.to_string()));
        }
        if let Some(s) = &filter.serial {
            q.push(("serial", enc(segment("serial", s)?)));
        }
        if let Some(c) = &filter.client_id {
            q.push(("clientId", enc(segment("client id", c)?)));
        }
        let all: Vec<FailedConnection> = self
            .get(&format!("/networks/{nid}/wireless/failedConnections"), &q)
            .await?;
        Ok(summarise_failures(all))
    }

    /// The network's event log, narrowed by product, type, client or
    /// device, then by topic.
    pub async fn events(
        &self,
        network_id: &str,
        filter: &EventFilter,
    ) -> Result<Vec<NetworkEvent>> {
        let nid = segment("network id", network_id)?;
        let mut q = vec![(
            "perPage",
            filter.per_page.unwrap_or(500).clamp(3, 1000).to_string(),
        )];
        if let Some(p) = &filter.product_type {
            q.push(("productType", enc(segment("product type", p)?)));
        }
        for t in &filter.included_event_types {
            q.push(("includedEventTypes%5B%5D", enc(segment("event type", t)?)));
        }
        if let Some(m) = &filter.client_mac {
            let m = normal_mac(m)
                .ok_or_else(|| Error::Refused(format!("{m:?} is not a MAC address")))?;
            q.push(("clientMac", enc(&m)));
        }
        if let Some(s) = &filter.device_serial {
            q.push(("deviceSerial", enc(segment("serial", s)?)));
        }
        let page: EventPage = self.get(&format!("/networks/{nid}/events"), &q).await?;
        Ok(page
            .events
            .into_iter()
            .filter(|e| filter.topics.is_empty() || filter.topics.iter().any(|t| t.matches(e)))
            .collect())
    }

    /// Channel utilisation of every access point in the network.
    pub async fn channel_utilisation(
        &self,
        network_id: &str,
        timespan: Option<u32>,
    ) -> Result<Vec<ApUtilisation>> {
        let nid = segment("network id", network_id)?;
        self.get_paged(
            &format!("/networks/{nid}/networkHealth/channelUtilization"),
            &[
                (
                    "timespan",
                    window(timespan)
                        .parse::<u32>()
                        .unwrap_or(DAY)
                        .min(7 * DAY)
                        .to_string(),
                ),
                ("resolution", "3600".into()),
                ("perPage", "100".into()),
            ],
        )
        .await
    }

    /// One access point's signal quality, averaged over the window.
    pub async fn ap_signal(
        &self,
        network_id: &str,
        serial: &str,
        timespan: Option<u32>,
    ) -> Result<ApSignal> {
        let nid = segment("network id", network_id)?;
        let serial = segment("serial", serial)?;
        let samples: Vec<SignalSample> = self
            .get(
                &format!("/networks/{nid}/wireless/signalQualityHistory"),
                &[
                    ("timespan", window(timespan)),
                    ("autoResolution", "true".into()),
                    ("deviceSerial", enc(serial)),
                ],
            )
            .await?;
        let snr: Vec<f64> = samples.iter().filter_map(|s| s.snr).collect();
        let rssi: Vec<f64> = samples.iter().filter_map(|s| s.rssi).collect();
        Ok(ApSignal {
            serial: serial.to_string(),
            snr: stats(&snr).0,
            rssi: stats(&rssi).0,
            samples: samples.len(),
        })
    }

    /// The network's average wireless latency per traffic class, for one
    /// SSID or all.
    pub async fn network_latency(
        &self,
        network_id: &str,
        ssid: Option<u32>,
        timespan: Option<u32>,
    ) -> Result<BTreeMap<String, LatencyClass>> {
        let nid = segment("network id", network_id)?;
        let mut q = vec![("timespan", window(timespan))];
        if let Some(s) = ssid {
            q.push(("ssid", s.to_string()));
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer {
            #[serde(default)]
            latency_stats: BTreeMap<String, LatencyClass>,
        }
        let a: Answer = self
            .get(&format!("/networks/{nid}/wireless/latencyStats"), &q)
            .await?;
        Ok(a.latency_stats)
    }

    /// The appliance's VLANs with their DHCP settings.
    pub async fn appliance_vlans(&self, network_id: &str) -> Result<Vec<ApplianceVlan>> {
        let nid = segment("network id", network_id)?;
        let mut vlans: Vec<ApplianceVlan> = self
            .get(&format!("/networks/{nid}/appliance/vlans"), &[])
            .await?;
        for v in &mut vlans {
            v.fixed_assignments = v.fixed_ip_assignments.take().map(|m| m.len()).unwrap_or(0);
        }
        Ok(vlans)
    }

    /// Every SSID's authentication and RADIUS settings, without keys or
    /// secrets.
    pub async fn ssid_auth(&self, network_id: &str) -> Result<Vec<SsidAuth>> {
        let nid = segment("network id", network_id)?;
        self.get(&format!("/networks/{nid}/wireless/ssids"), &[])
            .await
    }

    /// Every port's status on one switch.
    pub async fn port_statuses(
        &self,
        serial: &str,
        timespan: Option<u32>,
    ) -> Result<Vec<PortStatus>> {
        let serial = segment("serial", serial)?;
        self.get(
            &format!("/devices/{serial}/switch/ports/statuses"),
            &[("timespan", window(timespan))],
        )
        .await
    }

    /// Every port's settings on one switch.
    pub async fn port_configs(&self, serial: &str) -> Result<Vec<PortConfig>> {
        let serial = segment("serial", serial)?;
        self.get(&format!("/devices/{serial}/switch/ports"), &[])
            .await
    }

    /// Every port's packet counters on one switch, by port.
    pub async fn port_packets(
        &self,
        serial: &str,
        timespan: Option<u32>,
    ) -> Result<BTreeMap<String, Vec<PacketCount>>> {
        let serial = segment("serial", serial)?;
        let list: Vec<PortPackets> = self
            .get(
                &format!("/devices/{serial}/switch/ports/statuses/packets"),
                &[("timespan", window(timespan))],
            )
            .await?;
        Ok(list.into_iter().map(|p| (p.port_id, p.packets)).collect())
    }

    /// The clients a device has seen over the window.
    pub async fn device_clients(
        &self,
        serial: &str,
        timespan: Option<u32>,
    ) -> Result<Vec<DeviceClient>> {
        let serial = segment("serial", serial)?;
        self.get(
            &format!("/devices/{serial}/clients"),
            &[("timespan", window(timespan))],
        )
        .await
    }

    /// One switch port: status, errors, CRC count, PoE, and who is on it.
    /// What cannot be read is noted rather than failing the rest.
    pub async fn switch_port(
        &self,
        serial: &str,
        port_id: &str,
        timespan: Option<u32>,
    ) -> Result<SwitchPortReport> {
        let serial = segment("serial", serial)?.to_string();
        let port_id = segment("port", port_id)?.to_string();
        let mut out = SwitchPortReport {
            serial: serial.clone(),
            port_id: port_id.clone(),
            ..Default::default()
        };
        // The status is the one part without which there is no answer.
        let statuses = self.port_statuses(&serial, timespan).await?;
        out.status = statuses.into_iter().find(|p| p.port_id == port_id);
        match self.port_configs(&serial).await {
            Ok(c) => out.config = c.into_iter().find(|p| p.port_id == port_id),
            Err(e) => out
                .notes
                .push(format!("port settings could not be read: {e}")),
        }
        match self.port_packets(&serial, timespan).await {
            Ok(mut p) => {
                out.packets = p.remove(&port_id).unwrap_or_default();
                out.crc_errors = crc_of(&out.packets);
            }
            Err(e) => out
                .notes
                .push(format!("packet counters could not be read: {e}")),
        }
        match self.device_clients(&serial, timespan).await {
            Ok(c) => {
                out.clients = c
                    .into_iter()
                    .filter(|c| c.switchport.as_deref() == Some(port_id.as_str()))
                    .collect()
            }
            Err(e) => out.notes.push(format!("clients could not be read: {e}")),
        }
        Ok(out)
    }

    /// A network's uplinks, their loss and latency, and its VPN peers.
    pub async fn uplinks(&self, network_id: &str) -> Result<UplinkReport> {
        let network = self.network(network_id).await?;
        let nid = network.id.clone();
        let oid = network
            .organization_id
            .clone()
            .ok_or_else(|| Error::Decode("the network names no organisation".into()))?;
        let oid = segment("organisation id", &oid)?.to_string();
        let mut out = UplinkReport {
            network_id: nid.clone(),
            ..Default::default()
        };
        let ids = ("networkIds%5B%5D", enc(&nid));
        match self
            .get_paged::<UplinkStatus>(
                &format!("/organizations/{oid}/appliance/uplink/statuses"),
                std::slice::from_ref(&ids),
            )
            .await
        {
            Ok(s) => out.statuses = s,
            Err(e) => out
                .notes
                .push(format!("uplink statuses could not be read: {e}")),
        }
        let serials: Vec<String> = out.statuses.iter().map(|s| s.serial.clone()).collect();
        match self
            .get::<Vec<LossSeries>>(
                &format!("/organizations/{oid}/devices/uplinksLossAndLatency"),
                &[("timespan", "300".into())],
            )
            .await
        {
            Ok(series) => {
                out.quality = series
                    .into_iter()
                    .filter(|s| {
                        s.network_id.as_deref() == Some(nid.as_str()) || serials.contains(&s.serial)
                    })
                    .map(|s| {
                        let loss: Vec<f64> = s
                            .time_series
                            .iter()
                            .filter_map(|p| p.loss_percent)
                            .collect();
                        let lat: Vec<f64> =
                            s.time_series.iter().filter_map(|p| p.latency_ms).collect();
                        let (loss_avg, loss_max) = stats(&loss);
                        let (latency_avg, latency_max) = stats(&lat);
                        UplinkQuality {
                            serial: s.serial,
                            uplink: s.uplink,
                            ip: s.ip,
                            loss_avg,
                            loss_max,
                            latency_avg,
                            latency_max,
                        }
                    })
                    .collect()
            }
            Err(e) => out
                .notes
                .push(format!("loss and latency could not be read: {e}")),
        }
        if network.has("appliance") {
            match self
                .get_paged::<VpnStatus>(
                    &format!("/organizations/{oid}/appliance/vpn/statuses"),
                    &[("perPage", "300".into()), ids],
                )
                .await
            {
                Ok(v) => out.vpn = v,
                Err(e) => out
                    .notes
                    .push(format!("VPN statuses could not be read: {e}")),
            }
        }
        Ok(out)
    }
}

/// The CRC count among a port's counters, where the switch reports one.
pub fn crc_of(packets: &[PacketCount]) -> Option<u64> {
    packets
        .iter()
        .find(|p| p.desc.to_ascii_lowercase().contains("crc"))
        .and_then(|p| p.total.or(p.recv))
}

/// Counts failed connections by step, SSID, access point and VLAN.
pub fn summarise_failures(all: Vec<FailedConnection>) -> FailureSummary {
    let mut s = FailureSummary {
        total: all.len() as u64,
        ..Default::default()
    };
    let text = |v: &Option<Value>| match v {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    for f in &all {
        let step = f.failure_step.clone().unwrap_or_else(|| "unknown".into());
        *s.by_step.entry(step).or_default() += 1;
        if let Some(n) = f.ssid_number {
            *s.by_ssid.entry(n.to_string()).or_default() += 1;
        }
        if let Some(ap) = &f.serial {
            *s.by_ap.entry(ap.clone()).or_default() += 1;
        }
        let vlan = text(&f.vlan);
        if !vlan.is_empty() {
            *s.by_vlan.entry(vlan).or_default() += 1;
        }
    }
    s.samples = all.iter().take(SAMPLES).cloned().collect();
    s.all = all;
    s
}
