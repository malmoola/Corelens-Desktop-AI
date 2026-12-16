//! FortiGate replies about the hosts it serves, the switches it manages
//! and its own NICs, which no template reads.
//!
//! **Written against a real capture**: a FortiGate 60F on FortiOS 7.6.8.
//! The test fixtures keep each reply's layout exactly, spacing and tabs
//! included, with every hostname, serial, MAC and address replaced by an
//! invented one.

use serde_json::{json, Map, Value};

/// `execute dhcp lease-list`: an interface's name on a line of its own,
/// then a header and a row per lease. A row is `IP<tab>MAC<tab>` and then
/// cells in the header's fixed columns (`Hostname`, `VCI`, `SSID`, `AP`,
/// `SERVER-ID`, `Expiry`), any of which may be blank; a vendor class holds
/// spaces (`udhcp 1.33.1`). An `endpoint` row per lease, and an
/// `endpoint_profile` row where the client gave a name or a vendor class.
pub fn dhcp_lease_list(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut interface: Option<String> = None;
    let mut cols: Vec<(String, usize)> = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) && !line.contains('\t') {
            interface = Some(t.to_string());
            cols.clear();
            continue;
        }
        let tail = line.rsplit('\t').next().unwrap_or("");
        if t.starts_with("IP") && tail.starts_with("Hostname") {
            cols = ["Hostname", "VCI", "SSID", "AP", "SERVER-ID", "Expiry"]
                .iter()
                .filter_map(|h| tail.find(h).map(|at| (h.to_string(), at)))
                .collect();
            continue;
        }
        let cells: Vec<&str> = t.split('\t').collect();
        let (Some(ip), Some(mac)) = (cells.first(), cells.get(1)) else {
            continue;
        };
        if ip.parse::<std::net::IpAddr>().is_err() {
            continue;
        }
        let mac = mac.trim().to_ascii_lowercase();
        let cell = |name: &str| -> String {
            let Some(i) = cols.iter().position(|(h, _)| h == name) else {
                return String::new();
            };
            let from = cols[i].1.min(tail.len());
            let to = cols
                .get(i + 1)
                .map(|(_, at)| *at)
                .unwrap_or(tail.len())
                .min(tail.len());
            tail.get(from..to.max(from))
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let mut lease =
            json!({"_table": "endpoint", "mac": mac, "ip": ip.trim(), "seen_via": "dhcp"});
        if let Some(i) = &interface {
            lease["port"] = json!(i);
        }
        for (key, col) in [
            ("ssid", "SSID"),
            ("ap_serial", "AP"),
            ("server_id", "SERVER-ID"),
            ("expiry", "Expiry"),
        ] {
            let v = cell(col);
            if !v.is_empty() {
                lease[key] = json!(v);
            }
        }
        out.push(lease);
        let (host, vci) = (cell("Hostname"), cell("VCI"));
        if !host.is_empty() || !vci.is_empty() {
            let mut profile = json!({"_table": "endpoint_profile", "mac": mac});
            if let Some(i) = &interface {
                profile["interface"] = json!(i);
            }
            if !host.is_empty() {
                profile["host_name"] = json!(host);
            }
            if !vci.is_empty() {
                profile["vendor_class"] = json!(vci);
            }
            out.push(profile);
        }
    }
    out
}

/// The value of an attribute line of `diagnose user device list`, quoted
/// (`hardware vendor 'Apple'  src http  id 1715  weight 128`), and the
/// source after it.
fn attribute<'a>(line: &'a str, key: &str) -> Option<(&'a str, &'a str)> {
    let rest = line.strip_prefix(key)?.strip_prefix(" '")?;
    let (value, after) = rest.split_once('\'')?;
    let src = after
        .split_whitespace()
        .skip_while(|w| *w != "src")
        .nth(1)
        .unwrap_or("");
    Some((value, src))
}

/// `diagnose user device list`: the devices the FortiGate has identified,
/// each a `MAC  gen …` line and indented lines under it: `created …  seen
/// Ns  <interface>  gen …`, `ip A  src arp`, and quoted attributes each
/// with the source it was learned from. A host name, vendor, OS or type
/// learned by LLDP or CDP is one of the FortiGate's own neighbours telling
/// it who it is. This replaces `diagnose lldprx`, which 7.6.8 does not
/// have, and `diagnose user-device-store device memory list`, which stops
/// at a `(y/n)` prompt. The list names no port at either end, so a
/// neighbour is recorded as what it is, not as a cable: an `endpoint` row
/// per device and an `endpoint_profile` row with what was learned of it.
pub fn user_device_list(raw: &str) -> Vec<Value> {
    #[derive(Default)]
    struct Device {
        mac: String,
        interface: Option<String>,
        ip: Option<String>,
        attrs: Vec<(String, String, String)>,
    }
    let mut devices: Vec<Device> = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        let indent = line.len() - line.trim_start().len();
        let first = t.split_whitespace().next().unwrap_or("");
        if indent <= 2 && first.len() == 17 && first.matches(':').count() == 5 {
            devices.push(Device {
                mac: first.to_ascii_lowercase(),
                ..Default::default()
            });
            continue;
        }
        let Some(d) = devices.last_mut() else {
            continue;
        };
        if t.starts_with("created ") {
            let w: Vec<&str> = t.split_whitespace().collect();
            d.interface = w
                .iter()
                .position(|x| *x == "seen")
                .and_then(|i| w.get(i + 2))
                .filter(|x| **x != "gen")
                .map(|x| x.to_string());
        } else if let Some(rest) = t.strip_prefix("ip ") {
            d.ip = rest
                .split_whitespace()
                .next()
                .filter(|a| a.parse::<std::net::IpAddr>().is_ok())
                .map(str::to_string);
        } else {
            for key in [
                "hardware vendor",
                "hardware version",
                "software version",
                "type",
                "family",
                "os",
                "host",
            ] {
                if let Some((v, src)) = attribute(t, key) {
                    d.attrs
                        .push((key.to_string(), v.to_string(), src.to_string()));
                    break;
                }
            }
        }
    }
    let mut out = Vec::new();
    for d in devices {
        let mut seen = json!({"_table": "endpoint", "mac": d.mac, "seen_via": "device list"});
        if let Some(i) = &d.interface {
            seen["port"] = json!(i);
        }
        if let Some(ip) = &d.ip {
            seen["ip"] = json!(ip);
        }
        out.push(seen);
        if d.attrs.is_empty() {
            continue;
        }
        let get = |k: &str| {
            d.attrs
                .iter()
                .find(|(key, _, _)| key == k)
                .map(|(_, v, _)| v.as_str())
        };
        let mut p = Map::new();
        p.insert("_table".into(), json!("endpoint_profile"));
        p.insert("mac".into(), json!(d.mac));
        if let Some(i) = &d.interface {
            p.insert("interface".into(), json!(i));
        }
        let neighbour = d
            .attrs
            .iter()
            .map(|(_, _, src)| src.as_str())
            .find(|s| *s == "lldp" || *s == "cdp");
        if let Some(host) = get("host") {
            p.insert("host_name".into(), json!(host));
            if neighbour.is_some() {
                p.insert("system_name".into(), json!(host));
            }
        }
        if let Some(v) = get("hardware vendor") {
            p.insert("vendor".into(), json!(v));
        }
        if let Some(v) = get("hardware version").or(get("family")) {
            p.insert("platform".into(), json!(v));
        }
        let os = match (get("os"), get("software version")) {
            (Some(os), Some(v)) => Some(format!("{os} {v}")),
            (Some(os), None) => Some(os.to_string()),
            (None, Some(v)) => Some(v.to_string()),
            (None, None) => None,
        };
        if let Some(os) = os {
            p.insert("system_description".into(), json!(os));
        }
        if let Some(v) = get("type") {
            p.insert("capabilities".into(), json!(v));
        }
        if let Some(n) = neighbour {
            p.insert("learned_by".into(), json!(n));
        }
        out.push(Value::Object(p));
    }
    out
}

/// `execute switch-controller get-conn-status`: the FortiLink interface,
/// then a row per managed switch under `SWITCH-ID  VERSION  STATUS  FLAG
/// ADDRESS  JOIN-TIME  SERIAL`. A switch whose status ends `/Up` is a
/// neighbour on the FortiLink interface; one `Authorized/Down` — FortiLink
/// not up, the switch offline — is nothing on the wire, as the API's
/// reading of the same list has it.
pub fn switch_conn_status(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut fortilink: Option<String> = None;
    let mut in_table = false;
    for line in raw.lines() {
        let t = line.trim();
        if let Some((k, v)) = t.split_once(':') {
            if k.trim() == "FortiLink interface" {
                fortilink = Some(v.trim().to_string());
                continue;
            }
        }
        if t.starts_with("SWITCH-ID") {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        if t.is_empty() || t.starts_with("Flags:") {
            in_table = false;
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        let (Some(id), Some(status)) = (w.first(), w.get(2)) else {
            continue;
        };
        if !status.ends_with("/Up") {
            continue;
        }
        let mut row = json!({"neighbor_name": id, "proto": "fortilink"});
        if let Some(i) = &fortilink {
            row["local_interface"] = json!(i);
        }
        if let Some(ip) = w[3..]
            .iter()
            .find(|x| x.parse::<std::net::Ipv4Addr>().is_ok())
        {
            row["management_ip"] = json!(ip);
        }
        if let Some(serial) = w.last().filter(|_| w.len() > 3) {
            row["serial"] = json!(serial);
        }
        out.push(row);
    }
    out
}

/// `get hardware nic` with no name: a row per NIC the device lists, with
/// its `name`, which is what `get hardware nic <name>` is then asked with.
/// Read by the parser the classic crawl reads the same reply with.
pub fn hardware_nic_list(raw: &str) -> Vec<Value> {
    corelens_discover::fortios::parse_hardware_nic_list(raw)
        .into_iter()
        .map(|name| json!({"name": name}))
        .collect()
}

/// `get hardware nic <name>`: one row with `mac`, the address the port
/// answers with, and `permanent_mac` where the one it was made with
/// differs. The reply does not name the NIC; the row is given the name it
/// was asked with by the run. A reply that gives no address (a name that
/// is no NIC is refused) is no row. Read by the parser the classic crawl
/// reads the same reply with.
pub fn hardware_nic(raw: &str) -> Vec<Value> {
    let Some(nic) = corelens_discover::fortios::parse_hardware_nic(raw) else {
        return Vec::new();
    };
    let mut row = json!({"mac": nic.mac});
    if let Some(permanent) = nic.permanent_mac {
        row["permanent_mac"] = json!(permanent);
    }
    vec![row]
}

/// `show system virtual-switch`: a FortiGate's hardware switches, read by
/// the parser the classic crawl reads the same reply with. An `interface`
/// row for each hardware switch with its `members`, and one for each of
/// its ports naming the switch it is a port of (`hardware_switch`): a
/// neighbour heard on `internal2` is on the `internal` network.
pub fn virtual_switch(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for g in corelens_discover::fortigate_ports::parse_virtual_switches(raw) {
        let members: Vec<&str> = g.members.iter().map(|m| m.port.as_str()).collect();
        out.push(json!({"name": g.name, "type": "hard-switch", "members": members}));
        for m in &members {
            out.push(json!({"name": m, "hardware_switch": g.name}));
        }
    }
    out
}

/// `diagnose netlink aggregate list`: a `lag` row per aggregate with its
/// `name`, which `diagnose netlink aggregate name <name>` is then asked
/// with, its LACP mode and whether it is up. Read by the parser the
/// classic crawl reads the same reply with.
pub fn aggregate_list(raw: &str) -> Vec<Value> {
    corelens_discover::fortigate_ports::parse_aggregate_list(raw)
        .into_iter()
        .map(|g| {
            let mut row = json!({"name": g.name});
            if let Some(m) = g.lacp_mode {
                row["proto"] = json!(if m == "static" {
                    "static".to_string()
                } else {
                    format!("lacp {m}")
                });
            }
            if let Some(up) = g.up {
                row["state"] = json!(if up { "up" } else { "down" });
            }
            row
        })
        .collect()
}

/// `diagnose netlink aggregate name <name>`: one `lag` row with the
/// aggregate's `members` and each member's link state
/// (`member_states`). The reply does not name the aggregate; the row is
/// given the name it was asked with by the run. Read by the parser the
/// classic crawl reads the same reply with.
pub fn aggregate(raw: &str) -> Vec<Value> {
    let members = corelens_discover::fortigate_ports::parse_aggregate_members(raw);
    if members.is_empty() {
        return Vec::new();
    }
    let states: Map<String, Value> = members
        .iter()
        .filter_map(|m| {
            m.up.map(|up| (m.port.clone(), json!(if up { "up" } else { "down" })))
        })
        .collect();
    let names: Vec<&str> = members.iter().map(|m| m.port.as_str()).collect();
    vec![json!({"members": names, "member_states": states})]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 60F's hardware switch and its FortiLink aggregate, as the
    /// collection stores them: the switch with its ports and each port
    /// naming its switch; the aggregate down, static, its one member down.
    #[test]
    fn a_fortigate_s_hardware_switch_and_aggregate_are_read() {
        let site = |f: &str| {
            std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../corelens-discover/fixtures/fortigate_site")
                    .join(f),
            )
            .unwrap()
        };
        let rows = crate::readers::read(
            "fortios_virtual_switch",
            &site("show_system_virtual_switch.txt"),
        )
        .unwrap();
        assert_eq!(rows.len(), 6, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"name": "internal", "type": "hard-switch",
                   "members": ["a", "internal1", "internal2", "internal3", "internal4"]})
        );
        assert_eq!(
            rows[3],
            json!({"name": "internal2", "hardware_switch": "internal"})
        );
        let list = crate::readers::read(
            "fortios_aggregate_list",
            &site("diagnose_netlink_aggregate_list.txt"),
        )
        .unwrap();
        assert_eq!(
            list,
            [json!({"name": "Fortilink", "proto": "static", "state": "down"})]
        );
        let one = crate::readers::read(
            "fortios_aggregate",
            &site("diagnose_netlink_aggregate_name_fortilink.txt"),
        )
        .unwrap();
        assert_eq!(
            one,
            [json!({"members": ["b"], "member_states": {"b": "down"}})]
        );
        for reader in [
            "fortios_virtual_switch",
            "fortios_aggregate_list",
            "fortios_aggregate",
        ] {
            assert!(crate::readers::read(reader, "Unknown action 0\n")
                .unwrap()
                .is_empty());
        }
    }

    /// The list as the device prints it: a heading and a tab before each
    /// name. Every name is invented.
    #[test]
    fn the_nic_list_gives_each_name_once() {
        let raw =
            "The following NICs are available:\n\ta\n\tb\n\tdmz\n\tinternal\n\tinternal1\n\twan1\n";
        let names: Vec<String> = hardware_nic_list(raw)
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["a", "b", "dmz", "internal", "internal1", "wan1"]);
        // A refusal lists nothing, and neither does a line of several words.
        assert!(hardware_nic_list("Command fail. Return code -1\n").is_empty());
        assert!(
            hardware_nic_list("The following NICs are available:\n\tno such thing\n").is_empty()
        );
        assert!(hardware_nic_list("\twan1\n").is_empty());
    }

    /// One NIC as the device prints it, the two address lines without a
    /// colon. Every value is invented.
    #[test]
    fn a_nic_s_current_address_is_its_mac() {
        let raw = "Description         :FortiASIC NP6XLITE Adapter
Driver Name         :FortiASIC NP6XLITE Driver
Board               :60F
lif id              :4
Current_HWaddr       02:5E:00:00:00:01
Permanent_HWaddr     02:5e:00:00:00:01
========== Link Status ==========
Admin               :up
netdev status       :up
Speed               :1000
Duplex              :Full
link_status         :Up
============ Counters ===========
Rx Pkts             :1234
";
        assert_eq!(hardware_nic(raw), vec![json!({"mac": "02:5e:00:00:00:01"})]);
        // A port given another address keeps the one it was made with beside it.
        let changed = raw.replace(
            "Permanent_HWaddr     02:5e:00:00:00:01",
            "Permanent_HWaddr     02:5e:00:00:00:09",
        );
        assert_eq!(
            hardware_nic(&changed),
            vec![json!({"mac": "02:5e:00:00:00:01", "permanent_mac": "02:5e:00:00:00:09"})]
        );
        // A name that is no NIC is refused, and is no row.
        assert!(hardware_nic("Command fail. Return code -27\n").is_empty());
        assert!(hardware_nic("Current_HWaddr       not-an-address\n").is_empty());
    }

    #[test]
    fn a_lease_s_blank_cells_stay_blank_and_a_vendor_class_keeps_its_spaces() {
        let raw = "Guest_WLAN
  IP\t\tMAC-Address\t\tHostname            VCI                 SSID                AP                  SERVER-ID           Expiry
  10.60.1.11\t02:6a:00:00:73:c0\tphone-a                                 LAB-SSID            FP231FFAKE00001     22                  Tue Dec 15 00:10:09 2026
  10.60.1.27\t02:6a:00:00:92:71\tLAPTOP-B            MSFT 5.0            LAB-SSID            PU431FFAKE00002     22                  Tue Dec 15 21:40:51 2026
  10.60.1.3\t02:6a:00:00:0e:ba\t                    udhcp 1.33.1        LAB-SSID            PU431FFAKE00002     22                  Sat Dec 19 02:34:11 2026
  10.60.1.2\t02:6a:00:00:7b:c9\t                                        LAB-SSID            PU431FFAKE00002     22                  Sat Dec 19 17:19:14 2026
lab
  IP\t\tMAC-Address\t\tHostname            VCI                 SSID                AP                  SERVER-ID           Expiry
  10.61.0.2\t02:6a:00:00:01:d9\tEDGE-ROUTER         udhcp 1.33.2                                                23                  Sun Dec 20 06:49:31 2026
";
        let rows = dhcp_lease_list(raw);
        let of = |t: &str| -> Vec<&Value> { rows.iter().filter(|r| r["_table"] == t).collect() };
        assert_eq!(
            of("endpoint"),
            vec![
                &json!({"_table": "endpoint", "mac": "02:6a:00:00:73:c0", "ip": "10.60.1.11", "seen_via": "dhcp", "port": "Guest_WLAN",
                        "ssid": "LAB-SSID", "ap_serial": "FP231FFAKE00001", "server_id": "22", "expiry": "Tue Dec 15 00:10:09 2026"}),
                &json!({"_table": "endpoint", "mac": "02:6a:00:00:92:71", "ip": "10.60.1.27", "seen_via": "dhcp", "port": "Guest_WLAN",
                        "ssid": "LAB-SSID", "ap_serial": "PU431FFAKE00002", "server_id": "22", "expiry": "Tue Dec 15 21:40:51 2026"}),
                &json!({"_table": "endpoint", "mac": "02:6a:00:00:0e:ba", "ip": "10.60.1.3", "seen_via": "dhcp", "port": "Guest_WLAN",
                        "ssid": "LAB-SSID", "ap_serial": "PU431FFAKE00002", "server_id": "22", "expiry": "Sat Dec 19 02:34:11 2026"}),
                &json!({"_table": "endpoint", "mac": "02:6a:00:00:7b:c9", "ip": "10.60.1.2", "seen_via": "dhcp", "port": "Guest_WLAN",
                        "ssid": "LAB-SSID", "ap_serial": "PU431FFAKE00002", "server_id": "22", "expiry": "Sat Dec 19 17:19:14 2026"}),
                &json!({"_table": "endpoint", "mac": "02:6a:00:00:01:d9", "ip": "10.61.0.2", "seen_via": "dhcp", "port": "lab",
                        "server_id": "23", "expiry": "Sun Dec 20 06:49:31 2026"}),
            ]
        );
        assert_eq!(
            of("endpoint_profile"),
            vec![
                &json!({"_table": "endpoint_profile", "mac": "02:6a:00:00:73:c0", "interface": "Guest_WLAN", "host_name": "phone-a"}),
                &json!({"_table": "endpoint_profile", "mac": "02:6a:00:00:92:71", "interface": "Guest_WLAN", "host_name": "LAPTOP-B", "vendor_class": "MSFT 5.0"}),
                &json!({"_table": "endpoint_profile", "mac": "02:6a:00:00:0e:ba", "interface": "Guest_WLAN", "vendor_class": "udhcp 1.33.1"}),
                &json!({"_table": "endpoint_profile", "mac": "02:6a:00:00:01:d9", "interface": "lab", "host_name": "EDGE-ROUTER", "vendor_class": "udhcp 1.33.2"}),
            ]
        );
    }

    #[test]
    fn a_device_learned_by_lldp_is_a_neighbour_named_not_a_cable() {
        let raw = "hosts
  02:6b:00:00:c4:a9  gen 126  scan off
    created 2658951s  gen 1  seen 1s  lan  gen 1
    ip 10.62.0.112  src lldp
    hardware vendor 'Ubiquiti'  src lldp  id 5184  weight 255
    type 'Switch'  src lldp  id 5184  weight 255
    family 'UniFi'  src lldp  id 5184  weight 255
    os 'UniFi'  src lldp  id 5184  weight 255
    hardware version 'USL8L'  src lldp  id 5184  weight 255
    host 'ACC-SW-3'  src lldp
  02:6b:00:00:69:4e  gen 147590  scan on
    created 2658865s  gen 60  seen 0s  Home_WLAN  gen 18304
  02:6b:00:00:42:eb  gen 148149  scan off
    created 2658924s  gen 12  seen 584497s  Home_WLAN  gen 14862
    ip 10.62.14.26  src arp
    os 'Windows'  src http  id 1077  weight 130
    software version '10/11'  src http  id 1453  weight 130
    host 'DESK-7'  src dhcp
";
        assert_eq!(
            user_device_list(raw),
            vec![
                json!({"_table": "endpoint", "mac": "02:6b:00:00:c4:a9", "seen_via": "device list", "port": "lan", "ip": "10.62.0.112"}),
                json!({"_table": "endpoint_profile", "mac": "02:6b:00:00:c4:a9", "interface": "lan", "host_name": "ACC-SW-3",
                       "system_name": "ACC-SW-3", "vendor": "Ubiquiti", "platform": "USL8L", "system_description": "UniFi",
                       "capabilities": "Switch", "learned_by": "lldp"}),
                json!({"_table": "endpoint", "mac": "02:6b:00:00:69:4e", "seen_via": "device list", "port": "Home_WLAN"}),
                json!({"_table": "endpoint", "mac": "02:6b:00:00:42:eb", "seen_via": "device list", "port": "Home_WLAN", "ip": "10.62.14.26"}),
                json!({"_table": "endpoint_profile", "mac": "02:6b:00:00:42:eb", "interface": "Home_WLAN", "host_name": "DESK-7",
                       "system_description": "Windows 10/11"}),
            ]
        );
    }

    #[test]
    fn a_fortigate_vlan_interface_keeps_its_parent_after_its_ipv6_block() {
        let raw = "config system interface
    edit \"Staff_WLAN\"
        set vdom \"root\"
        set ip 10.63.1.1 255.255.255.0
        set allowaccess ping https
        set role lan
        set snmp-index 18
        config ipv6
            set ip6-address fd00:63:1::1/64
            set ip6-send-adv enable
        end
        set interface \"lan\"
        set vlanid 210
    next
end
";
        assert_eq!(
            crate::readers::read("fortios_system_interface_config", raw).unwrap(),
            vec![
                json!({"name": "Staff_WLAN", "vdom": "root", "ip": "10.63.1.1", "netmask": "255.255.255.0", "parent": "lan", "vlan": "210"})
            ]
        );
    }

    #[test]
    fn a_managed_switch_offline_over_fortilink_is_no_neighbour() {
        let down = "Managed-devices in current vdom root:

FortiLink interface : flink
SWITCH-ID                             VERSION           STATUS         FLAG   ADDRESS              JOIN-TIME            SERIAL
S224EFAKE0000001                      N/A               Authorized/Down 2                    N/A                         S224EFAKE0000001

\t Flags: C=config sync, U=upgrading, S=staged, D=delayed reboot pending, E=config sync error, 2=L2, 3=L3, V=VXLAN, T=tunnel, X=External
\t Managed-Switches: 1 (UP: 0 DOWN: 1 MAX: 24)
";
        assert!(switch_conn_status(down).is_empty());
        let up = down.replace(
            "N/A               Authorized/Down 2                    N/A                ",
            "S224EN-v7.6.1     Authorized/Up   2     10.255.1.2           Mon Dec 14 10:00:00 2026",
        );
        assert_eq!(
            switch_conn_status(&up),
            vec![
                json!({"neighbor_name": "S224EFAKE0000001", "proto": "fortilink", "local_interface": "flink",
                        "management_ip": "10.255.1.2", "serial": "S224EFAKE0000001"})
            ]
        );
    }
}
