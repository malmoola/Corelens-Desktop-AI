//! PAN-OS over SSH: the operational commands its XML API answers in XML
//! and its CLI in text that no ntc template reads. Each reader takes the
//! XML when a reply is XML (the API's answer, or a CLI set to give it) and
//! the CLI's text otherwise. The text layouts are reconstructed from Palo
//! Alto Networks' CLI documentation and the simulated firewall's replies,
//! not from a captured device; each reader says which.
//!
//! The readers [`reads_api_xml`] names give the API's XML the same keys
//! as the CLI's text — the text's header words and the XML's element
//! names are both looked up — so a collection over the XML API fills the
//! same tables as one over SSH. Their XML shapes are reconstructed from
//! the XML API documentation, not from a captured firewall.

use serde_json::{json, Map, Value};

use super::text::{cells, cells_by_spans, is_rule, rule_spans};
use crate::tables::rows_from_xml;

/// A reply the XML API, or a CLI asked for XML, gave.
fn as_xml(raw: &str) -> Option<Vec<Value>> {
    let t = raw.trim_start();
    t.starts_with('<')
        .then(|| rows_from_xml(t).unwrap_or_default())
}

/// Every table in a reply printed as a header over a rule of dashes (or of
/// `=`), each row a map from the header's words to the cell under them.
/// A table ends at a blank line or at a line that is no row of it.
fn tables(raw: &str) -> Vec<Vec<Map<String, Value>>> {
    let lines: Vec<&str> = raw.lines().collect();
    let rule = |l: &str| {
        let t = l.trim();
        !t.is_empty()
            && t.chars().all(|c| c == '-' || c == '=' || c == ' ')
            && t.chars().any(|c| c == '-' || c == '=')
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < lines.len() {
        if lines[i].trim().is_empty() || rule(lines[i]) || !rule(lines[i + 1]) {
            i += 1;
            continue;
        }
        let spans = rule_spans(&lines[i + 1].replace('=', "-"));
        let names: Vec<String> = cells_by_spans(lines[i], &spans)
            .iter()
            .map(|h| h.to_ascii_lowercase())
            .collect();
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
    names.iter().find_map(|n| {
        row.get(*n)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty() && *v != "N/A")
    })
}

/// Each `entry` of an XML answer that sits inside no other entry, as one
/// map: its attributes and every leaf under it by its path, lower-case
/// with `-` as `_` (`<prefix-counter><entry><incoming-accepted>` is
/// `prefix_counter_entry_incoming_accepted`); a leaf met twice is the
/// values joined by `, `. `None` when the reply is not XML.
fn xml_entries(raw: &str) -> Option<Vec<Map<String, Value>>> {
    let t = raw.trim_start();
    if !t.starts_with('<') {
        return None;
    }
    let Ok(doc) = roxmltree::Document::parse(t.trim_end()) else {
        return Some(Vec::new());
    };
    let is_entry = |n: &roxmltree::Node| n.is_element() && n.has_tag_name("entry");
    let mut out = Vec::new();
    for e in doc
        .descendants()
        .filter(|n| is_entry(n) && !n.ancestors().skip(1).any(|a| is_entry(&a)))
    {
        let mut m = Map::new();
        xml_leaves(e, "", 0, &mut m);
        out.push(m);
    }
    Some(out)
}

fn xml_key(prefix: &str, name: &str) -> String {
    let k = name.to_ascii_lowercase().replace('-', "_");
    if prefix.is_empty() {
        k
    } else {
        format!("{prefix}_{k}")
    }
}

/// How deep an entry's fields are read: PAN-OS's own stay under ten, and a
/// reply that nests without end would use up the stack.
const MAX_NESTING: usize = 32;

fn xml_leaves(node: roxmltree::Node, prefix: &str, depth: usize, out: &mut Map<String, Value>) {
    for a in node.attributes() {
        push_leaf(out, xml_key(prefix, a.name()), a.value());
    }
    for c in node.children().filter(|c| c.is_element()) {
        let k = xml_key(prefix, c.tag_name().name());
        let nested = c.children().any(|g| g.is_element());
        if nested || c.attributes().next().is_some() {
            if depth < MAX_NESTING {
                xml_leaves(c, &k, depth + 1, out);
            }
        }
        if !nested {
            push_leaf(out, k, c.text().unwrap_or(""));
        }
    }
}

fn push_leaf(out: &mut Map<String, Value>, key: String, value: &str) {
    let v = value.trim();
    if v.is_empty() {
        return;
    }
    match out.get_mut(&key) {
        Some(Value::String(s)) => {
            s.push_str(", ");
            s.push_str(v);
        }
        _ => {
            out.insert(key, json!(v));
        }
    }
}

/// The rows of a reply: the XML API's entries, or every table of the
/// CLI's text by its header words.
fn rows_of(raw: &str) -> Vec<Map<String, Value>> {
    xml_entries(raw).unwrap_or_else(|| {
        tables(&raw.replace("\r\n", "\n"))
            .into_iter()
            .flatten()
            .collect()
    })
}

/// `to` from the first of `from` the row has.
fn copy(row: &Map<String, Value>, m: &mut Map<String, Value>, pairs: &[(&[&str], &str)]) {
    for (from, to) in pairs {
        if let Some(v) = cell(row, from) {
            m.insert((*to).into(), json!(v));
        }
    }
}

/// An address with a port after it (`198.51.100.1:179`, `192.0.2.10/500`)
/// as the address alone.
fn without_port(v: &str) -> &str {
    let v = v.trim();
    if v.parse::<std::net::IpAddr>().is_ok() {
        return v;
    }
    match v.rsplit_once([':', '/']) {
        Some((a, p))
            if p.chars().all(|c| c.is_ascii_digit())
                && a.trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok() =>
        {
            a.trim_matches(['[', ']'])
        }
        _ => v,
    }
}

fn is_ip(v: &str) -> bool {
    v.trim().parse::<std::net::IpAddr>().is_ok()
}

/// A value written with its index after it (`default (id 1)`) as the name.
fn without_id(v: &str) -> &str {
    match v.find(" (id ") {
        Some(i) => v[..i].trim(),
        None => v.trim(),
    }
}

/// The readers whose XML branch gives the API's answer the keys their
/// text branch gives, which the XML API collector may therefore ask.
pub fn reads_api_xml(reader: &str) -> bool {
    matches!(
        reader,
        "panos_routing_interface"
            | "panos_vpn_tunnel"
            | "panos_vpn_flow"
            | "panos_vpn_ipsec_sa"
            | "panos_vpn_ike_sa"
            | "panos_vpn_gateway"
            | "panos_vlan_all"
            | "panos_ospf_neighbor"
            | "panos_bgp_peer"
    )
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
            let (Some(dst), Some(iface)) =
                (cell(&row, &["destination"]), cell(&row, &["interface"]))
            else {
                continue;
            };
            if !dst.contains('/') {
                continue;
            }
            let nh = cell(&row, &["nexthop"]).unwrap_or("0.0.0.0");
            let mut m = Map::new();
            m.insert("virtual_router".into(), json!(vr));
            m.insert("destination".into(), json!(dst));
            m.insert(
                "nexthop".into(),
                json!(if nh == "0.0.0.0" || nh == "::" {
                    "attached"
                } else {
                    nh
                }),
            );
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
    let mut out = Vec::new();
    for row in rows_of(raw) {
        let Some(name) = cell(&row, &["name"]) else {
            continue;
        };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        if let Some(a) = cell(
            &row,
            &["address", "ip address", "addr", "addr_member", "ip"],
        )
        .filter(|a| a.contains('/'))
        {
            m.insert("address".into(), json!(a));
        }
        if let Some(vr) = cell(
            &row,
            &[
                "virtual-router",
                "forwarding",
                "fwd",
                "vr",
                "virtual_router",
            ],
        ) {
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
/// rows after the CLI documentation. Over the API each entry's traffic
/// selectors are `TSi_*` and `TSr_*`.
pub fn vpn_tunnel(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for row in rows_of(raw) {
        let Some(name) = cell(&row, &["name"]) else {
            continue;
        };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("kind".into(), json!("ipsec"));
        copy(
            &row,
            &mut m,
            &[
                (&["tnid", "id"], "tunnel_id"),
                (&["gateway", "gw"], "gateway"),
                (&["local proxy ip"], "local_proxy"),
                (&["remote proxy ip"], "remote_proxy"),
                (&["proposals"], "proposals"),
            ],
        );
        for (side, to) in [("tsi", "local_proxy"), ("tsr", "remote_proxy")] {
            if let Some(ip) = cell(&row, &[&format!("{side}_ip")]) {
                let prefix = cell(&row, &[&format!("{side}_prefix")]).unwrap_or("32");
                m.insert(to.into(), json!(format!("{ip}/{prefix}")));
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
    let mut out = Vec::new();
    for row in rows_of(raw) {
        let Some(name) = cell(&row, &["name"]) else {
            continue;
        };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("kind".into(), json!("ipsec"));
        copy(
            &row,
            &mut m,
            &[
                (&["state"], "state"),
                (&["local-ip", "localip", "local_ip"], "local_ip"),
                (&["peer-ip", "peerip", "peer_ip"], "remote_ip"),
                (&["tunnel-i/f", "inner_if"], "tunnel_interface"),
                (&["outer_if"], "outer_interface"),
                (&["monitor", "mon"], "monitor"),
                (&["id"], "tunnel_id"),
            ],
        );
        out.push(Value::Object(m));
    }
    out
}

/// `show vpn ipsec-sa`: each IPsec security association up, the tunnel
/// it belongs to (`name(gateway)`), the peer and the algorithms. A tunnel
/// with an SA is up. Header as the simulated firewall prints it; the rows
/// after the CLI documentation.
pub fn vpn_ipsec_sa(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for row in rows_of(raw) {
        let (name, gateway) = match cell(&row, &["tunnel(gateway)"]) {
            Some(t) => match t.split_once('(') {
                Some((n, g)) => (n.trim(), Some(g.trim_end_matches(')').trim())),
                None => (t, None),
            },
            None => match cell(&row, &["name", "tunnel"]) {
                Some(n) => (n, cell(&row, &["gateway", "gw"])),
                None => continue,
            },
        };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("kind".into(), json!("ipsec"));
        m.insert("state".into(), json!("up"));
        if let Some(g) = gateway {
            m.insert("gateway".into(), json!(g));
        }
        copy(
            &row,
            &mut m,
            &[
                (&["peer-address", "peerip", "peer_ip"], "remote_ip"),
                (&["algorithm"], "algorithm"),
                (&["tnid", "tid"], "tunnel_id"),
                (&["remain-time(sec)", "remain"], "remaining_secs"),
            ],
        );
        if !m.contains_key("algorithm") {
            let parts: Vec<&str> = ["proto", "enc", "hash"]
                .iter()
                .filter_map(|k| cell(&row, &[k]))
                .collect();
            if !parts.is_empty() {
                m.insert("algorithm".into(), json!(parts.join("/")));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// Whether an IKE SA's own state word says it is established: an SA the
/// firewall lists is one it holds, so no word, or a number (IKEv1's state
/// code), is established too.
fn ike_up(state: Option<&str>) -> bool {
    let Some(s) = state.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let l = s.to_ascii_lowercase();
    s.chars().all(|c| c.is_ascii_digit())
        || ["established", "mature", "ready", "active", "up"]
            .iter()
            .any(|w| l.starts_with(w))
}

/// `show vpn ike-sa`: each IKE security association, by its gateway's
/// name, with the peer, the algorithms, the IKE version and whether it is
/// established. The phase-1 and IKEv2 tables are read; the phase-2 and
/// child tables, which `show vpn ipsec-sa` gives as well, are not.
/// Reconstructed from the PAN-OS CLI and XML API documentation, not from
/// a captured firewall.
pub fn vpn_ike_sa(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let text = raw.replace("\r\n", "\n");
    let rows: Vec<(Map<String, Value>, Option<&str>)> = match xml_entries(&text) {
        Some(e) => e.into_iter().map(|r| (r, None)).collect(),
        None => {
            // Which table a row is in decides its IKE version: the
            // phase-1 table prints a `V` column, the IKEv2 one a child count.
            tables(&text)
                .into_iter()
                .flatten()
                .filter(|r| r.contains_key("peer-address") && !r.contains_key("tunnel"))
                .map(|r| {
                    let v = if r.contains_key("child") || r.contains_key("sn") {
                        Some("v2")
                    } else {
                        None
                    };
                    (r, v)
                })
                .collect()
        }
    };
    for (row, version) in rows {
        let Some(name) = cell(
            &row,
            &["gateway name", "name", "gateway", "gw", "gateway_name"],
        ) else {
            continue;
        };
        let Some(peer) = cell(
            &row,
            &["peer-address", "peer", "peerip", "peer_ip", "peer_address"],
        ) else {
            continue;
        };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("kind".into(), json!("ike"));
        m.insert("remote_ip".into(), json!(without_port(peer)));
        copy(
            &row,
            &mut m,
            &[
                (&["gwid/client ip", "gateway id", "gwid"], "gateway_id"),
                (&["role"], "role"),
                (&["mode"], "mode"),
                (&["algorithm", "algo"], "algorithm"),
                (&["established", "created"], "established"),
                (&["expiration", "expires"], "expires"),
                (&["st", "stat", "state", "status"], "ike_state"),
                (&["v", "version", "ike_version"], "ike_version"),
            ],
        );
        if let (false, Some(v)) = (m.contains_key("ike_version"), version) {
            m.insert("ike_version".into(), json!(v));
        }
        let up = ike_up(m.get("ike_state").and_then(Value::as_str));
        m.insert("state".into(), json!(if up { "up" } else { "down" }));
        out.push(Value::Object(m));
    }
    out
}

/// `show vpn gateway`: each IKE gateway configured, its two ends, its IKE
/// version and its proposals. A peer named by an ID rather than an
/// address (a dynamic peer) has no remote address; the second line of an
/// entry gives each end's ID as `(type:value)`, which is the dynamic
/// peer's `peer_id` (and `peer_id_type`), and the local end's where that
/// is no address either. Reconstructed from the PAN-OS CLI and XML API
/// documentation, not from a captured firewall.
pub fn vpn_gateway(raw: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for row in rows_of(raw) {
        let Some(name) = cell(&row, &["name"]) else {
            // An entry's second line: its two ends' IDs.
            let Some(Value::Object(last)) = out.last_mut() else {
                continue;
            };
            for (from, ip_key, id_key, type_key) in [
                (
                    &["peer-address/id", "peer-address"][..],
                    "remote_ip",
                    "peer_id",
                    "peer_id_type",
                ),
                (
                    &["local address/id", "local-address"][..],
                    "local_ip",
                    "local_id",
                    "local_id_type",
                ),
            ] {
                let Some((kind, value)) = cell(&row, from).and_then(|v| {
                    v.trim()
                        .strip_prefix('(')?
                        .strip_suffix(')')?
                        .split_once(':')
                }) else {
                    continue;
                };
                if last.contains_key(ip_key) || value.trim().is_empty() {
                    continue;
                }
                let was = last.insert(id_key.into(), json!(value.trim()));
                if let Some(word) = was
                    .as_ref()
                    .and_then(Value::as_str)
                    .filter(|w| *w != value.trim())
                {
                    last.insert(
                        (if id_key == "peer_id" {
                            "peer_type"
                        } else {
                            "local_type"
                        })
                        .into(),
                        json!(word),
                    );
                }
                last.insert(type_key.into(), json!(kind.trim()));
            }
            continue;
        };
        let mut m = Map::new();
        m.insert("name".into(), json!(name));
        m.insert("kind".into(), json!("ike"));
        copy(
            &row,
            &mut m,
            &[
                (&["gwid", "id"], "gateway_id"),
                (&["protocol", "version", "ike_version"], "ike_version"),
                (&["proposals", "proposal"], "proposals"),
                (&["auth", "authentication"], "auth"),
            ],
        );
        for (from, ip_to, id_to) in [
            (
                &[
                    "peer-address/id",
                    "peer-address",
                    "peer_ip",
                    "peerip",
                    "peer_address",
                    "peer",
                ][..],
                "remote_ip",
                "peer_id",
            ),
            (
                &[
                    "local address/id",
                    "local-address",
                    "local_ip",
                    "localip",
                    "local_address",
                    "local",
                ][..],
                "local_ip",
                "local_id",
            ),
        ] {
            if let Some(v) = cell(&row, from) {
                let a = without_port(v);
                m.insert((if is_ip(a) { ip_to } else { id_to }).into(), json!(a));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// `show vlan all`: each VLAN, the interfaces in it and its VLAN
/// interface. A PAN-OS VLAN is a layer-2 domain known by its name; its
/// number here is its VLAN interface's (`vlan.20` is 20), the way the
/// path builder already reads that interface, and the name otherwise.
/// An interface on a line of its own under a VLAN is one more of its
/// members. Reconstructed from the PAN-OS CLI and XML API documentation,
/// not from a captured firewall.
pub fn vlan_all(raw: &str) -> Vec<Value> {
    let text = raw.replace("\r\n", "\n");
    let mut found: Vec<(String, Vec<String>, Option<String>)> = Vec::new();
    if let Some(entries) = xml_entries(&text) {
        for e in entries {
            let Some(name) = cell(&e, &["name"]) else {
                continue;
            };
            let members = cell(
                &e,
                &[
                    "members_member",
                    "member",
                    "members",
                    "interface_member",
                    "interface",
                    "interfaces",
                ],
            )
            .map(|v| v.split(", ").map(str::to_string).collect())
            .unwrap_or_default();
            found.push((
                name.to_string(),
                members,
                cell(
                    &e,
                    &[
                        "vif",
                        "virtual_interface",
                        "virtual_interface_member",
                        "vlan_interface",
                    ],
                )
                .map(str::to_string),
            ));
        }
    } else {
        let lines: Vec<&str> = text.lines().collect();
        let header = lines.iter().position(|l| {
            let l = l.to_ascii_lowercase();
            l.trim_start().starts_with("name") && l.contains("interface")
        });
        if let Some(h) = header {
            let lower = lines[h].to_ascii_lowercase();
            let vif = lower
                .find("virtual interface")
                .or_else(|| lower.find("vlan interface"));
            let iface = lower.find("interface").filter(|i| Some(*i) != vif);
            if let Some(iface) = iface {
                let mut st = vec![0, iface];
                st.extend(vif);
                for line in &lines[h + 1..] {
                    let t = line.trim();
                    if t.is_empty() || is_rule(line) || t.to_ascii_lowercase().starts_with("total")
                    {
                        continue;
                    }
                    let c = cells(line, &st);
                    let member = c.get(1).filter(|m| !m.is_empty()).cloned();
                    if c[0].is_empty() {
                        if let (Some(last), Some(m)) = (found.last_mut(), member) {
                            last.1.push(m);
                        }
                        continue;
                    }
                    found.push((
                        c[0].clone(),
                        member.into_iter().collect(),
                        c.get(2).filter(|v| !v.is_empty()).cloned(),
                    ));
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(name, members, vif)| {
            let number = vif
                .as_deref()
                .and_then(|v| {
                    v.to_ascii_lowercase()
                        .strip_prefix("vlan.")
                        .map(str::to_string)
                })
                .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            let mut m = Map::new();
            m.insert(
                "vlan_id".into(),
                json!(number.unwrap_or_else(|| name.clone())),
            );
            m.insert("name".into(), json!(name));
            if !members.is_empty() {
                m.insert("interfaces".into(), json!(members.join(",")));
            }
            if let Some(v) = vif {
                m.insert("virtual_interface".into(), json!(v));
            }
            Value::Object(m)
        })
        .collect()
}

/// A CLI answer of `key: value` lines as blocks: a block ends at a line
/// of `=` or `-`, at a blank line once it names something, where one
/// of `starts` comes again, or where a `carry` key comes. `carry` keys
/// (the virtual router, printed once above its peers) are kept for the
/// blocks after them, and one that comes while a block is open belongs to
/// the blocks after it, never to that one.
fn kv_blocks(raw: &str, starts: &[&str], carry: &[&str]) -> Vec<Map<String, Value>> {
    let mut out = Vec::new();
    let mut cur = Map::new();
    let mut kept: Map<String, Value> = Map::new();
    let finish = |cur: &mut Map<String, Value>,
                  kept: &Map<String, Value>,
                  out: &mut Vec<Map<String, Value>>| {
        if cur.keys().any(|k| !carry.contains(&k.as_str())) {
            let mut m = std::mem::take(cur);
            for (k, v) in kept {
                m.entry(k.clone()).or_insert_with(|| v.clone());
            }
            out.push(m);
        }
        cur.clear();
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if t.is_empty() || (t.chars().all(|c| c == '=' || c == '-') && !t.is_empty()) {
            if t.is_empty() && cur.is_empty() {
                continue;
            }
            finish(&mut cur, &kept, &mut out);
            continue;
        }
        let Some((k, v)) = t.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        let opens_carry =
            carry.contains(&k.as_str()) && cur.keys().any(|c| !carry.contains(&c.as_str()));
        if (starts.contains(&k.as_str()) && cur.contains_key(&k)) || opens_carry {
            finish(&mut cur, &kept, &mut out);
        }
        if carry.contains(&k.as_str()) && !v.is_empty() {
            kept.insert(k.clone(), json!(v));
        }
        if !v.is_empty() && !cur.contains_key(&k) {
            cur.insert(k, json!(v));
        }
    }
    finish(&mut cur, &kept, &mut out);
    out
}

/// `show routing protocol ospf neighbor`: each OSPF neighbour, its router
/// ID and address, its state (`full`, `2way`…), area and virtual router.
/// Reconstructed from the PAN-OS CLI and XML API documentation, not from
/// a captured firewall.
pub fn ospf_neighbor(raw: &str) -> Vec<Value> {
    let rows = xml_entries(raw).unwrap_or_else(|| {
        kv_blocks(
            raw,
            &["virtual router", "neighbor address"],
            &["virtual router"],
        )
    });
    let mut out = Vec::new();
    for row in rows {
        let (id, ip) = (
            cell(&row, &["neighbor router id", "neighbor_router_id"]),
            cell(&row, &["neighbor address", "neighbor_address"]),
        );
        if id.is_none() && ip.is_none() {
            continue;
        }
        let mut m = Map::new();
        if let Some(id) = id {
            m.insert("neighbor_id".into(), json!(id));
        }
        if let Some(ip) = ip {
            m.insert("neighbor_ip".into(), json!(ip));
        }
        copy(
            &row,
            &mut m,
            &[
                (&["status", "state"], "state"),
                (&["area id", "area_id", "area"], "area"),
                (&["virtual router", "virtual_router", "vr"], "vrf"),
                (
                    &["neighbor priority", "neighbor_priority", "priority"],
                    "priority",
                ),
                (&["lifetime remain", "lifetime_remain"], "dead_secs"),
                (&["type"], "type"),
                (
                    &["local address binding", "local_address_binding"],
                    "local_address",
                ),
            ],
        );
        if let Some(vrf) = m
            .get("vrf")
            .and_then(Value::as_str)
            .map(|v| without_id(v).to_string())
        {
            m.insert("vrf".into(), json!(vrf));
        }
        out.push(Value::Object(m));
    }
    out
}

/// `show routing protocol bgp peer`: each BGP peer, by name, with its
/// router ID, address, AS, state, group, virtual router and the prefixes
/// it gave that were accepted. Reconstructed from the PAN-OS CLI and XML
/// API documentation, not from a captured firewall.
pub fn bgp_peer(raw: &str) -> Vec<Value> {
    let rows = xml_entries(raw).unwrap_or_else(|| kv_blocks(raw, &["peer"], &["virtual router"]));
    let mut out = Vec::new();
    for row in rows {
        let (id, addr) = (
            cell(&row, &["peer router id", "peer_router_id"]),
            cell(&row, &["peer address", "peer_address"]),
        );
        if id.is_none() && addr.is_none() {
            continue;
        }
        let mut m = Map::new();
        if let Some(id) = id {
            m.insert("neighbor_id".into(), json!(id));
        }
        if let Some(a) = addr {
            m.insert("neighbor_ip".into(), json!(without_port(a)));
        }
        copy(
            &row,
            &mut m,
            &[
                (&["status", "state"], "state"),
                (&["remote as", "remote_as", "peer as"], "remote_as"),
                (&["virtual router", "vr", "virtual_router"], "vrf"),
                (&["peer", "name"], "peer_name"),
                (&["peer group", "peer_group", "group"], "peer_group"),
                (&["status duration", "status_duration"], "uptime"),
                (
                    &[
                        "incoming accepted",
                        "prefix_counter_entry_incoming_accepted",
                    ],
                    "prefixes_received",
                ),
                (&["last error", "last_error"], "last_error"),
            ],
        );
        for k in ["vrf", "peer_name", "peer_group"] {
            if let Some(v) = m
                .get(k)
                .and_then(Value::as_str)
                .map(|v| without_id(v).to_string())
            {
                m.insert(k.into(), json!(v));
            }
        }
        if let Some(a) = cell(&row, &["local address", "local_address"]) {
            m.insert("local_address".into(), json!(without_port(a)));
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
        let Some((k, v)) = t.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        if k == "Mode" && mode.is_none() && !v.is_empty() {
            mode = Some(v.to_string());
        }
        let Some(m) = current.map(|i| &mut members[i]) else {
            continue;
        };
        if v.is_empty() {
            continue;
        }
        match k {
            // `active (last 5 days)`
            "State" => {
                m.insert(
                    "role".into(),
                    json!(v
                        .split_whitespace()
                        .next()
                        .unwrap_or(v)
                        .to_ascii_lowercase()),
                );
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
        let Some(name) = cell(&row, &["rule", "name"]) else {
            continue;
        };
        let mut m = Map::new();
        m.insert("rule_name".into(), json!(name));
        if let Some(id) = cell(&row, &["id"]) {
            m.insert("seq".into(), json!(id));
        }
        for (from, to) in [
            ("rule state", "state"),
            ("action", "action"),
            ("egress if/vsys", "egress"),
            ("nexthop", "next_hop"),
        ] {
            if let Some(v) = cell(&row, &[from]) {
                m.insert(to.into(), json!(v));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// `show lacp aggregate-ethernet all`: a block per AE group. Each group
/// gives a `lag` row (its members, mode and state, in the ntc template's
/// columns), and the LACP identities that link a firewall to its switch
/// where LLDP is off: the firewall's own system MAC (`device`), each
/// member's own port number (`interface`), and each member's partner, a
/// system MAC and a port number (`neighbor`, protocol `lacp`). Read against
/// the two captures in the ntc-templates tests.
pub fn lacp(raw: &str) -> Vec<Value> {
    use crate::tables::TABLE_KEY;
    let mut out: Vec<Value> = Vec::new();
    let mut own_system: Option<(String, String)> = None;
    for block in raw.replace("\r\n", "\n").split("AE group:").skip(1) {
        let lines: Vec<&str> = block.lines().collect();
        let Some(group) = lines
            .first()
            .map(|l| l.trim().to_string())
            .filter(|g| !g.is_empty())
        else {
            continue;
        };
        let mut lag = Map::new();
        lag.insert(TABLE_KEY.into(), json!("lag"));
        lag.insert("bundle_name".into(), json!(group));
        let mut members: Vec<String> = Vec::new();
        let mut bundled: Vec<String> = Vec::new();
        let mut side = "";
        let mut system: [(Option<String>, Option<String>); 2] = Default::default();
        let mut in_members = false;
        let mut in_ports = false;
        let mut last_port: Option<(String, String)> = None;
        for line in &lines[1..] {
            let t = line.trim();
            if t.starts_with("Members:") {
                in_members = true;
                continue;
            }
            if in_members {
                let w: Vec<&str> = t.split_whitespace().collect();
                if w.len() >= 2 && w[0].contains('/') && (w[1] == "yes" || w[1] == "no") {
                    members.push(w[0].to_string());
                    bundled.push(w[1].to_string());
                    continue;
                }
                in_members = false;
            }
            if let Some((k, v)) = t.split_once(':') {
                let (k, v) = (k.trim(), v.trim());
                let k = match k {
                    "Local" | "Partner" => {
                        side = if k == "Local" { "local" } else { "partner" };
                        // `Local:            System Priority: 32768`
                        match v.split_once(':') {
                            Some((k2, v2)) => (k2.trim(), v2.trim()),
                            None => continue,
                        }
                    }
                    _ => (k, v),
                };
                let at = usize::from(side == "partner");
                match k {
                    ("System Priority", v) if !side.is_empty() => system[at].0 = Some(v.into()),
                    ("System MAC", v) if !side.is_empty() => system[at].1 = Some(v.into()),
                    ("Key", v) if !side.is_empty() => {
                        lag.insert(format!("{side}_key"), json!(v));
                    }
                    ("Status", v) => {
                        lag.insert("status".into(), json!(v));
                    }
                    ("Mode", v) => {
                        lag.insert("mode".into(), json!(v));
                    }
                    ("Rate", v) => {
                        lag.insert("rate".into(), json!(v));
                    }
                    _ => {}
                }
                continue;
            }
            if t.starts_with("Port State") {
                in_ports = true;
                continue;
            }
            if t.starts_with("Port Counters") {
                in_ports = false;
                continue;
            }
            if !in_ports {
                continue;
            }
            // `ethernet1/19   34   32768   Active  Slow  64   0x3D`, then
            // `Partner        3    1       Active  Slow  103  0x3D`.
            let w: Vec<&str> = t.split_whitespace().collect();
            if w.len() < 6 || !w[1].chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if w[0] == "Partner" {
                if let Some((port, _)) = last_port.take() {
                    out.push(json!({
                        TABLE_KEY: "neighbor",
                        "local_interface": port,
                        "proto": "lacp",
                        "group": group,
                        "partner_priority": system[1].0,
                        "remote_chassis_id": system[1].1,
                        "remote_port_id": w[1],
                        "partner_key": w.get(5),
                        "partner_state": w.get(6),
                    }));
                }
            } else if members.iter().any(|m| m == w[0]) {
                out.push(json!({
                    TABLE_KEY: "interface",
                    "interface": w[0],
                    "lacp_group": group,
                    "lacp_port_number": w[1],
                    "lacp_port_priority": w[2],
                    "lacp_oper_key": w.get(5),
                    "lacp_port_state": w.get(6),
                }));
                last_port = Some((w[0].to_string(), w[1].to_string()));
            }
        }
        lag.insert("member_interface".into(), json!(members));
        lag.insert("bundled".into(), json!(bundled));
        if let (Some(p), Some(m)) = (&system[0].0, &system[0].1) {
            own_system.get_or_insert_with(|| (p.clone(), m.clone()));
        }
        lag.insert("local_system_mac".into(), json!(system[0].1));
        lag.insert("partner_system_mac".into(), json!(system[1].1));
        out.push(Value::Object(lag));
    }
    if let Some((p, m)) = own_system {
        out.push(json!({TABLE_KEY: "device", "lacp_priority": p, "lacp_system_id": m}));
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
        assert_eq!(
            (
                n[0].columns["kind"].as_str(),
                n[0].columns["member"].as_str(),
                n[0].columns["role"].as_str()
            ),
            ("ha", "local", "active")
        );
        assert_eq!(
            (
                n[1].columns["member"].as_str(),
                n[1].columns["role"].as_str()
            ),
            ("peer", "passive")
        );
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
        assert_eq!(
            (
                n.columns["name"].as_str(),
                n.columns["state"].as_str(),
                n.columns["local_ip"].as_str(),
                n.columns["remote_ip"].as_str()
            ),
            ("TUN-HQ", "active", "203.0.113.10", "198.51.100.1")
        );
        assert_eq!(rows[0]["tunnel_interface"], "tunnel.1");
        let sa = "GwID/client IP  TnID   Peer-Address           Tunnel(Gateway)                                Algorithm          SPI(in)  SPI(out) life(Sec/KB)             remain-time(Sec)
--------------  ----   ------------           ---------------                                ---------          -------  -------- ------------             ----------------
1               5      198.51.100.1           TUN-HQ(GW-HQ)                                  ESP/A128/SHA256    9A1B2C3D 4E5F6A7B 3600/Unlimited           2811

Show IPSec SA: Total 1 tunnels found. 1 ipsec sa found.
";
        let rows = vpn_ipsec_sa(sa);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(
            (
                rows[0]["name"].as_str(),
                rows[0]["gateway"].as_str(),
                rows[0]["remote_ip"].as_str(),
                rows[0]["state"].as_str()
            ),
            (
                Some("TUN-HQ"),
                Some("GW-HQ"),
                Some("198.51.100.1"),
                Some("up")
            )
        );
        let tunnel = "TnID    Name                                                    Gateway                           Local Proxy IP              Ptl:Port   Remote Proxy IP             Ptl:Port   Proposals
------- ----                                                    -------                           --------------              --------   ---------------             --------   ---------
5       TUN-HQ                                                  GW-HQ                             0.0.0.0/0                   0/0        0.0.0.0/0                   0/0        ESP tunnel  <PROP-1>

Show IPSec tunnel config: Total 1 tunnels found.
";
        let rows = vpn_tunnel(tunnel);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(
            (
                rows[0]["name"].as_str(),
                rows[0]["gateway"].as_str(),
                rows[0]["tunnel_id"].as_str()
            ),
            (Some("TUN-HQ"), Some("GW-HQ"), Some("5"))
        );
    }

    /// A firewall with no tunnel prints each table's header and no row,
    /// which is no rows.
    #[test]
    fn no_tunnel_is_no_rows() {
        let flow = "total tunnels configured:                                     0
filter - type IPSec, state any

total IPSec tunnel configured:                                0
total IPSec tunnel shown:                                     0

id      name                                                         state   monitor local-ip                                peer-ip                                 tunnel-i/f
------- ----                                                         -----   ------- --------                                -------                                 ----------
";
        let sa = "GwID/client IP  TnID   Peer-Address           Tunnel(Gateway)                                Algorithm          SPI(in)  SPI(out) life(Sec/KB)             remain-time(Sec)
--------------  ----   ------------           ---------------                                ---------          -------  -------- ------------             ----------------

Show IPSec SA: Total 0 tunnels found. 0 ipsec sa found.
";
        let tunnel = "TnID    Name                                                    Gateway                           Local Proxy IP              Ptl:Port   Remote Proxy IP             Ptl:Port   Proposals
------- ----                                                    -------                           --------------              --------   ---------------             --------   ---------

Show IPSec tunnel config: Total 0 tunnels found.
";
        assert!(
            vpn_flow(flow).is_empty()
                && vpn_ipsec_sa(sa).is_empty()
                && vpn_tunnel(tunnel).is_empty()
        );
        let gateway = "GwID   Name                           Peer-Address/ID                     Local Address/ID                    Protocol  Proposals
----   ----                           ---------------                     ----------------                    --------  ---------

Show IKE gateway config: Total 0 gateways found.
";
        assert!(vpn_gateway(gateway).is_empty());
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
        assert_eq!(
            (
                n.columns["seq"].as_str(),
                n.columns["action_if"].as_str(),
                n.columns["action_nh"].as_str()
            ),
            ("1", "ethernet1/4", "198.51.100.65")
        );
        assert_eq!(n.extra["rule_name"], "TO-ISP2");
    }

    fn col(v: &Value, table: &str, c: &str) -> String {
        normalise(table, v)
            .columns
            .get(c)
            .cloned()
            .unwrap_or_default()
    }

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall: an IKEv1 gateway's phase-1 SA and an IKEv2
    /// gateway's SA, each with the phase-2 or child table under it.
    #[test]
    fn an_ike_sa_is_its_gateway_with_the_peer_and_whether_it_is_established() {
        let raw = "
IKEv1 phase-1 SAs
GwID/client IP  Peer-Address           Gateway Name                                         Role Mode Algorithm             Established     Expiration      V  ST Xt Phase2
--------------  ------------           ------------                                         ---- ---- ---------             -----------     ----------      -  -- -- ------
2               198.51.100.40          GW-BRANCH                                            Init Main PSK/DH2/A128/SHA1     Dec.02 09:10:11 Dec.03 01:10:11 v1 13 1  1

Show IKEv1 IKE SA: Total 1 gateways found. 1 ike sa found.


IKEv1 phase-2 SAs
Gateway Name                                         TnID     Tunnel                                    GwID/IP          Role Algorithm          SPI(in)  SPI(out) MsgID    ST Xt
------------                                         ----     ------                                    -------          ---- ---------          -------  -------- -----    -- --
GW-BRANCH                                            6        TUN-BRANCH                                2                Init ESP/DH2/tunl/SHA1 A1B2C3D4 E5F6A7B8 12345678 9  1

Show IKEv1 phase2 SA: Total 1 gateways found. 1 ike sa found.


IKEv2 SAs
Gateway ID      Peer-Address           Gateway Name                                         Role SN       Algorithm             Established     Expiration      Xt Child  ST
----------      ------------           ------------                                         ---- --       ---------             -----------     ----------      -- -----  --
1               192.0.2.30             GW-HQ                                                Init 1        PSK/DH14/A256/SHA256  Dec.02 08:12:40 Dec.02 16:12:40 0  1      Established

IKEv2 IPSec Child SAs
Gateway Name                                         TnID     Tunnel                                    ID       Parent   Role SPI(in)  SPI(out) MsgID    ST
------------                                         ----     ------                                    --       ------   ---- -------  -------- -----    --
GW-HQ                                                5        TUN-HQ                                    1        1        Init 9A1B2C3D 4E5F6A7B 00000002 Mature

Show IKEv2 SA: Total 1 gateways found. 1 ike sa found, 0 error.
";
        let rows = vpn_ike_sa(raw);
        assert_eq!(
            rows.len(),
            2,
            "the phase-1 and IKEv2 SAs, not their children: {rows:#?}"
        );
        let v1 = &rows[0];
        assert_eq!(
            (
                col(v1, "tunnel", "name"),
                col(v1, "tunnel", "kind"),
                col(v1, "tunnel", "remote_ip"),
                col(v1, "tunnel", "state")
            ),
            (
                "GW-BRANCH".into(),
                "ike".into(),
                "198.51.100.40".into(),
                "up".into()
            )
        );
        assert_eq!(
            (
                v1["ike_version"].as_str(),
                v1["algorithm"].as_str(),
                v1["mode"].as_str()
            ),
            (Some("v1"), Some("PSK/DH2/A128/SHA1"), Some("Main"))
        );
        let v2 = &rows[1];
        assert_eq!(
            (
                v2["name"].as_str(),
                v2["remote_ip"].as_str(),
                v2["ike_version"].as_str(),
                v2["ike_state"].as_str(),
                v2["state"].as_str()
            ),
            (
                Some("GW-HQ"),
                Some("192.0.2.30"),
                Some("v2"),
                Some("Established"),
                Some("up")
            )
        );
        assert_eq!(v2["established"], "Dec.02 08:12:40");
        assert!(
            vpn_ike_sa("There is no IKEv1 phase-1 SA found.\n\nThere is no IKEv2 SA found.\n")
                .is_empty()
        );
        // An SA still negotiating is not up.
        let nego = raw.replace("Established\n", "Init\n");
        assert_eq!(vpn_ike_sa(&nego)[1]["state"], "down");
    }

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall: a gateway to a fixed peer and one to a dynamic
    /// peer known by its ID.
    #[test]
    fn an_ike_gateway_has_its_two_ends_and_its_version() {
        let raw = "GwID   Name                           Peer-Address/ID                     Local Address/ID                    Protocol  Proposals
----   ----                           ---------------                     ----------------                    --------  ---------
1      GW-HQ                          192.0.2.30                          203.0.113.10                        IKEv2     [PSK][DH14][AES256][SHA256] 28800-sec
                                      (ipaddr:192.0.2.30)                 (ipaddr:203.0.113.10)
2      GW-ROAD                        dynamic                             203.0.113.10                        IKEv1     [PSK][DH2][AES128][SHA1] 28800-sec
                                      (fqdn:branch.example.net)           (ipaddr:203.0.113.10)

Show IKE gateway config: Total 2 gateways found.
";
        let rows = vpn_gateway(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            (
                col(&rows[0], "tunnel", "name"),
                col(&rows[0], "tunnel", "local_ip"),
                col(&rows[0], "tunnel", "remote_ip"),
                col(&rows[0], "tunnel", "kind")
            ),
            (
                "GW-HQ".into(),
                "203.0.113.10".into(),
                "192.0.2.30".into(),
                "ike".into()
            )
        );
        assert_eq!(rows[0]["ike_version"], "IKEv2");
        // A dynamic peer is known by the ID on the entry's second line.
        assert_eq!(rows[1].get("remote_ip"), None);
        assert_eq!(
            (
                rows[1]["peer_id"].as_str(),
                rows[1]["peer_id_type"].as_str(),
                rows[1]["peer_type"].as_str()
            ),
            (Some("branch.example.net"), Some("fqdn"), Some("dynamic"))
        );
        assert_eq!(rows[1]["local_ip"], "203.0.113.10");
        // A fixed peer's ID is its address, which is already its remote end.
        assert_eq!(rows[0].get("peer_id"), None);
    }

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall: one VLAN of two layer-2 subinterfaces with a VLAN
    /// interface, one without.
    #[test]
    fn a_vlan_is_its_members_and_its_vlan_interface() {
        let raw = "total vlans shown: 2

name                     interface            virtual interface
------------------------ -------------------- --------------------
VL-LAB                   ethernet1/5.30       vlan.30
                         ethernet1/6.30
VL-PRINTERS              ethernet1/7
";
        let rows = vlan_all(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            (
                col(&rows[0], "vlan", "vlan_id"),
                col(&rows[0], "vlan", "name"),
                col(&rows[0], "vlan", "ports")
            ),
            (
                "30".into(),
                "VL-LAB".into(),
                "ethernet1/5.30,ethernet1/6.30".into()
            )
        );
        assert_eq!(
            (
                col(&rows[1], "vlan", "vlan_id"),
                col(&rows[1], "vlan", "ports")
            ),
            ("VL-PRINTERS".into(), "ethernet1/7".into())
        );
        assert!(vlan_all("").is_empty() && vlan_all("total vlans shown: 0\n").is_empty());
        let xml = "<response status=\"success\"><result><entry name=\"VL-LAB\"><vif>vlan.30</vif><members><member>ethernet1/5.30</member><member>ethernet1/6.30</member></members></entry></result></response>";
        assert_eq!(
            vlan_all(xml),
            rows[..1].to_vec(),
            "the API's answer is the same VLAN"
        );
    }

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall: one neighbour full, one stuck.
    #[test]
    fn an_ospf_neighbour_has_its_router_id_address_state_and_area() {
        let raw = "  Options: 0x80:reserved, O:Opaque-LSA capability, DC:demand circuits, EA:Ext-Attr LSA capability,
           N/P:NSSA option, MC:multicase, E:AS external LSA capability, T:TOS capability
  ==========
  virtual router:               default
  neighbor address:             10.60.0.2
  local address binding:        0.0.0.0
  type:                         dynamic
  status:                       full
  neighbor router ID:           10.255.60.2
  area id:                      0.0.0.0
  neighbor priority:            1
  lifetime remain:              35
  messages pending:             0
  LSA request pending:          0
  options:                      0x52: O E
  hello suppressed:             no
  ==========
  virtual router:               default
  neighbor address:             10.60.1.2
  local address binding:        0.0.0.0
  type:                         dynamic
  status:                       exstart
  neighbor router ID:           10.255.60.3
  area id:                      0.0.0.1
  neighbor priority:            1
  lifetime remain:              31
  options:                      0x52: O E
";
        let rows = ospf_neighbor(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let n = normalise("routing_neighbor", &rows[0]);
        assert_eq!(
            (
                n.columns["neighbor_id"].as_str(),
                n.columns["neighbor_ip"].as_str(),
                n.columns["state"].as_str(),
                n.columns["area_or_as"].as_str(),
                n.columns["vrf"].as_str()
            ),
            ("10.255.60.2", "10.60.0.2", "full", "0.0.0.0", "default")
        );
        assert_eq!(
            (rows[1]["state"].as_str(), rows[1]["area"].as_str()),
            (Some("exstart"), Some("0.0.0.1"))
        );
        let xml = "<response status=\"success\"><result><entry><virtual-router>default</virtual-router><neighbor-address>10.60.0.2</neighbor-address><local-address-binding>0.0.0.0</local-address-binding><type>dynamic</type><status>full</status><neighbor-router-id>10.255.60.2</neighbor-router-id><area-id>0.0.0.0</area-id><neighbor-priority>1</neighbor-priority><lifetime-remain>35</lifetime-remain></entry></result></response>";
        assert_eq!(
            ospf_neighbor(xml),
            rows[..1].to_vec(),
            "the API's answer is the same neighbour"
        );
    }

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall: an eBGP peer up and one idle.
    #[test]
    fn a_bgp_peer_has_its_address_as_state_and_prefixes() {
        let raw = "VIRTUAL ROUTER: default (id 1)
  ==========
  peer:                         ISP-A (id 1)
    peer group:                 ISP (id 1)
    peer router id:             198.51.100.1
    remote AS:                  64500
    status:                     Established
    status duration:            353 secs
    password set:               no
    passive:                    no
    multi hop ttl:              1
    peer address:               198.51.100.1:179
    local address:              198.51.100.2:52011
    reflector client:           not-client
    holdtime:                   90
    keep alive:                 30
    last error:
    prefix counter for:         bgpAfiIpv4-unicast
      incoming total:           3
      incoming accepted:        3
      incoming rejected:        0
      outgoing total:           1
      outgoing advertised:      1
  ==========
  peer:                         ISP-B (id 2)
    peer group:                 ISP (id 1)
    peer router id:             0.0.0.0
    remote AS:                  64501
    status:                     Idle
    peer address:               203.0.113.1
    local address:              203.0.113.2
    last error:                 Hold Timer Expired
";
        let rows = bgp_peer(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let n = normalise("routing_neighbor", &rows[0]);
        assert_eq!(
            (
                n.columns["neighbor_id"].as_str(),
                n.columns["neighbor_ip"].as_str(),
                n.columns["state"].as_str(),
                n.columns["area_or_as"].as_str(),
                n.columns["vrf"].as_str()
            ),
            (
                "198.51.100.1",
                "198.51.100.1",
                "Established",
                "64500",
                "default"
            )
        );
        assert_eq!(
            (
                rows[0]["peer_name"].as_str(),
                rows[0]["peer_group"].as_str(),
                rows[0]["prefixes_received"].as_str(),
                rows[0]["local_address"].as_str()
            ),
            (Some("ISP-A"), Some("ISP"), Some("3"), Some("198.51.100.2"))
        );
        assert_eq!(
            (
                rows[1]["state"].as_str(),
                rows[1]["vrf"].as_str(),
                rows[1]["last_error"].as_str()
            ),
            (Some("Idle"), Some("default"), Some("Hold Timer Expired"))
        );
        let xml = "<response status=\"success\"><result><entry peer=\"ISP-A\" vr=\"default\"><peer-group>ISP</peer-group><peer-router-id>198.51.100.1</peer-router-id><remote-as>64500</remote-as><status>Established</status><status-duration>353</status-duration><peer-address>198.51.100.1:179</peer-address><local-address>198.51.100.2:52011</local-address><prefix-counter><entry afi-safi=\"bgpAfiIpv4-unicast\"><incoming-total>3</incoming-total><incoming-accepted>3</incoming-accepted></entry></prefix-counter></entry></result></response>";
        let api = bgp_peer(xml);
        assert_eq!(api.len(), 1, "{api:#?}");
        for k in [
            "neighbor_id",
            "neighbor_ip",
            "state",
            "remote_as",
            "vrf",
            "peer_name",
            "peer_group",
            "prefixes_received",
            "local_address",
        ] {
            assert_eq!(api[0][k], rows[0][k], "{k}");
        }
    }

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall: two virtual routers, the second's header straight
    /// after the last line of the first one's last peer. That peer stays in
    /// its own virtual router.
    #[test]
    fn a_bgp_peer_stays_in_its_virtual_router_when_the_next_one_follows_at_once() {
        let raw = "VIRTUAL ROUTER: default (id 1)
  ==========
  peer:                         ISP-A (id 1)
    peer router id:             198.51.100.1
    remote AS:                  64500
    status:                     Established
    peer address:               198.51.100.1:179
  ==========
  peer:                         ISP-B (id 2)
    peer router id:             203.0.113.1
    remote AS:                  64501
    status:                     Established
    peer address:               203.0.113.1:179
VIRTUAL ROUTER: vr-dmz (id 2)
  ==========
  peer:                         DMZ-1 (id 3)
    peer router id:             192.0.2.65
    remote AS:                  64510
    status:                     Established
    peer address:               192.0.2.65:179
";
        let rows = bgp_peer(raw);
        let vr: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| {
                (
                    r["peer_name"].as_str().unwrap_or(""),
                    r["vrf"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            vr,
            vec![
                ("ISP-A", "default"),
                ("ISP-B", "default"),
                ("DMZ-1", "vr-dmz")
            ],
            "{rows:#?}"
        );
    }

    /// Reconstructed from the PAN-OS CLI documentation, not from a
    /// captured firewall: an OSPF neighbour in one virtual router, the next
    /// virtual router's first line straight after it.
    #[test]
    fn an_ospf_neighbour_stays_in_its_virtual_router_when_the_next_one_follows_at_once() {
        let raw = "  ==========
  virtual router:               default
  neighbor address:             10.60.0.2
  status:                       full
  neighbor router ID:           10.255.60.2
  area id:                      0.0.0.0
  neighbor address:             10.60.0.6
  status:                       full
  neighbor router ID:           10.255.60.6
  area id:                      0.0.0.0
  virtual router:               vr-dmz
  neighbor address:             192.0.2.66
  status:                       full
  neighbor router ID:           192.0.2.66
  area id:                      0.0.0.1
";
        let rows = ospf_neighbor(raw);
        let vr: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| {
                (
                    r["neighbor_ip"].as_str().unwrap_or(""),
                    r["vrf"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            vr,
            vec![
                ("10.60.0.2", "default"),
                ("10.60.0.6", "default"),
                ("192.0.2.66", "vr-dmz")
            ],
            "{rows:#?}"
        );
    }

    /// The XML API's answers to the VPN commands, in the shapes of its
    /// documentation, give the keys the CLI's text gives, so both fill the
    /// tunnel table alike.
    #[test]
    fn the_api_s_vpn_answers_are_the_cli_s_tunnels() {
        let flow = "<response status=\"success\"><result><total>1</total><num_ipsec>1</num_ipsec><num_sslvpn>0</num_sslvpn><IPSec><entry><name>TUN-HQ</name><id>5</id><gwid>1</gwid><inner-if>tunnel.1</inner-if><outer-if>ethernet1/1</outer-if><localip>203.0.113.10</localip><peerip>198.51.100.1</peerip><state>active</state><mon>up</mon><owner>1</owner></entry></IPSec><SSL-VPN/></result></response>";
        let rows = vpn_flow(flow);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        let n = normalise("tunnel", &rows[0]);
        assert_eq!(
            (
                n.columns["name"].as_str(),
                n.columns["state"].as_str(),
                n.columns["local_ip"].as_str(),
                n.columns["remote_ip"].as_str()
            ),
            ("TUN-HQ", "active", "203.0.113.10", "198.51.100.1")
        );
        assert_eq!(
            (
                rows[0]["tunnel_interface"].as_str(),
                rows[0]["monitor"].as_str(),
                rows[0]["tunnel_id"].as_str()
            ),
            (Some("tunnel.1"), Some("up"), Some("5"))
        );
        let sa = "<response status=\"success\"><result><ntun>1</ntun><nsa>1</nsa><entries><entry><gwid>1</gwid><tid>5</tid><peerip>198.51.100.1</peerip><name>TUN-HQ</name><gateway>GW-HQ</gateway><remain>2811</remain><life>3600</life><proto>ESP</proto><enc>A128</enc><hash>SHA256</hash><i_spi>9A1B2C3D</i_spi><o_spi>4E5F6A7B</o_spi></entry></entries></result></response>";
        let rows = vpn_ipsec_sa(sa);
        assert_eq!(
            (
                rows[0]["name"].as_str(),
                rows[0]["gateway"].as_str(),
                rows[0]["remote_ip"].as_str(),
                rows[0]["state"].as_str(),
                rows[0]["algorithm"].as_str()
            ),
            (
                Some("TUN-HQ"),
                Some("GW-HQ"),
                Some("198.51.100.1"),
                Some("up"),
                Some("ESP/A128/SHA256")
            )
        );
        let tunnel = "<response status=\"success\"><result><ntun>1</ntun><entries><entry><id>5</id><name>TUN-HQ</name><gw>GW-HQ</gw><TSi_ip>0.0.0.0</TSi_ip><TSi_prefix>0</TSi_prefix><TSr_ip>0.0.0.0</TSr_ip><TSr_prefix>0</TSr_prefix><proto>ESP</proto></entry></entries></result></response>";
        let rows = vpn_tunnel(tunnel);
        assert_eq!(
            (
                rows[0]["name"].as_str(),
                rows[0]["gateway"].as_str(),
                rows[0]["tunnel_id"].as_str(),
                rows[0]["local_proxy"].as_str()
            ),
            (Some("TUN-HQ"), Some("GW-HQ"), Some("5"), Some("0.0.0.0/0"))
        );
        let ike = "<response status=\"success\"><result><entry><gwid>1</gwid><name>GW-HQ</name><peer>192.0.2.30</peer><role>Init</role><algo>PSK/DH14/A256/SHA256</algo><created>Dec.02 08:12:40</created><stat>Established</stat><version>v2</version></entry></result></response>";
        let rows = vpn_ike_sa(ike);
        assert_eq!(
            (
                rows[0]["name"].as_str(),
                rows[0]["remote_ip"].as_str(),
                rows[0]["state"].as_str(),
                rows[0]["ike_version"].as_str()
            ),
            (Some("GW-HQ"), Some("192.0.2.30"), Some("up"), Some("v2"))
        );
        let gw = "<response status=\"success\"><result><entries><entry><gwid>1</gwid><name>GW-HQ</name><local-ip>203.0.113.10</local-ip><peer-ip>192.0.2.30</peer-ip><version>IKEv2</version></entry></entries></result></response>";
        let rows = vpn_gateway(gw);
        assert_eq!(
            (
                rows[0]["name"].as_str(),
                rows[0]["local_ip"].as_str(),
                rows[0]["remote_ip"].as_str(),
                rows[0]["ike_version"].as_str()
            ),
            (
                Some("GW-HQ"),
                Some("203.0.113.10"),
                Some("192.0.2.30"),
                Some("IKEv2")
            )
        );
        for r in [
            "panos_vpn_flow",
            "panos_vpn_ipsec_sa",
            "panos_vpn_tunnel",
            "panos_vpn_ike_sa",
            "panos_vpn_gateway",
            "panos_vlan_all",
            "panos_ospf_neighbor",
            "panos_bgp_peer",
            "panos_routing_interface",
        ] {
            assert!(reads_api_xml(r), "{r}");
        }
        assert!(
            !reads_api_xml("panos_routing_fib"),
            "its XML is not mapped to its text's keys"
        );
    }

    /// A reply in XML, as the API answers, is read as XML.
    #[test]
    fn an_xml_reply_is_read_as_xml() {
        let rows = routing_interface("<response status=\"success\"><result><dp0><ifnet><entry><name>ethernet1/1</name><addr>203.0.113.10/29</addr></entry><entry><name>ethernet1/2</name><addr>10.60.0.1/30</addr></entry></ifnet></dp0></result></response>");
        assert_eq!(rows.len(), 2, "{rows:#?}");
    }

    /// The two captures in the ntc-templates tests: ae1 of two members
    /// bundled to a partner, ae2 of one.
    #[test]
    fn each_ae_member_names_its_lacp_partner_and_its_own_port_number() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../resources/templates/tests/paloalto_panos/show_lacp_aggregate-ethernet_all",
        );
        for (file, groups) in [
            ("paloalto_panos_show_lacp_aggregate-ethernet_all.raw", 2),
            ("paloalto_panos_show_lacp_aggregate-ethernet_all2.raw", 5),
        ] {
            let rows = lacp(&std::fs::read_to_string(dir.join(file)).unwrap());
            let of = |t: &str| -> Vec<&Value> {
                rows.iter()
                    .filter(|r| r[crate::tables::TABLE_KEY] == t)
                    .collect()
            };
            let lags = of("lag");
            assert_eq!(lags.len(), groups, "{file}: {rows:#?}");
            assert_eq!(lags[0]["bundle_name"], "ae1");
            assert_eq!(
                lags[0]["member_interface"],
                json!(["ethernet1/19", "ethernet1/20"])
            );
            assert_eq!(lags[0]["mode"], "Active");
            assert_eq!(lags[0]["partner_system_mac"], "0a:00:00:aa:bb:cc");
            assert_eq!(lags[1]["member_interface"], json!(["ethernet1/11"]));
            let n = of("neighbor");
            assert!(n.len() >= 3, "{file}: {n:#?}");
            assert_eq!(n[0]["local_interface"], "ethernet1/19");
            assert_eq!(n[0]["remote_chassis_id"], "0a:00:00:aa:bb:cc");
            assert_eq!(n[0]["remote_port_id"], "3");
            assert_eq!(n[1]["local_interface"], "ethernet1/20");
            assert_eq!(n[1]["remote_port_id"], "1003");
            assert_eq!(n[2]["local_interface"], "ethernet1/11");
            assert_eq!(n[2]["remote_port_id"], "27");
            let i = of("interface");
            assert_eq!(
                i.iter()
                    .take(3)
                    .map(|r| (
                        r["interface"].as_str().unwrap(),
                        r["lacp_port_number"].as_str().unwrap()
                    ))
                    .collect::<Vec<_>>(),
                vec![
                    ("ethernet1/19", "34"),
                    ("ethernet1/20", "35"),
                    ("ethernet1/11", "26")
                ]
            );
            let d = of("device");
            assert_eq!(d.len(), 1);
            assert_eq!(d[0]["lacp_system_id"], "64:7c:e8:aa:bb:01");
        }
        assert!(lacp("").is_empty());
    }
}
