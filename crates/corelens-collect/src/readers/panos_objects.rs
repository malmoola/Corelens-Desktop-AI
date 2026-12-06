//! A PAN-OS firewall's address and service objects and its zones, read
//! from the raw `show config running`.
//!
//! **Built from documentation**, not from a device: the configuration's
//! layout is Palo Alto Networks' PAN-OS XML schema as the administrator's
//! guide and the XML API reference print it (`<address><entry name=…>
//! <ip-netmask>`, `<address-group><entry><static><member>`,
//! `<service><entry><protocol><tcp><port>`, `<service-group><entry>
//! <members><member>`, `<zone><entry><network><layer3><member>`), and the
//! CLI's two text forms from the CLI reference: the `set` lines a session
//! set to `config-output-format set` prints, and the hierarchical form
//! (`address { LAN { ip-netmask 10.0.0.0/16; } }`) it prints by default.
//! [`verified_against_hardware`] says so until a capture
//! replaces the simulated firewall's reply.
//!
//! Each object is one `fw_object` row, and its `kind` column says which of
//! the four it is, never the command it came from:
//!
//! | `kind`          | `type`                                        | what it holds |
//! |-----------------|-----------------------------------------------|---------------|
//! | `address`       | `ip-netmask`, `ip-range`, `ip-wildcard`, `fqdn` | `host`, or `network` and `mask` (a length), or `range_start` and `range_end`, or `fqdn`; a wildcard's value only in `value` |
//! | `address-group` | `static` or `dynamic`                         | `member`, the names comma-separated; a dynamic group's `filter` instead |
//! | `service`       | `tcp`, `udp`, `sctp`                          | `protocol`, `port_op` (`eq` or `range`), `port_start`, `port_end`; one row per port or range of a list, `source_port` beside |
//! | `service-group` | `group`                                       | `member`, the names comma-separated |
//!
//! Where it was defined (`shared`, or the virtual system's name) is
//! `scope`, where the reply says. Zones are `fw_zone` rows, each with its
//! interfaces. Every row names its table in `_table`.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::tables::TABLE_KEY;

/// No reply from a firewall has been read by this yet.
pub fn verified_against_hardware() -> bool {
    false
}

/// The `kind` of an address object.
pub const ADDRESS: &str = "address";
/// The `kind` of an address group, static or dynamic.
pub const ADDRESS_GROUP: &str = "address-group";
/// The `kind` of a service object.
pub const SERVICE: &str = "service";
/// The `kind` of a service group.
pub const SERVICE_GROUP: &str = "service-group";

/// One object or zone as the configuration defines it, before it is rows.
#[derive(Debug, Default, Clone)]
struct Def {
    /// `shared` or a virtual system's name.
    scope: Option<String>,
    /// `address`, `address-group`, `service`, `service-group` or `zone`.
    what: String,
    name: String,
    /// An address's form and its value: `ip-netmask`, `ip-range`,
    /// `ip-wildcard`, `fqdn`.
    form: Option<(String, String)>,
    /// A static group's or a service group's members; a zone's interfaces.
    members: Vec<String>,
    /// A dynamic group's filter.
    filter: Option<String>,
    /// A service's protocol, its destination ports and source ports.
    protocol: Option<String>,
    port: Option<String>,
    source_port: Option<String>,
}

const SECTIONS: &[&str] = &[
    "address",
    "address-group",
    "service",
    "service-group",
    "zone",
];

/// The objects and zones of a `show config running` reply, in XML, in
/// `set` lines or in the hierarchical form. A reply that is none of them
/// holds none.
pub fn read(raw: &str) -> Vec<Value> {
    let t = raw.trim_start();
    let defs = if t.starts_with('<') {
        from_xml(t)
    } else {
        from_text(raw)
    };
    defs.iter().flat_map(rows).collect()
}

/// The element's own text, trimmed; `None` when it is empty.
fn text(n: roxmltree::Node) -> Option<String> {
    n.text()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.has_tag_name(tag))
}

fn members_of(n: roxmltree::Node) -> Vec<String> {
    n.descendants()
        .filter(|c| c.is_element() && c.has_tag_name("member"))
        .filter_map(text)
        .collect()
}

fn from_xml(raw: &str) -> Vec<Def> {
    let Ok(doc) = roxmltree::Document::parse(raw.trim_end()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for section in doc
        .descendants()
        .filter(|n| n.is_element() && SECTIONS.contains(&n.tag_name().name()))
    {
        // Only where objects are defined: `shared`, or a virtual system's
        // entry. An `<address>` met anywhere else is some other setting's.
        let Some(parent) = section.parent_element() else {
            continue;
        };
        let scope = if parent.has_tag_name("shared") {
            "shared".to_string()
        } else if parent.has_tag_name("entry")
            && parent
                .parent_element()
                .is_some_and(|g| g.has_tag_name("vsys"))
        {
            parent.attribute("name").unwrap_or_default().to_string()
        } else {
            continue;
        };
        let what = section.tag_name().name();
        for e in section
            .children()
            .filter(|c| c.is_element() && c.has_tag_name("entry"))
        {
            let Some(name) = e.attribute("name").map(str::trim).filter(|n| !n.is_empty()) else {
                continue;
            };
            let mut d = Def {
                scope: Some(scope.clone()),
                what: what.into(),
                name: name.into(),
                ..Def::default()
            };
            match what {
                "address" => {
                    d.form = ["ip-netmask", "ip-range", "ip-wildcard", "fqdn"]
                        .iter()
                        .find_map(|f| child(e, f).and_then(text).map(|v| (f.to_string(), v)));
                }
                "address-group" => {
                    if let Some(s) = child(e, "static") {
                        d.members = members_of(s);
                    }
                    d.filter = child(e, "dynamic")
                        .and_then(|x| child(x, "filter"))
                        .and_then(text);
                }
                "service" => {
                    if let Some(p) =
                        child(e, "protocol").and_then(|p| p.children().find(|c| c.is_element()))
                    {
                        d.protocol = Some(p.tag_name().name().to_string());
                        d.port = child(p, "port").and_then(text);
                        d.source_port = child(p, "source-port").and_then(text);
                    }
                }
                "service-group" => {
                    if let Some(m) = child(e, "members") {
                        d.members = members_of(m);
                    }
                }
                _ => {
                    if let Some(n) = child(e, "network") {
                        d.members = members_of(n);
                    }
                }
            }
            out.push(d);
        }
    }
    out
}

/// A line's or a block's words: a quoted word is one, its quotes taken
/// off. With `punctuation`, `{`, `}` and `;` outside quotes are words of
/// their own, as the hierarchical form needs.
fn words(text: &str, punctuation: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let flush = |cur: &mut String, started: &mut bool, out: &mut Vec<String>| {
        if *started || !cur.is_empty() {
            out.push(std::mem::take(cur));
        }
        *started = false;
    };
    for c in text.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => flush(&mut cur, &mut started, &mut out),
            None if punctuation && matches!(c, '{' | '}' | ';') => {
                flush(&mut cur, &mut started, &mut out);
                out.push(c.to_string());
            }
            None => cur.push(c),
        }
    }
    flush(&mut cur, &mut started, &mut out);
    out
}

/// `[ a b ]` or `a`: the values from `at` on.
fn values(w: &[String]) -> Vec<String> {
    match w.first().map(String::as_str) {
        Some("[") => w[1..].iter().take_while(|v| *v != "]").cloned().collect(),
        Some(_) => vec![w[0].clone()],
        None => Vec::new(),
    }
}

/// Each statement of the configuration as its full path of words, the
/// way a `set` line writes it without `set`: from `set` lines when the
/// reply has them, else from the hierarchical form (`address { LAN {
/// ip-netmask 10.0.0.0/16; } }` is `address LAN ip-netmask 10.0.0.0/16`).
fn statements(raw: &str) -> Vec<Vec<String>> {
    let set: Vec<Vec<String>> = raw
        .lines()
        .map(|l| words(l.trim(), false))
        .filter(|w| w.first().map(String::as_str) == Some("set"))
        .map(|w| w[1..].to_vec())
        .collect();
    if !set.is_empty() {
        return set;
    }
    let mut out = Vec::new();
    let mut path: Vec<String> = Vec::new();
    let mut depths: Vec<usize> = Vec::new();
    let mut statement: Vec<String> = Vec::new();
    for w in words(raw, true) {
        match w.as_str() {
            "{" => {
                depths.push(statement.len());
                path.append(&mut statement);
            }
            ";" => {
                let mut full = path.clone();
                full.append(&mut statement);
                out.push(full);
            }
            "}" => {
                statement.clear();
                let n = depths.pop().unwrap_or(0);
                path.truncate(path.len().saturating_sub(n));
            }
            _ => statement.push(w),
        }
    }
    out
}

fn from_text(raw: &str) -> Vec<Def> {
    let mut order: Vec<(Option<String>, String, String)> = Vec::new();
    let mut defs: BTreeMap<(Option<String>, String, String), Def> = BTreeMap::new();
    for w in statements(raw) {
        // A section where objects are defined: at the top (a single
        // virtual system's `set` lines), under `shared`, or under
        // `vsys <name>`. The same word anywhere else is another setting's.
        let at = (0..w.len()).find(|&i| {
            SECTIONS.contains(&w[i].as_str())
                && (i == 0 || w[i - 1] == "shared" || (i >= 2 && w[i - 2] == "vsys"))
        });
        let Some(i) = at else { continue };
        let scope = if i == 0 {
            None
        } else if w[i - 1] == "shared" {
            Some("shared".to_string())
        } else {
            Some(w[i - 1].clone())
        };
        let rest = &w[i..];
        let (Some(what), Some(name)) = (rest.first(), rest.get(1)) else {
            continue;
        };
        let key = (scope.clone(), what.clone(), name.clone());
        let d = defs.entry(key.clone()).or_insert_with(|| {
            order.push(key);
            Def {
                scope,
                what: what.clone(),
                name: name.clone(),
                ..Def::default()
            }
        });
        let attr = &rest[2..];
        let word = |i: usize| attr.get(i).map(String::as_str);
        match (what.as_str(), word(0)) {
            ("address", Some(f @ ("ip-netmask" | "ip-range" | "ip-wildcard" | "fqdn"))) => {
                if let Some(v) = word(1) {
                    d.form = Some((f.to_string(), v.to_string()));
                }
            }
            ("address-group", Some("static")) => d.members.extend(values(&attr[1..])),
            ("address-group", Some("dynamic")) if word(1) == Some("filter") => {
                d.filter = word(2).map(str::to_string)
            }
            ("service", Some("protocol")) => {
                if let Some(p) = word(1) {
                    d.protocol = Some(p.to_string());
                }
                match (word(2), word(3)) {
                    (Some("port"), Some(v)) => d.port = Some(v.to_string()),
                    (Some("source-port"), Some(v)) => d.source_port = Some(v.to_string()),
                    _ => {}
                }
            }
            ("service-group", Some("members")) => d.members.extend(values(&attr[1..])),
            ("zone", Some("network")) if attr.len() > 2 => d.members.extend(values(&attr[2..])),
            _ => {}
        }
    }
    order.into_iter().filter_map(|k| defs.remove(&k)).collect()
}

/// The rows one definition gives.
fn rows(d: &Def) -> Vec<Value> {
    let mut base = Map::new();
    base.insert("name".into(), json!(d.name));
    if let Some(s) = &d.scope {
        base.insert("scope".into(), json!(s));
    }
    let row = |table: &str, fields: Value| {
        let mut m = base.clone();
        m.insert(TABLE_KEY.into(), json!(table));
        if let Value::Object(f) = fields {
            m.extend(f);
        }
        Value::Object(m)
    };
    match d.what.as_str() {
        "zone" => vec![row("fw_zone", json!({"interfaces": d.members.join(", ")}))],
        "address" => {
            let fields = match &d.form {
                Some((f, v)) if f == "ip-netmask" => match v.split_once('/') {
                    Some((ip, len)) if !is_host_length(ip, len) => {
                        json!({"type": f, "network": ip, "mask": len})
                    }
                    Some((ip, _)) => json!({"type": f, "host": ip}),
                    None => json!({"type": f, "host": v}),
                },
                Some((f, v)) if f == "ip-range" => match v.split_once('-') {
                    Some((a, z)) => {
                        json!({"type": f, "range_start": a.trim(), "range_end": z.trim()})
                    }
                    None => json!({"type": f, "value": v}),
                },
                Some((f, v)) if f == "fqdn" => json!({"type": f, "fqdn": v}),
                // A wildcard mask is not a prefix: kept, never read as one.
                Some((f, v)) => json!({"type": f, "value": v}),
                None => json!({}),
            };
            let mut r = row("fw_object", fields);
            r[KIND] = json!(ADDRESS);
            vec![r]
        }
        "address-group" => {
            let fields = match &d.filter {
                Some(f) if d.members.is_empty() => json!({"type": "dynamic", "filter": f}),
                _ => json!({"type": "static", "member": d.members.join(", ")}),
            };
            let mut r = row("fw_object", fields);
            r[KIND] = json!(ADDRESS_GROUP);
            vec![r]
        }
        "service-group" => {
            let mut r = row(
                "fw_object",
                json!({"type": "group", "member": d.members.join(", ")}),
            );
            r[KIND] = json!(SERVICE_GROUP);
            vec![r]
        }
        _ => {
            let protocol = d.protocol.clone().unwrap_or_default();
            let mut ports: Vec<Value> = d
                .port
                .as_deref()
                .unwrap_or("")
                .split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(port_fields)
                .collect();
            // A PAN-OS service always gives its protocol a port. One read
            // with no port, or no protocol, is kept with no protocol
            // column: it says what it matches no more than its name does,
            // and is never read as every port of its protocol.
            let whole = !protocol.is_empty() && !ports.is_empty();
            if ports.is_empty() {
                ports.push(json!({}));
            }
            ports
                .into_iter()
                .map(|p| {
                    let mut r = row("fw_object", p);
                    r[KIND] = json!(SERVICE);
                    if !protocol.is_empty() {
                        r["type"] = json!(protocol);
                    }
                    if whole {
                        r["protocol"] = json!(protocol);
                    }
                    if let Some(s) = &d.source_port {
                        r["source_port"] = json!(s);
                    }
                    r
                })
                .collect()
        }
    }
}

const KIND: &str = "kind";

/// `/32` on an IPv4 address and `/128` on an IPv6 one are one host.
fn is_host_length(ip: &str, len: &str) -> bool {
    matches!(
        (ip.contains(':'), len.trim()),
        (false, "32") | (true, "128")
    )
}

/// `443` or `1000-2000` as the port columns.
fn port_fields(p: &str) -> Value {
    match p.split_once('-') {
        Some((a, z)) => {
            json!({"port_operator": "range", "port_start": a.trim(), "port_end": z.trim()})
        }
        None => json!({"port_operator": "eq", "port_start": p}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::normalise_all;

    fn table(rows: &[Value], t: &str) -> Vec<BTreeMap<String, String>> {
        normalise_all(&["fw_object".into(), "fw_zone".into()], rows)
            .into_iter()
            .filter(|n| n.table == t)
            .map(|n| n.columns)
            .collect()
    }

    fn cols(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    // Reconstructed from the PAN-OS XML schema; invented names and
    // documentation addresses.
    const XML: &str = r#"<config version="11.1.0">
  <shared>
    <address>
      <entry name="NTP-POOL"><fqdn>ntp.example.net</fqdn></entry>
    </address>
    <service/>
  </shared>
  <devices>
    <entry name="localhost.localdomain">
      <deviceconfig><system><ip-address>192.0.2.1</ip-address></system></deviceconfig>
      <network><ike><gateway><entry name="GW"><peer-address><ip>192.0.2.9</ip></peer-address></entry></gateway></ike></network>
      <vsys>
        <entry name="vsys1">
          <zone>
            <entry name="trust"><network><layer3><member>ethernet1/2</member><member>ethernet1/4</member></layer3></network></entry>
          </zone>
          <address>
            <entry name="LAN"><ip-netmask>10.0.0.0/16</ip-netmask><description>users</description></entry>
            <entry name="SRV-1"><ip-netmask>10.0.1.10</ip-netmask></entry>
            <entry name="SRV-2"><ip-netmask>10.0.1.11/32</ip-netmask></entry>
            <entry name="POOL"><ip-range>10.0.2.10-10.0.2.20</ip-range></entry>
            <entry name="ODD"><ip-wildcard>10.0.0.1/0.0.255.0</ip-wildcard></entry>
          </address>
          <address-group>
            <entry name="SERVERS"><static><member>SRV-1</member><member>SRV-2</member></static></entry>
            <entry name="TAGGED"><dynamic><filter>'web' and 'prod'</filter></dynamic></entry>
          </address-group>
          <service>
            <entry name="WEB-ALT"><protocol><tcp><port>8080,8443-8445</port></tcp></protocol></entry>
            <entry name="SYSLOG-TLS"><protocol><udp><port>6514</port><source-port>514</source-port></udp></protocol></entry>
          </service>
          <service-group>
            <entry name="ADMIN"><members><member>WEB-ALT</member><member>service-https</member></members></entry>
          </service-group>
          <rulebase><security><rules><entry name="r1"><source><member>LAN</member></source><service><member>ADMIN</member></service></entry></rules></security></rulebase>
        </entry>
      </vsys>
    </entry>
  </devices>
</config>"#;

    #[test]
    fn xml_objects_are_rows_whose_kind_says_what_each_is() {
        let rows = read(XML);
        let objects = table(&rows, "fw_object");
        let by = |name: &str| {
            objects
                .iter()
                .filter(|o| o["name"] == name)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            by("NTP-POOL"),
            vec![cols(&[
                ("name", "NTP-POOL"),
                ("kind", "address"),
                ("type", "fqdn"),
                ("fqdn", "ntp.example.net")
            ])]
        );
        assert_eq!(
            by("LAN"),
            vec![cols(&[
                ("name", "LAN"),
                ("kind", "address"),
                ("type", "ip-netmask"),
                ("network", "10.0.0.0"),
                ("mask", "16")
            ])]
        );
        assert_eq!(
            by("SRV-1"),
            vec![cols(&[
                ("name", "SRV-1"),
                ("kind", "address"),
                ("type", "ip-netmask"),
                ("host", "10.0.1.10")
            ])]
        );
        assert_eq!(by("SRV-2")[0]["host"], "10.0.1.11");
        assert_eq!(
            by("POOL"),
            vec![cols(&[
                ("name", "POOL"),
                ("kind", "address"),
                ("type", "ip-range"),
                ("range_start", "10.0.2.10"),
                ("range_end", "10.0.2.20")
            ])]
        );
        // A wildcard is no prefix: nothing an address could be matched against.
        assert_eq!(
            by("ODD"),
            vec![cols(&[
                ("name", "ODD"),
                ("kind", "address"),
                ("type", "ip-wildcard")
            ])]
        );
        assert_eq!(
            by("SERVERS"),
            vec![cols(&[
                ("name", "SERVERS"),
                ("kind", "address-group"),
                ("type", "static"),
                ("member", "SRV-1, SRV-2")
            ])]
        );
        assert_eq!(
            by("TAGGED"),
            vec![cols(&[
                ("name", "TAGGED"),
                ("kind", "address-group"),
                ("type", "dynamic")
            ])]
        );
        assert_eq!(
            by("WEB-ALT"),
            vec![
                cols(&[
                    ("name", "WEB-ALT"),
                    ("kind", "service"),
                    ("type", "tcp"),
                    ("protocol", "tcp"),
                    ("port_op", "eq"),
                    ("port_start", "8080")
                ]),
                cols(&[
                    ("name", "WEB-ALT"),
                    ("kind", "service"),
                    ("type", "tcp"),
                    ("protocol", "tcp"),
                    ("port_op", "range"),
                    ("port_start", "8443"),
                    ("port_end", "8445")
                ]),
            ]
        );
        assert_eq!(by("SYSLOG-TLS")[0]["protocol"], "udp");
        assert_eq!(
            by("ADMIN"),
            vec![cols(&[
                ("name", "ADMIN"),
                ("kind", "service-group"),
                ("type", "group"),
                ("member", "WEB-ALT, service-https")
            ])]
        );
        // Nothing from the IKE gateway's or the management's addresses, nor
        // a rule's members.
        assert_eq!(objects.len(), 12, "{objects:#?}");

        let extra = |name: &str| rows.iter().find(|r| r["name"] == name).unwrap().clone();
        assert_eq!(extra("NTP-POOL")["scope"], "shared");
        assert_eq!(extra("LAN")["scope"], "vsys1");
        assert_eq!(extra("TAGGED")["filter"], "'web' and 'prod'");
        assert_eq!(extra("ODD")["value"], "10.0.0.1/0.0.255.0");
        assert_eq!(
            rows.iter().find(|r| r["name"] == "SYSLOG-TLS").unwrap()["source_port"],
            "514"
        );

        assert_eq!(
            table(&rows, "fw_zone"),
            vec![cols(&[
                ("name", "trust"),
                ("interfaces", "ethernet1/2, ethernet1/4")
            ])]
        );
        assert!(!verified_against_hardware());
    }

    /// A service read with no port, or no protocol, carries no protocol
    /// column, so nothing reads it as every port or every service.
    #[test]
    fn a_service_with_no_port_or_no_protocol_has_no_protocol_column() {
        let xml = XML.replace(
            "<entry name=\"WEB-ALT\">",
            "<entry name=\"NO-PORT\"><protocol><tcp/></protocol></entry><entry name=\"NO-PROTO\"><protocol/></entry><entry name=\"WEB-ALT\">",
        );
        let rows = read(&xml);
        let objects = table(&rows, "fw_object");
        let by = |name: &str| {
            objects
                .iter()
                .filter(|o| o["name"] == name)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            by("NO-PORT"),
            vec![cols(&[
                ("name", "NO-PORT"),
                ("kind", "service"),
                ("type", "tcp")
            ])]
        );
        assert_eq!(
            by("NO-PROTO"),
            vec![cols(&[("name", "NO-PROTO"), ("kind", "service")])]
        );
    }

    /// The same configuration as the CLI prints it after
    /// `set cli config-output-format set`, from the CLI reference.
    #[test]
    fn set_lines_give_the_rows_the_xml_gives() {
        let set = "set deviceconfig system ip-address 192.0.2.1
set shared address NTP-POOL fqdn ntp.example.net
set zone trust network layer3 [ ethernet1/2 ethernet1/4 ]
set address LAN ip-netmask 10.0.0.0/16
set address LAN description users
set address SRV-1 ip-netmask 10.0.1.10
set address SRV-2 ip-netmask 10.0.1.11/32
set address POOL ip-range 10.0.2.10-10.0.2.20
set address ODD ip-wildcard 10.0.0.1/0.0.255.0
set address-group SERVERS static [ SRV-1 SRV-2 ]
set address-group TAGGED dynamic filter \"'web' and 'prod'\"
set service WEB-ALT protocol tcp port 8080,8443-8445
set service SYSLOG-TLS protocol udp port 6514
set service SYSLOG-TLS protocol udp source-port 514
set service-group ADMIN members [ WEB-ALT service-https ]
set rulebase security rules r1 source LAN
";
        let (from_set, from_xml) = (read(set), read(XML));
        assert_eq!(table(&from_set, "fw_object"), table(&from_xml, "fw_object"));
        assert_eq!(table(&from_set, "fw_zone"), table(&from_xml, "fw_zone"));
        // A single virtual system's `set` lines do not name it.
        assert!(from_set
            .iter()
            .find(|r| r["name"] == "LAN")
            .unwrap()
            .get("scope")
            .is_none());
        assert_eq!(
            from_set.iter().find(|r| r["name"] == "NTP-POOL").unwrap()["scope"],
            "shared"
        );
        // A name with a space, quoted.
        let quoted = read("set vsys vsys2 address \"WEB FARM\" ip-netmask 192.0.2.0/24\n");
        assert_eq!(
            (
                quoted[0]["name"].as_str(),
                quoted[0]["scope"].as_str(),
                quoted[0]["network"].as_str()
            ),
            (Some("WEB FARM"), Some("vsys2"), Some("192.0.2.0"))
        );
    }

    /// The hierarchical form, as the CLI prints it by default.
    #[test]
    fn the_hierarchical_form_gives_the_rows_the_xml_gives() {
        let tree = r#"config {
  shared {
    address {
      NTP-POOL {
        fqdn ntp.example.net;
      }
    }
  }
  devices {
    localhost.localdomain {
      deviceconfig {
        system {
          ip-address 192.0.2.1;
        }
      }
      vsys {
        vsys1 {
          zone {
            trust {
              network {
                layer3 [ ethernet1/2 ethernet1/4 ];
              }
            }
          }
          address {
            LAN {
              ip-netmask 10.0.0.0/16;
              description "users; and their {laptops}";
            }
            SRV-1 {
              ip-netmask 10.0.1.10;
            }
            SRV-2 {
              ip-netmask 10.0.1.11/32;
            }
            POOL {
              ip-range 10.0.2.10-10.0.2.20;
            }
            ODD {
              ip-wildcard 10.0.0.1/0.0.255.0;
            }
          }
          address-group {
            SERVERS {
              static [ SRV-1 SRV-2 ];
            }
            TAGGED {
              dynamic {
                filter "'web' and 'prod'";
              }
            }
          }
          service {
            WEB-ALT {
              protocol {
                tcp {
                  port 8080,8443-8445;
                }
              }
            }
            SYSLOG-TLS {
              protocol {
                udp {
                  port 6514;
                  source-port 514;
                }
              }
            }
          }
          service-group {
            ADMIN {
              members [ WEB-ALT service-https ];
            }
          }
          rulebase {
            security {
              rules {
                r1 {
                  source LAN;
                  service ADMIN;
                }
              }
            }
          }
        }
      }
    }
  }
}
"#;
        let (from_tree, from_xml) = (read(tree), read(XML));
        assert_eq!(
            table(&from_tree, "fw_object"),
            table(&from_xml, "fw_object")
        );
        assert_eq!(table(&from_tree, "fw_zone"), table(&from_xml, "fw_zone"));
        let scope = |rows: &[Value]| rows.iter().map(|r| r["scope"].clone()).collect::<Vec<_>>();
        assert_eq!(scope(&from_tree), scope(&from_xml));
    }

    #[test]
    fn a_reply_with_no_configuration_is_no_rows() {
        assert!(read("").is_empty());
        assert!(read("Invalid syntax.\n").is_empty());
        assert!(read("<response status=\"error\"><msg>not allowed</msg></response>").is_empty());
    }
}
