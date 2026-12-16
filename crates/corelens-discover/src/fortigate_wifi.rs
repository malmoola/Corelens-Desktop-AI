//! A FortiGate's access points and wireless clients, from its wireless
//! controller's own lists.
//!
//! `diagnose wireless-controller wlac -c wtp` is the controller's list of
//! its FortiAPs, fuller than `get wireless-controller wtp-status`: the
//! serial, address, MAC, software, state, what each AP's LLDP sees on its
//! wired port, and each radio with its base BSSID. `diagnose
//! wireless-controller wlac -d sta` lists the clients on them, one
//! `key=value` line each, and a line marked `*` for each of the APs' own
//! BSSIDs. A client line numbers its AP (`wtp=`) differently from the AP
//! list, so the AP is found through those BSSIDs: a `*` line's BSSID lies
//! just above one radio's base BSSID, which names the AP.
//!
//! Both were read from a FortiGate 60F on FortiOS 7.6.8 managing three
//! FortiAPs (a FortiAP 231F and two 431F); the fixtures keep the layouts
//! with every name, serial, MAC and address invented. A `diagnose` is
//! refused to an administrator profile short of super_admin; the lists are
//! then empty and the lease list and `wtp-status` still answer.

use std::collections::BTreeMap;

use crate::fortios::{AccessPoint, Endpoint};

/// The controller's list of its access points.
pub const WLAC_WTP: &str = "diagnose wireless-controller wlac -c wtp";
/// The controller's list of the clients on them.
pub const WLAC_STA: &str = "diagnose wireless-controller wlac -d sta";

/// One radio of an access point, as its controller lists it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Radio {
    /// 1 to 5, as the controller numbers them.
    pub id: u8,
    /// What the radio is doing: `AP`, `Monitor`, `Virtual Lan AP`. A radio
    /// the model lacks (`Not Exist`) is not listed.
    pub mode: String,
    /// The first BSSID of the radio, twelve hex digits; none where the
    /// controller gives none or all zeros.
    pub base_bssid: Option<String>,
    pub channel: Option<String>,
    /// `11AX_5G`, `11N_2G`: the standard and the band.
    pub radio_type: Option<String>,
}

/// A MAC as the number it is, from twelve hex digits or a written form.
fn mac_number(m: &str) -> Option<u64> {
    let hex = crate::arp::normalise_mac(m).or_else(|| {
        (m.len() == 12 && m.chars().all(|c| c.is_ascii_hexdigit())).then(|| m.to_ascii_lowercase())
    })?;
    u64::from_str_radix(&hex, 16).ok().filter(|n| *n != 0)
}

/// How far a BSSID lies above a radio's base BSSID, where it is one of
/// that radio's: an AP gives each of its networks a BSSID counted up from
/// the radio's base, sixteen at most.
pub fn bssid_offset(base: &str, bssid: &str) -> Option<u64> {
    let (b, x) = (mac_number(base)?, mac_number(bssid)?);
    x.checked_sub(b).filter(|d| *d < 16)
}

/// The access point a BSSID is one of, of those listed: the one with the
/// radio whose base it lies nearest above.
pub fn access_point_of_bssid<'a>(bssid: &str, aps: &'a [AccessPoint]) -> Option<&'a AccessPoint> {
    aps.iter()
        .filter_map(|ap| {
            ap.radios
                .iter()
                .filter_map(|r| bssid_offset(r.base_bssid.as_deref()?, bssid))
                .min()
                .map(|d| (d, ap))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, ap)| ap)
}

/// The indent of a line, in columns.
fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// `label : value` of one line, both trimmed.
fn field(line: &str) -> Option<(&str, &str)> {
    let (label, value) = line.split_once(':')?;
    Some((label.trim(), value.trim()))
}

fn some(v: &str) -> Option<String> {
    (!v.is_empty()).then(|| v.to_string())
}

/// Where in an access point's entry a line is.
enum Part {
    Ap,
    Lldp,
    Radio,
    Other,
}

/// The access points of `diagnose wireless-controller wlac -c wtp`.
///
/// An entry begins `WTP vd : root, 0-<serial>  MP00`. Its own fields are
/// indented four columns; each part of it (`LLDP`, `SNMP`, `Radio 1`,
/// `Capability`, `WAN/LAN stats`) begins at two, and that part's fields
/// follow at four or more. The LLDP part is the AP's wired neighbour, read
/// as `get wireless-controller wtp-status`'s is.
pub fn parse_wlac_wtp(out: &str) -> Vec<AccessPoint> {
    let mut found: Vec<AccessPoint> = Vec::new();
    let mut lldp: Vec<(String, String)> = Vec::new();
    let mut part = Part::Other;
    let finish = |ap: &mut AccessPoint, lldp: &mut Vec<(String, String)>| {
        crate::fortios::fill_uplink(ap, lldp);
        if ap.name.is_empty() {
            ap.name = ap.serial.clone().unwrap_or_default();
        }
        lldp.clear();
    };
    for line in out.lines() {
        let t = line.trim();
        if t.starts_with("WTP vd") {
            if let Some(last) = found.last_mut() {
                finish(last, &mut lldp);
            }
            // `root, 0-FP231FFAKE00001    MP00`: the serial after the
            // controller's own number for the AP.
            let serial = field(t)
                .and_then(|(_, v)| v.split(',').nth(1))
                .and_then(|v| v.split_whitespace().next())
                .map(|v| v.split_once('-').map(|(_, s)| s).unwrap_or(v))
                .and_then(some);
            found.push(AccessPoint {
                serial,
                ..AccessPoint::default()
            });
            part = Part::Ap;
            continue;
        }
        let Some(ap) = found.last_mut() else {
            continue;
        };
        let Some((label, value)) = field(line) else {
            continue;
        };
        if indent(line) <= 2 {
            part = if label == "LLDP" {
                Part::Lldp
            } else if let Some(n) = label.strip_prefix("Radio ") {
                match n.trim().parse::<u8>() {
                    Ok(id) if !value.eq_ignore_ascii_case("Not Exist") => {
                        ap.radios.push(Radio {
                            id,
                            mode: value.to_string(),
                            ..Radio::default()
                        });
                        Part::Radio
                    }
                    _ => Part::Other,
                }
            } else {
                Part::Other
            };
            continue;
        }
        match part {
            Part::Ap => match label {
                "name" => ap.name = value.to_string(),
                "local IP addr" => ap.address = some(value),
                "board mac" => ap.mac = crate::arp::normalise_mac(value),
                "active sw ver" => ap.software_version = some(value),
                // `Connected (0-192.0.2.41:5246)`
                "connection state" => ap.connected = value.starts_with("Connected"),
                _ => {}
            },
            Part::Lldp => lldp.push((label.to_string(), value.to_string())),
            Part::Radio => {
                if let Some(radio) = ap.radios.last_mut() {
                    radio_field(radio, label, value);
                }
            }
            Part::Other => {}
        }
    }
    if let Some(last) = found.last_mut() {
        finish(last, &mut lldp);
    }
    found
}

/// One field of a radio, as either list writes it.
pub(crate) fn radio_field(radio: &mut Radio, label: &str, value: &str) {
    match label {
        "base bssid" | "base-bssid" => {
            radio.base_bssid = crate::arp::normalise_mac(value).filter(|m| m != "000000000000");
        }
        "oper chan" | "oper-chan" => radio.channel = some(value),
        "radio_type" => radio.radio_type = some(value),
        _ => {}
    }
}

/// The access points of both lists as one: the first list's entry for an
/// AP, its gaps filled from the second's, matched by serial or else by
/// name; an AP only the second lists is kept as it is.
pub fn merge_access_points(primary: Vec<AccessPoint>, extra: Vec<AccessPoint>) -> Vec<AccessPoint> {
    let mut out = primary;
    for e in extra {
        let same = |ap: &AccessPoint| match (&ap.serial, &e.serial) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => ap.name == e.name,
        };
        let Some(ap) = out.iter_mut().find(|ap| same(ap)) else {
            out.push(e);
            continue;
        };
        if ap.address.is_none() {
            ap.address = e.address;
        }
        if ap.mac.is_none() {
            ap.mac = e.mac;
        }
        if ap.software_version.is_none() {
            ap.software_version = e.software_version;
        }
        if ap.uplink.is_none() {
            ap.uplink = e.uplink;
            ap.uplink_port_id = e.uplink_port_id;
            ap.uplink_port_description = e.uplink_port_description;
        }
        if ap.radios.is_empty() {
            ap.radios = e.radios;
        }
        ap.connected |= e.connected;
    }
    out
}

/// One client of `diagnose wireless-controller wlac -d sta`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Station {
    pub mac: String,
    /// The controller's number for the AP, which is not the AP list's.
    pub wtp: Option<u32>,
    pub radio: Option<u8>,
    /// The wireless network's interface (the VAP's name).
    pub wlan: Option<String>,
    pub vlan: Option<String>,
    pub ip: Option<String>,
    /// Every IPv6 address the controller lists for it.
    pub ip6: Vec<String>,
    /// The DHCP vendor class it sent: `udhcp 1.27.2`, `android-dhcp-9`.
    pub vci: Option<String>,
    pub host: Option<String>,
    pub signal: Option<i32>,
    pub online: bool,
}

/// The client list and the APs' own BSSIDs, each with the controller's
/// number for its AP.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StationList {
    pub clients: Vec<Station>,
    pub own_bssids: Vec<(u32, String)>,
}

/// The keys of a client line, in the order they come. A value runs to the
/// next of them, so one with spaces in it (`vci=udhcp 1.27.2`, the `G=`
/// tunnel summary) stays whole and an empty one (`host=`) is empty.
const STA_KEYS: &[&str] = &[
    "vf",
    "mpId",
    "wtp",
    "rId",
    "wlan",
    "vlan_id",
    "ip",
    "ip6",
    "mac",
    "vci",
    "host",
    "user",
    "group",
    "signal",
    "noise",
    "idle",
    "bw",
    "use",
    "chan",
    "radio_type",
    "security",
    "mpsk",
    "encrypt",
    "cp_authed",
    "l3r",
    "G",
    "online",
    "mimo",
];

/// `key=value` pairs of one line, split on the known keys.
fn sta_pairs(line: &str) -> BTreeMap<&'static str, String> {
    let mut starts: Vec<(usize, usize, &'static str)> = Vec::new();
    for key in STA_KEYS {
        let needle = format!("{key}=");
        let mut from = 0;
        while let Some(at) = line[from..].find(&needle) {
            let at = from + at;
            let begins_word = at == 0 || line.as_bytes()[at - 1].is_ascii_whitespace();
            if begins_word {
                starts.push((at, at + needle.len(), key));
                break;
            }
            from = at + needle.len();
        }
    }
    starts.sort();
    let mut out = BTreeMap::new();
    for (i, (_, value_at, key)) in starts.iter().enumerate() {
        let end = starts
            .get(i + 1)
            .map(|(at, _, _)| *at)
            .unwrap_or(line.len());
        out.insert(*key, line[*value_at..end.max(*value_at)].trim().to_string());
    }
    out
}

/// The client list of `diagnose wireless-controller wlac -d sta`. A line
/// marked `*` is one of the APs' own BSSIDs and no client; an indented line
/// of `ip6=` alone carries on the client above with its IPv6 addresses,
/// each `address,age,` and the one in use marked `*`.
pub fn parse_wlac_sta(out: &str) -> StationList {
    let mut list = StationList::default();
    for line in out.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(rest) = t.strip_prefix("ip6=") {
            if let Some(last) = list.clients.last_mut() {
                for addr in rest.split(',').map(|a| a.trim().trim_start_matches('*')) {
                    if addr.contains(':') && !last.ip6.iter().any(|a| a == addr) {
                        last.ip6.push(addr.to_string());
                    }
                }
            }
            continue;
        }
        let own = t.starts_with('*');
        let pairs = sta_pairs(t.trim_start_matches('*').trim_start());
        let Some(mac) = pairs.get("mac").and_then(|m| crate::arp::normalise_mac(m)) else {
            continue;
        };
        let wtp = pairs.get("wtp").and_then(|v| v.parse().ok());
        if own {
            if let Some(w) = wtp {
                list.own_bssids.push((w, mac));
            }
            continue;
        }
        let get = |k: &str| pairs.get(k).and_then(|v| some(v));
        let ip6: Vec<String> = get("ip6").filter(|v| v != "::").into_iter().collect();
        list.clients.push(Station {
            mac,
            wtp,
            radio: pairs.get("rId").and_then(|v| v.parse().ok()),
            wlan: get("wlan"),
            vlan: get("vlan_id").filter(|v| v != "0"),
            ip: get("ip").filter(|v| v != "0.0.0.0"),
            ip6,
            vci: get("vci"),
            host: get("host"),
            signal: pairs.get("signal").and_then(|v| v.parse().ok()),
            online: pairs.get("online").is_some_and(|v| v == "yes"),
        });
    }
    list
}

/// The serial of the AP each of the controller's numbers stands for, of
/// those listed: through the BSSIDs the station list gives each number.
pub fn serials_by_wtp(list: &StationList, aps: &[AccessPoint]) -> BTreeMap<u32, String> {
    let mut out = BTreeMap::new();
    for (wtp, bssid) in &list.own_bssids {
        if out.contains_key(wtp) {
            continue;
        }
        if let Some(serial) = access_point_of_bssid(bssid, aps).and_then(|ap| ap.serial.clone()) {
            out.insert(*wtp, serial);
        }
    }
    out
}

/// The BSSID the station list gives the AP a client is on, under the
/// controller's number for it: the one of the client's radio where there
/// is one, any of the AP's otherwise.
pub fn bssid_of(list: &StationList, client: &Station) -> Option<String> {
    let wtp = client.wtp?;
    list.own_bssids
        .iter()
        .find(|(w, _)| *w == wtp)
        .map(|(_, b)| b.clone())
}

/// The clients as the FortiGate's endpoints: each on its wireless
/// network's interface, with the address and name it gave, the vendor
/// class it sent, and the AP it is on by serial where the APs listed have
/// the BSSID its AP number goes by.
pub fn station_endpoints(list: &StationList, aps: &[AccessPoint]) -> Vec<Endpoint> {
    let serials = serials_by_wtp(list, aps);
    list.clients
        .iter()
        .map(|c| Endpoint {
            mac: c.mac.clone(),
            address: c.ip.clone(),
            hostname: c.host.clone(),
            // The DHCP vendor class, as the lease list gives it.
            os_name: c.vci.clone(),
            interface: c.wlan.clone(),
            // The network's interface name: the network the lease list
            // names, where it has the client, is kept before this.
            fortiap_ssid: c.wlan.clone(),
            fortiap_name: None,
            fortiap_id: c.wtp.and_then(|w| serials.get(&w).cloned()),
            online: c.online,
            ..Endpoint::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WTP: &str =
        include_str!("../fixtures/fortigate_site/diagnose_wireless_controller_wlac_c_wtp.txt");
    const STA: &str =
        include_str!("../fixtures/fortigate_site/diagnose_wireless_controller_wlac_d_sta.txt");
    const STATUS: &str =
        include_str!("../fixtures/fortigate_site/get_wireless_controller_wtp_status.txt");

    #[test]
    fn each_access_point_of_the_controller_s_list_is_read_whole() {
        let aps = parse_wlac_wtp(WTP);
        assert_eq!(aps.len(), 2, "{aps:#?}");
        let lobby = &aps[0];
        assert_eq!(lobby.name, "LAB-AP-LOBBY");
        assert_eq!(lobby.serial.as_deref(), Some("FP231FFAKE00001"));
        assert_eq!(lobby.address.as_deref(), Some("192.0.2.41"));
        assert_eq!(lobby.mac.as_deref(), Some("025e00000041"));
        assert_eq!(
            lobby.software_version.as_deref(),
            Some("FP231F-v7.4.6-build0771")
        );
        assert!(lobby.connected);
        let up = lobby.uplink.as_ref().expect("the AP's LLDP");
        assert_eq!(up.device_id, "ARP-SW-A.example.net");
        assert_eq!(up.remote_interface.as_deref(), Some("Gi0/8"));
        assert_eq!(up.local_interface.as_deref(), Some("eth1"));
        assert_eq!(up.chassis_id.as_deref(), Some("025e00000005"));
        assert_eq!(lobby.uplink_port_id.as_deref(), Some("Gi0/8"));
        assert_eq!(
            lobby.uplink_port_description.as_deref(),
            Some("AP-LOBBY-uplink")
        );
        // Every radio the model has, the ones serving no client among them.
        let radios: Vec<(u8, &str, Option<&str>, Option<&str>)> = lobby
            .radios
            .iter()
            .map(|r| {
                (
                    r.id,
                    r.mode.as_str(),
                    r.base_bssid.as_deref(),
                    r.radio_type.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            radios,
            [
                (1, "AP", Some("025e000001b0"), Some("11AX_5G")),
                (2, "AP", Some("025e000001c0"), Some("11AX_5G")),
                (3, "AP", Some("025e000001d0"), Some("11N_2G")),
                (4, "Virtual Lan AP", None, None),
            ]
        );
        assert_eq!(lobby.radios[0].channel.as_deref(), Some("60"));
        let yard = &aps[1];
        assert_eq!(yard.name, "LAB-AP-YARD");
        assert_eq!(yard.serial.as_deref(), Some("FP231FFAKE00003"));
        assert_eq!(
            yard.radios
                .iter()
                .map(|r| r.mode.as_str())
                .collect::<Vec<_>>(),
            ["AP", "AP", "Monitor", "Virtual Lan AP"]
        );
        // A UniFi switch's port id names nothing: its description is the port.
        let up = yard.uplink.as_ref().unwrap();
        assert_eq!(up.device_id, "EDGE-SW");
        assert_eq!(up.remote_interface.as_deref(), Some("Port 3"));
        assert_eq!(yard.uplink_port_id, None);
        assert_eq!(
            up.addresses.first().map(|a| a.ip.as_str()),
            Some("192.0.2.50")
        );
    }

    /// The two lists say the same of each AP where both say it.
    #[test]
    fn the_controller_s_list_agrees_with_wtp_status() {
        let listed = parse_wlac_wtp(WTP);
        let status = crate::fortios::parse_wtp_status(STATUS);
        assert_eq!(listed.len(), status.len());
        for (a, b) in listed.iter().zip(&status) {
            assert_eq!(
                (
                    &a.name,
                    &a.serial,
                    &a.address,
                    &a.mac,
                    &a.software_version,
                    a.connected
                ),
                (
                    &b.name,
                    &b.serial,
                    &b.address,
                    &b.mac,
                    &b.software_version,
                    b.connected
                )
            );
            assert_eq!(a.uplink, b.uplink, "{}", a.name);
            assert_eq!(a.uplink_port_id, b.uplink_port_id);
            assert_eq!(a.uplink_port_description, b.uplink_port_description);
        }
        let merged = merge_access_points(listed.clone(), status);
        assert_eq!(merged, listed, "nothing the fuller list lacks");
    }

    #[test]
    fn an_access_point_only_one_list_has_is_kept_and_gaps_are_filled() {
        let mut listed = parse_wlac_wtp(WTP);
        listed[0].software_version = None;
        listed.truncate(1);
        let merged = merge_access_points(listed, crate::fortios::parse_wtp_status(STATUS));
        assert_eq!(merged.len(), 2);
        assert_eq!(
            merged[0].software_version.as_deref(),
            Some("FP231F-v7.4.6-build0771")
        );
        assert_eq!(merged[1].name, "LAB-AP-YARD");
        assert!(merge_access_points(Vec::new(), Vec::new()).is_empty());
    }

    #[test]
    fn a_refusal_lists_no_access_point_and_no_client() {
        let refused = "Unknown action 0\nCommand fail. Return code -1\n";
        assert!(parse_wlac_wtp(refused).is_empty());
        assert_eq!(parse_wlac_sta(refused), StationList::default());
    }

    #[test]
    fn clients_are_read_and_the_aps_own_bssids_are_not_clients() {
        let list = parse_wlac_sta(STA);
        let macs: Vec<&str> = list.clients.iter().map(|c| c.mac.as_str()).collect();
        assert_eq!(macs, ["025e00000021", "025e00000023", "025e00000035"]);
        assert_eq!(list.own_bssids.len(), 6);
        assert_eq!(list.own_bssids[0], (6, "025e000001d5".to_string()));
        let phone = &list.clients[0];
        assert_eq!(phone.wtp, Some(6));
        assert_eq!(phone.radio, Some(1));
        assert_eq!(phone.wlan.as_deref(), Some("guest-wifi"));
        assert_eq!(phone.vlan.as_deref(), Some("210"));
        assert_eq!(phone.ip.as_deref(), Some("198.51.100.21"));
        assert_eq!(phone.host.as_deref(), Some("phone-1"));
        assert_eq!(phone.vci, None, "an empty value is no value");
        assert_eq!(phone.signal, Some(-42));
        assert!(phone.online);
        assert_eq!(
            phone.ip6,
            ["fd00:0:0:21::3", "fe80::5eff:fe00:21"],
            "the address on the line and those carried on below it, once each"
        );
        let laptop = &list.clients[1];
        assert_eq!(
            laptop.vci.as_deref(),
            Some("udhcp 1.27.2"),
            "a value with a space"
        );
        assert_eq!(laptop.host, None);
        assert!(laptop.ip6.is_empty());
        assert_eq!(list.clients[2].ip6.len(), 3);
    }

    /// The controller numbers a client's AP 4, 5 and 6 where its AP list
    /// numbers them 1 and 2: the AP is the one whose radio the BSSID of
    /// that number belongs to. A number whose BSSIDs no listed AP has is
    /// no AP.
    #[test]
    fn a_client_s_access_point_is_found_by_the_bssids_of_its_number() {
        let aps = parse_wlac_wtp(WTP);
        let list = parse_wlac_sta(STA);
        let serials = serials_by_wtp(&list, &aps);
        assert_eq!(
            serials,
            BTreeMap::from([
                (4, "FP231FFAKE00003".to_string()),
                (6, "FP231FFAKE00001".to_string()),
            ])
        );
        let endpoints = station_endpoints(&list, &aps);
        type Placed<'a> = (&'a str, Option<&'a str>, Option<&'a str>, Option<&'a str>);
        let placed: Vec<Placed> = endpoints
            .iter()
            .map(|e| {
                (
                    e.mac.as_str(),
                    e.interface.as_deref(),
                    e.address.as_deref(),
                    e.fortiap_id.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            placed,
            [
                (
                    "025e00000021",
                    Some("guest-wifi"),
                    Some("198.51.100.21"),
                    Some("FP231FFAKE00001")
                ),
                (
                    "025e00000023",
                    Some("guest-wifi"),
                    Some("198.51.100.23"),
                    Some("FP231FFAKE00003")
                ),
                (
                    "025e00000035",
                    Some("staff-wifi"),
                    Some("203.0.113.9"),
                    None
                ),
            ]
        );
        assert_eq!(endpoints[1].os_name.as_deref(), Some("udhcp 1.27.2"));
        assert!(endpoints.iter().all(|e| e.online));
    }

    #[test]
    fn a_bssid_belongs_to_the_radio_it_lies_just_above() {
        assert_eq!(
            bssid_offset("02:5e:00:00:01:b0", "02:5e:00:00:01:b5"),
            Some(5)
        );
        assert_eq!(bssid_offset("025e000001b0", "025e000001b0"), Some(0));
        assert_eq!(bssid_offset("02:5e:00:00:01:b0", "02:5e:00:00:01:af"), None);
        assert_eq!(bssid_offset("02:5e:00:00:01:b0", "02:5e:00:00:01:c0"), None);
        assert_eq!(bssid_offset("00:00:00:00:00:00", "00:00:00:00:00:01"), None);
    }
}
