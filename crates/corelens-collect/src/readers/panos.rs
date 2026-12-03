//! PAN-OS over SSH: the operational commands its XML API answers in XML
//! and its CLI in text that no ntc template reads. Each reader takes the
//! XML when a reply is XML (the API's answer, or a CLI set to give it) and
//! the CLI's text otherwise. The text layouts are reconstructed from Palo
//! Alto Networks' CLI documentation and the simulated firewall's replies,
//! not from a captured device; each reader says which.

use serde_json::{json, Map, Value};

use super::text::{cells_by_spans, rule_spans};
use crate::tables::rows_from_xml;

/// A reply the XML API, or a CLI asked for XML, gave.
fn as_xml(raw: &str) -> Option<Vec<Value>> {
    let t = raw.trim_start();
    t.starts_with('<').then(|| rows_from_xml(t).unwrap_or_default())
}

/// Every table in a reply printed as a header over a rule of dashes (or of
/// `=`), each row a map from the header's words to the cell under them.
/// A table ends at a blank line or at a line that is no row of it.
fn tables(raw: &str) -> Vec<Vec<Map<String, Value>>> {
    let lines: Vec<&str> = raw.lines().collect();
    let rule = |l: &str| {
        let t = l.trim();
        !t.is_empty() && t.chars().all(|c| c == '-' || c == '=' || c == ' ') && t.chars().any(|c| c == '-' || c == '=')
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < lines.len() {
        if lines[i].trim().is_empty() || rule(lines[i]) || !rule(lines[i + 1]) {
            i += 1;
            continue;
        }
        let spans = rule_spans(&lines[i + 1].replace('=', "-"));
        let names: Vec<String> = cells_by_spans(lines[i], &spans).iter().map(|h| h.to_ascii_lowercase()).collect();
        let mut rows = Vec::new();
        let mut j = i + 2;
        while j < lines.len() && !lines[j].trim().is_empty() && !rule(lines[j]) {
            let cells = cells_by_spans(lines[j], &spans);
            let mut m = Map::new();
            for (n, c) in names.iter().zip(cells) {
                if !c.is_empty() && !m.contains_key(n) {
                    m.insert(n.clone(), json!(c));
                }
            }
            rows.push(m);
            j += 1;
        }
        out.push(rows);
        i = j;
    }
    out
}

fn cell<'a>(row: &'a Map<String, Value>, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|n| row.get(*n).and_then(Value::as_str)).filter(|v| !v.is_empty() && *v != "N/A")
}

/// `show routing fib`: each virtual router's forwarding entries, read by
/// the header over its rule (`id destination nexthop flags interface
/// mtu`), the router's name from the `virtual-router name:` line above. A
/// next hop of 0.0.0.0 is an attached network or host. Layout as the
/// simulated firewall prints it, after the CLI documentation.
pub fn routing_fib(raw: &str) -> Vec<Value> {
    if let Some(rows) = as_xml(raw) {
        return rows;
    }
    let raw = raw.replace("\r\n", "\n");
    let mut out = Vec::new();
    for section in raw.split("virtual-router name:").skip(1) {
        let vr = section.lines().next().unwrap_or("").trim().to_string();
        for row in tables(section).into_iter().flatten() {
            let (Some(dst), Some(iface)) = (cell(&row, &["destination"]), cell(&row, &["interface"])) else { continue };
            if !dst.contains('/') {
                continue;
            }
            let nh = cell(&row, &["nexthop"]).unwrap_or("0.0.0.0");
            let mut m = Map::new();
            m.insert("virtual_router".into(), json!(vr));
            m.insert("destination".into(), json!(dst));
            m.insert("nexthop".into(), json!(if nh == "0.0.0.0" || nh == "::" { "attached" } else { nh }));
            m.insert("interface".into(), json!(iface));
            if let Some(f) = cell(&row, &["flags"]) {
                m.insert("fib_flags".into(), json!(f));
            }
            if let Some(mtu) = cell(&row, &["mtu"]) {
                m.insert("mtu".into(), json!(mtu));
            }
            out.push(Value::Object(m));
        }
    }
    out
}

/// `show routing interface`: each routed interface with its virtual
/// router, zone and address. Layout as the simulated firewall prints it,
/// after the CLI documentation; an interface with no address (`N/A`) is
/// named without one.
pub fn routing_interface(raw: &str) -> Vec<Value> {
    if let Some(rows) = as_xml(raw) {
        return rows;
    }
    let mut out = Vec::new();
    for row in tables(&raw.replace("\r\n", "\n")).into_iter().flatten() {
        let Some(name) = cell(&row, &["name"]) else { continue };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        if let Some(a) = cell(&row, &["address", "ip address"]).filter(|a| a.contains('/')) {
            m.insert("address".into(), json!(a));
        }
        if let Some(vr) = cell(&row, &["virtual-router", "forwarding"]) {
            m.insert("vrf".into(), json!(vr.trim_start_matches("vr:")));
        }
        if let Some(z) = cell(&row, &["zone"]) {
            m.insert("zone".into(), json!(z));
        }
        out.push(Value::Object(m));
    }
    out
}

/// `show vpn tunnel`: each configured IPsec tunnel, its gateway and the
/// proxy IDs it carries. Header as the simulated firewall prints it; the
/// rows after the CLI documentation.
pub fn vpn_tunnel(raw: &str) -> Vec<Value> {
    if let Some(rows) = as_xml(raw) {
        return rows;
    }
    let mut out = Vec::new();
    for row in tables(&raw.replace("\r\n", "\n")).into_iter().flatten() {
        let Some(name) = cell(&row, &["name"]) else { continue };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("kind".into(), json!("ipsec"));
        for (from, to) in [("tnid", "tunnel_id"), ("gateway", "gateway"), ("local proxy ip", "local_proxy"), ("remote proxy ip", "remote_proxy"), ("proposals", "proposals")] {
            if let Some(v) = cell(&row, &[from]) {
                m.insert(to.into(), json!(v));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// `show vpn flow`: each IPsec tunnel's data-plane state (`active`,
/// `init`), its two ends and its tunnel interface. Header as the simulated
/// firewall prints it; the rows after the CLI documentation.
pub fn vpn_flow(raw: &str) -> Vec<Value> {
    if let Some(rows) = as_xml(raw) {
        return rows;
    }
    let mut out = Vec::new();
    for row in tables(&raw.replace("\r\n", "\n")).into_iter().flatten() {
        let Some(name) = cell(&row, &["name"]) else { continue };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("kind".into(), json!("ipsec"));
        for (from, to) in [("state", "state"), ("local-ip", "local_ip"), ("peer-ip", "remote_ip"), ("tunnel-i/f", "tunnel_interface"), ("monitor", "monitor"), ("id", "tunnel_id")] {
            if let Some(v) = cell(&row, &[from]) {
                m.insert(to.into(), json!(v));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// `show vpn ipsec-sa`: each IPsec security association up, the tunnel
/// it belongs to (`name(gateway)`), the peer and the algorithms. A tunnel
/// with an SA is up. Header as the simulated firewall prints it; the rows
/// after the CLI documentation.
pub fn vpn_ipsec_sa(raw: &str) -> Vec<Value> {
    if let Some(rows) = as_xml(raw) {
        return rows;
    }
    let mut out = Vec::new();
    for row in tables(&raw.replace("\r\n", "\n")).into_iter().flatten() {
        let Some(t) = cell(&row, &["tunnel(gateway)"]) else { continue };
        let (name, gateway) = match t.split_once('(') {
            Some((n, g)) => (n.trim(), Some(g.trim_end_matches(')').trim())),
            None => (t, None),
        };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("kind".into(), json!("ipsec"));
        m.insert("state".into(), json!("up"));
        if let Some(g) = gateway {
            m.insert("gateway".into(), json!(g));
        }
        for (from, to) in [("peer-address", "remote_ip"), ("algorithm", "algorithm"), ("tnid", "tunnel_id")] {
            if let Some(v) = cell(&row, &[from]) {
                m.insert(to.into(), json!(v));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// `show high-availability state`: this firewall and its peer as the two
/// members of an HA pair, each with its state (`active`, `passive`,
/// `active-primary`…), priority and management address, and the pair's
/// mode. `HA not enabled.` is no pair and no rows. Reconstructed from the
/// PAN-OS CLI and HA documentation, not from a captured device.
pub fn ha_state(raw: &str) -> Vec<Value> {
    if let Some(rows) = as_xml(raw) {
        return rows;
    }
    let mut mode: Option<String> = None;
    let mut members: Vec<Map<String, Value>> = Vec::new();
    let mut current: Option<usize> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        let section = match t {
            "Local Information:" => Some("local"),
            "Peer Information:" => Some("peer"),
            _ => None,
        };
        if let Some(s) = section {
            let mut m = Map::new();
            m.insert("kind".into(), json!("ha"));
            m.insert("member".into(), json!(s));
            members.push(m);
            current = Some(members.len() - 1);
            continue;
        }
        // A section at the group's level ends the member's.
        if line.starts_with("  ") && !line.starts_with("    ") && t.ends_with(':') {
            current = None;
        }
        let Some((k, v)) = t.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k == "Mode" && mode.is_none() && !v.is_empty() {
            mode = Some(v.to_string());
        }
        let Some(m) = current.map(|i| &mut members[i]) else { continue };
        if v.is_empty() {
            continue;
        }
        match k {
            // `active (last 5 days)`
            "State" => {
                m.insert("role".into(), json!(v.split_whitespace().next().unwrap_or(v).to_ascii_lowercase()));
            }
            "Priority" => {
                m.insert("priority".into(), json!(v));
            }
            "Management IPv4 Address" | "Management IP Address" => {
                m.insert("mgmt_ip".into(), json!(v.split('/').next().unwrap_or(v)));
            }
            "Connection status" => {
                m.insert("connection".into(), json!(v.to_ascii_lowercase()));
            }
            "Serial Num" | "Serial Number" => {
                m.insert("serial".into(), json!(v));
            }
            "Model" => {
                m.insert("model".into(), json!(v));
            }
            _ => {}
        }
    }
    members
        .into_iter()
        .map(|mut m| {
            if let Some(md) = &mode {
                m.insert("mode".into(), json!(md.to_ascii_lowercase()));
            }
            Value::Object(m)
        })
        .collect()
}

/// `show pbf rule all`: each policy-based forwarding rule, its state,
/// action, egress interface and next hop, read by the header over its
/// rule line. Reconstructed from the PAN-OS CLI documentation, not from a
/// captured device.
pub fn pbf_rules(raw: &str) -> Vec<Value> {
    if let Some(rows) = as_xml(raw) {
        return rows;
    }
    let mut out = Vec::new();
    for row in tables(&raw.replace("\r\n", "\n")).into_iter().flatten() {
        let Some(name) = cell(&row, &["rule", "name"]) else { continue };
        let mut m = Map::new();
        m.insert("rule_name".into(), json!(name));
        if let Some(id) = cell(&row, &["id"]) {
            m.insert("seq".into(), json!(id));
        }
        for (from, to) in [("rule state", "state"), ("action", "action"), ("egress if/vsys", "egress"), ("nexthop", "next_hop")] {
            if let Some(v) = cell(&row, &[from]) {
                m.insert(to.into(), json!(v));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::normalise;

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall: an active/passive pair seen from its active side.
    #[test]
    fn an_ha_pair_is_this_firewall_and_its_peer_with_their_states() {
        let raw = "Group 1:
  Mode: Active-Passive
  Local Information:
    Version: 1
    Mode: Active-Passive
    State: active (last 5 days)
    Device Information:
      Management IPv4 Address: 192.0.2.10/24
      Management IPv6 Address:
    Priority: 100
    Preemptive: no
  Peer Information:
    Connection status: up
    Version: 1
    Mode: Active-Passive
    State: passive (last 5 days)
    Device Information:
      Management IPv4 Address: 192.0.2.11/24
    Priority: 110
    Preemptive: no
  Configuration Synchronization:
    Enabled: yes
    Running Configuration: synchronized
";
        let rows = ha_state(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let n: Vec<_> = rows.iter().map(|r| normalise("ha_pair", r)).collect();
        assert_eq!((n[0].columns["kind"].as_str(), n[0].columns["member"].as_str(), n[0].columns["role"].as_str()), ("ha", "local", "active"));
        assert_eq!((n[1].columns["member"].as_str(), n[1].columns["role"].as_str()), ("peer", "passive"));
        assert_eq!(rows[1]["mgmt_ip"], "192.0.2.11");
        assert_eq!(rows[1]["connection"], "up");
        assert_eq!(rows[0]["mode"], "active-passive");
        assert!(ha_state("HA not enabled.\n").is_empty());
    }

    /// The header layouts as the simulated firewall prints them; the rows
    /// reconstructed from the CLI documentation's examples.
    #[test]
    fn an_ipsec_tunnel_is_named_with_its_peer_and_state() {
        let flow = "total tunnels configured:                                     1
filter - type IPSec, state any

total IPSec tunnel configured:                                1
total IPSec tunnel shown:                                     1

id      name                                                         state   monitor local-ip                                peer-ip                                 tunnel-i/f
------- ----                                                         -----   ------- --------                                -------                                 ----------
5       TUN-HQ                                                       active  up      203.0.113.10                            198.51.100.1                            tunnel.1
";
        let rows = vpn_flow(flow);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        let n = normalise("tunnel", &rows[0]);
        assert_eq!((n.columns["name"].as_str(), n.columns["state"].as_str(), n.columns["local_ip"].as_str(), n.columns["remote_ip"].as_str()), ("TUN-HQ", "active", "203.0.113.10", "198.51.100.1"));
        assert_eq!(rows[0]["tunnel_interface"], "tunnel.1");
        let sa = "GwID/client IP  TnID   Peer-Address           Tunnel(Gateway)                                Algorithm          SPI(in)  SPI(out) life(Sec/KB)             remain-time(Sec)
--------------  ----   ------------           ---------------                                ---------          -------  -------- ------------             ----------------
1               5      198.51.100.1           TUN-HQ(GW-HQ)                                  ESP/A128/SHA256    9A1B2C3D 4E5F6A7B 3600/Unlimited           2811

Show IPSec SA: Total 1 tunnels found. 1 ipsec sa found.
";
        let rows = vpn_ipsec_sa(sa);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!((rows[0]["name"].as_str(), rows[0]["gateway"].as_str(), rows[0]["remote_ip"].as_str(), rows[0]["state"].as_str()), (Some("TUN-HQ"), Some("GW-HQ"), Some("198.51.100.1"), Some("up")));
        let tunnel = "TnID    Name                                                    Gateway                           Local Proxy IP              Ptl:Port   Remote Proxy IP             Ptl:Port   Proposals
------- ----                                                    -------                           --------------              --------   ---------------             --------   ---------
5       TUN-HQ                                                  GW-HQ                             0.0.0.0/0                   0/0        0.0.0.0/0                   0/0        ESP tunnel  <PROP-1>

Show IPSec tunnel config: Total 1 tunnels found.
";
        let rows = vpn_tunnel(tunnel);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!((rows[0]["name"].as_str(), rows[0]["gateway"].as_str(), rows[0]["tunnel_id"].as_str()), (Some("TUN-HQ"), Some("GW-HQ"), Some("5")));
    }

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall.
    #[test]
    fn a_forwarding_rule_names_its_egress_and_next_hop() {
        let raw = "Rule       ID    Rule State Action   Egress IF/VSYS  NextHop
========== ===== ========== ======== =============== ===============
TO-ISP2    1     Active     Forward  ethernet1/4     198.51.100.65
";
        let rows = pbf_rules(raw);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        let n = normalise("policy_route", &rows[0]);
        assert_eq!((n.columns["seq"].as_str(), n.columns["action_if"].as_str(), n.columns["action_nh"].as_str()), ("1", "ethernet1/4", "198.51.100.65"));
        assert_eq!(n.extra["rule_name"], "TO-ISP2");
    }

    /// A reply in XML, as the API answers, is read as XML.
    #[test]
    fn an_xml_reply_is_read_as_xml() {
        let rows = routing_interface("<response status=\"success\"><result><dp0><ifnet><entry><name>ethernet1/1</name><addr>203.0.113.10/29</addr></entry><entry><name>ethernet1/2</name><addr>10.60.0.1/30</addr></entry></ifnet></dp0></result></response>");
        assert_eq!(rows.len(), 2, "{rows:#?}");
    }
}
