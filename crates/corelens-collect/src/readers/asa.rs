//! ASA access lists and where they are applied, its failover pair, its NAT
//! rules and its `show version`.
//!
//! Built from Cisco's ASA command reference: `show running-config
//! access-list` has no ntc template, and ntc's `access-group` template
//! matches only `… in interface …`, stopping with an error on an `out` or
//! `global` line. **Every reader here has since met a virtual ASAv 9.24(1)
//! failover pair in a lab** (`corelens-discover/fixtures/asav924`, captured
//! and anonymised), so [`verified_against_hardware`] is `true` for that
//! release; other releases are read as the command reference and ntc's
//! captures describe them.
//!
//! An access-list line becomes one rule: the list's name, its line number
//! (remarks count, as the ASA numbers them), the action, source, destination
//! and service in the forms the path builder reads (`192.0.2.0/24`, `any`,
//! an object's name, `tcp/443`, `tcp/1000-2000`), and `enabled: no` for an
//! `inactive` line. What the reader cannot express it keeps as written, so a
//! rule it only half-understood is undetermined downstream rather than wrong.

use serde_json::{json, Map, Value};

pub fn verified_against_hardware() -> bool {
    true
}

/// The ASA's own names for well-known ports (its command reference's
/// "TCP and UDP ports" literals).
fn port_number(name: &str) -> Option<u16> {
    if let Ok(n) = name.parse() {
        return Some(n);
    }
    Some(match name {
        "aol" => 5190,
        "bgp" => 179,
        "chargen" => 19,
        "citrix-ica" => 1494,
        "ctiqbe" => 2748,
        "daytime" => 13,
        "discard" => 9,
        "domain" => 53,
        "echo" => 7,
        "exec" => 512,
        "finger" => 79,
        "ftp" => 21,
        "ftp-data" => 20,
        "gopher" => 70,
        "h323" => 1720,
        "hostname" => 101,
        "http" | "www" => 80,
        "https" => 443,
        "ident" => 113,
        "imap4" => 143,
        "irc" => 194,
        "kerberos" => 750,
        "klogin" => 543,
        "kshell" => 544,
        "ldap" => 389,
        "ldaps" => 636,
        "login" => 513,
        "lotusnotes" => 1352,
        "lpd" => 515,
        "netbios-ssn" => 139,
        "nfs" => 2049,
        "nntp" => 119,
        "pop2" => 109,
        "pop3" => 110,
        "pptp" => 1723,
        "rsh" | "cmd" => 514,
        "rtsp" => 554,
        "sip" => 5060,
        "smtp" => 25,
        "sqlnet" => 1521,
        "ssh" => 22,
        "sunrpc" => 111,
        "tacacs" => 49,
        "talk" => 517,
        "telnet" => 23,
        "uucp" => 540,
        "whois" => 43,
        "biff" => 512,
        "bootpc" => 68,
        "bootps" => 67,
        "isakmp" => 500,
        "nameserver" => 42,
        "netbios-dgm" => 138,
        "netbios-ns" => 137,
        "ntp" => 123,
        "radius" => 1645,
        "radius-acct" => 1646,
        "rip" => 520,
        "snmp" => 161,
        "snmptrap" => 162,
        "syslog" => 514,
        "tftp" => 69,
        "vxlan" => 4789,
        "xdmcp" => 177,
        _ => return None,
    })
}

fn mask_len(m: &str) -> Option<u8> {
    let m: std::net::Ipv4Addr = m.parse().ok()?;
    let bits = u32::from(m);
    (bits.leading_ones() + bits.trailing_zeros() == 32).then(|| bits.leading_ones() as u8)
}

/// One address operand, consumed from the tokens: `any`, `any4`, `host A`,
/// `A MASK`, `object N`, `object-group N`, `interface IF`.
fn address(t: &[&str], i: &mut usize) -> Option<String> {
    let first = *t.get(*i)?;
    *i += 1;
    Some(match first {
        "any" | "any4" | "any6" => "any".to_string(),
        "host" => {
            let a = *t.get(*i)?;
            *i += 1;
            a.to_string()
        }
        "object" | "object-group" => {
            let n = *t.get(*i)?;
            *i += 1;
            n.to_string()
        }
        "interface" => {
            let n = *t.get(*i)?;
            *i += 1;
            format!("interface {n}")
        }
        a if a.parse::<std::net::Ipv4Addr>().is_ok() => match t.get(*i).and_then(|m| mask_len(m)) {
            Some(len) => {
                *i += 1;
                format!("{a}/{len}")
            }
            None => a.to_string(),
        },
        other => other.to_string(),
    })
}

/// A port operand after an address: `eq P`, `lt P`, `gt P`, `range A B`,
/// `neq P`. `None` when the next token is not one.
fn port(t: &[&str], i: &mut usize) -> Option<(String, Option<u16>, Option<u16>)> {
    let op = *t.get(*i)?;
    match op {
        "eq" | "lt" | "gt" | "neq" => {
            let p = *t.get(*i + 1)?;
            *i += 2;
            let n = port_number(p);
            Some(match op {
                "eq" => (format!("eq {p}"), n, n),
                "lt" => (format!("lt {p}"), Some(1), n.map(|n| n.saturating_sub(1))),
                "gt" => (
                    format!("gt {p}"),
                    n.map(|n| n.saturating_add(1)),
                    Some(65535),
                ),
                _ => (format!("neq {p}"), None, None),
            })
        }
        "range" => {
            let (a, z) = (*t.get(*i + 1)?, *t.get(*i + 2)?);
            *i += 3;
            Some((format!("range {a} {z}"), port_number(a), port_number(z)))
        }
        _ => None,
    }
}

/// `show running-config access-list`, one row per rule line.
pub fn access_list(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut line_of: std::collections::BTreeMap<String, u32> = Default::default();
    for text in raw.lines() {
        let tokens: Vec<&str> = text.split_whitespace().collect();
        if tokens.first() != Some(&"access-list") || tokens.len() < 3 {
            continue;
        }
        let acl = tokens[1].to_string();
        let n = line_of.entry(acl.clone()).or_insert(0);
        *n += 1;
        let line = *n;
        let mut i = 2;
        if tokens.get(i) == Some(&"line") {
            i += 2;
        }
        let kind = tokens.get(i).copied().unwrap_or("");
        if kind == "remark" {
            continue;
        }
        let mut row = Map::new();
        row.insert("name".into(), json!(acl));
        row.insert("line".into(), json!(line.to_string()));
        row.insert("text".into(), json!(text.trim()));
        let mut enabled = true;
        match kind {
            "standard" => {
                i += 1;
                let action = tokens.get(i).copied().unwrap_or("");
                i += 1;
                row.insert("action".into(), json!(action));
                row.insert("source".into(), json!("any"));
                if let Some(d) = address(&tokens, &mut i) {
                    row.insert("destination".into(), json!(d));
                }
                row.insert("service".into(), json!("ip"));
            }
            "extended" => {
                i += 1;
                let action = tokens.get(i).copied().unwrap_or("");
                i += 1;
                row.insert("action".into(), json!(action));
                // The protocol: a name or number, or a service object.
                let proto = match tokens.get(i).copied() {
                    Some("object") | Some("object-group") => {
                        i += 1;
                        let n = tokens.get(i).copied().unwrap_or("");
                        i += 1;
                        (n.to_string(), true)
                    }
                    Some(p) => {
                        i += 1;
                        (p.to_string(), false)
                    }
                    None => (String::new(), false),
                };
                let src = address(&tokens, &mut i);
                let src_port = port(&tokens, &mut i);
                let dst = address(&tokens, &mut i);
                let dst_port = port(&tokens, &mut i);
                // A service group after the destination: `object-group WEB-PORTS`.
                let mut dst_group = None;
                if tokens.get(i) == Some(&"object-group") {
                    dst_group = tokens.get(i + 1).map(|s| s.to_string());
                    i += 2;
                }
                for t in &tokens[i.min(tokens.len())..] {
                    if *t == "inactive" {
                        enabled = false;
                    }
                }
                if let Some(s) = src {
                    row.insert("source".into(), json!(s));
                }
                if let Some(d) = dst {
                    row.insert("destination".into(), json!(d));
                }
                let (p, is_object) = proto;
                let service = if is_object {
                    p
                } else if let Some(g) = dst_group {
                    g
                } else {
                    match (&dst_port, p.as_str()) {
                        (None, "ip") => "ip".into(),
                        (None, other) => other.to_string(),
                        (Some((_, Some(a), Some(z))), proto) if a == z => format!("{proto}/{a}"),
                        (Some((_, Some(a), Some(z))), proto) => format!("{proto}/{a}-{z}"),
                        // `neq`, or a port name the ASA list does not hold: kept as written.
                        (Some((written, _, _)), proto) => format!("{proto} {written}"),
                    }
                };
                let service = match src_port {
                    Some((written, _, _)) => format!("{service} source {written}"),
                    None => service,
                };
                row.insert("service".into(), json!(service));
            }
            // webtype, ethertype: not traffic the path builder follows.
            _ => continue,
        }
        row.insert("enabled".into(), json!(if enabled { "yes" } else { "no" }));
        out.push(Value::Object(row));
    }
    out
}

/// `show running-config access-group`: where each list applies.
pub fn access_group(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for text in raw.lines() {
        let t: Vec<&str> = text.split_whitespace().collect();
        if t.first() != Some(&"access-group") || t.len() < 3 {
            continue;
        }
        let acl = t[1];
        match t[2] {
            "global" => out.push(json!({"access_list": acl, "direction": "global"})),
            dir @ ("in" | "out") if t.get(3) == Some(&"interface") => {
                if let Some(iface) = t.get(4) {
                    out.push(json!({"access_list": acl, "direction": dir, "interface": iface}));
                }
            }
            _ => {}
        }
    }
    out
}

/// `show nameif`: each interface's name in the configuration and its
/// security level, as a zone of its own. ACLs, NAT and the routing table
/// speak of `outside` and `inside`; the address table of `GigabitEthernet0/0`.
/// The zone joins the two, and its security level decides what an interface
/// with no access list allows.
pub fn nameif(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for text in raw.lines() {
        let t: Vec<&str> = text.split_whitespace().collect();
        if t.len() != 3 || t[0] == "Interface" {
            continue;
        }
        let Ok(level) = t[2].parse::<u8>() else {
            continue;
        };
        if level > 100 {
            continue;
        }
        out.push(json!({"name": t[1], "interfaces": format!("{}, {}", t[0], t[1]), "security": level.to_string()}));
    }
    out
}

/// `show failover`: one row per unit of a failover pair — its unit
/// (`Primary`/`Secondary`), its state (`Active`, `Standby Ready`, or per
/// context group in active/active), its serial where the ASA prints one,
/// the interface addresses listed under it (`addresses`, which name the
/// unit on releases that print no serial), and the failover link on this
/// unit's row. A stand-alone ASA
/// (`Failover Off`) is in no pair and gives no rows; ntc's template stops
/// with an error on its `Failover LAN Interface: not Configured` line.
/// Unlike the readers above, this one is tested on ntc-templates' seven
/// captures from real units as well.
pub fn failover(raw: &str) -> Vec<Value> {
    let lines: Vec<&str> = raw.lines().map(str::trim).collect();
    if !lines
        .iter()
        .any(|l| l.split_whitespace().collect::<Vec<_>>() == ["Failover", "On"])
    {
        return Vec::new();
    }
    let after = |prefix: &str| {
        lines
            .iter()
            .find_map(|l| l.strip_prefix(prefix))
            .map(str::trim)
    };
    let link = after("Failover LAN Interface:").map(str::to_string);
    let (ours, mate) = match after("Serial Number:") {
        // `Ours JAF1610APKQ, Mate JAF1610ALGM`
        Some(v) => {
            let (o, m) = v.split_once(',').unwrap_or((v, ""));
            (
                o.trim().strip_prefix("Ours").map(|x| x.trim().to_string()),
                m.trim().strip_prefix("Mate").map(|x| x.trim().to_string()),
            )
        }
        None => (None, None),
    };
    let mut rows = Vec::new();
    for (head, serial, this) in [("This host:", ours, true), ("Other host:", mate, false)] {
        let Some(at) = lines.iter().position(|l| l.starts_with(head)) else {
            continue;
        };
        let rest = lines[at][head.len()..].trim();
        let (unit, state) = match rest.split_once(" - ") {
            Some((u, s)) => (u.trim().to_string(), s.trim().to_string()),
            None => {
                // Active/active: a state per failover group on the lines below.
                let groups: Vec<String> = lines[at + 1..]
                    .iter()
                    .take_while(|l| !l.starts_with("Other host:") && !l.starts_with("Stateful"))
                    .filter_map(|l| {
                        l.strip_prefix("Group ")
                            .and_then(|g| g.split_once(" State:"))
                            .map(|(n, st)| format!("group {} {}", n.trim(), st.trim()))
                    })
                    .collect();
                (rest.to_string(), groups.join(", "))
            }
        };
        let mut row = Map::new();
        row.insert("kind".into(), json!("failover"));
        row.insert("member".into(), json!(unit));
        if !state.is_empty() {
            row.insert("role".into(), json!(state));
        }
        if let Some(s) = serial {
            row.insert("serial".into(), json!(s));
        }
        // `Interface inside (192.168.1.1): Normal`, or in a context
        // `admin Interface mgmt (10.0.0.1): Normal (Monitored)`: the
        // addresses this unit holds now, which name it where no serial does.
        let mut addresses: Vec<&str> = Vec::new();
        for l in lines[at + 1..]
            .iter()
            .take_while(|l| !l.starts_with("Other host:") && !l.starts_with("Stateful"))
        {
            let Some(i) = l.find("Interface ") else {
                continue;
            };
            let rest = &l[i..];
            let Some(a) = rest
                .split_once('(')
                .and_then(|(_, r)| r.split_once(')'))
                .map(|(a, _)| a.trim())
            else {
                continue;
            };
            if !a.is_empty() && a != "0.0.0.0" && !addresses.contains(&a) {
                addresses.push(a);
            }
        }
        if !addresses.is_empty() {
            row.insert("addresses".into(), json!(addresses.join(", ")));
        }
        if this {
            if let Some(l) = &link {
                row.insert("peer_link".into(), json!(l));
            }
        }
        rows.push(Value::Object(row));
    }
    rows
}

/// `show version`, read as ntc's `cisco_asa_show_version` template reads
/// it and into the same columns (one row: `version`, `hostname`, `uptime`,
/// `hardware`, `serial` and the rest), but past a line it does not know.
/// The template stops with an error on any line it has no rule for, and
/// ASA 9.24 prints three (`Grub Platform is BIOS`, `GRUB BIOS Version`,
/// `Secure Boot is`), which left a 9.24 unit with no version, name or
/// serial. Tested on ntc's four captures against their expected parse and
/// on a 9.24 capture. On a Threat Defense image `version` is that image's
/// own release, from its model line.
pub fn version(raw: &str) -> Vec<Value> {
    use regex::Regex;
    use std::sync::LazyLock;
    static RULES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
        [
            ("version", r"^.*Software\sVersion\s(\S+)"),
            ("device_mgr_version", r"^Device.+\s(\S+)"),
            ("compile_date", r"^Compiled\s+on\s+\w+\s+(\d+-\w+-\d+)"),
            ("image", r#"^System image file.+"(\S+)""#),
            ("hostname uptime", r"^(\S+) up (.+)"),
            ("hardware", r"^Hardware:\s+(.+?),?\s*$"),
            ("model", r"^Model Id:\s+(\S+)"),
            ("flash", r"^Internal.+Flash,\s(\S+)"),
            ("interfaces", r"^\s*\d+:.\S+\s*(\S+)"),
            ("license_mode", r"^License mode:\s(.+)"),
            ("license_state", r"^.+License State:\s(.+)"),
            ("max_intf", r"^Maximum Physical.+:\s(\S+)"),
            ("max_vlans", r"^Maximum VLANs.+:\s(\d+)"),
            ("failover", r"^Failover\s+:\s(\S+)"),
            ("cluster", r"^Cluster\s+:\s(\S+)"),
            ("serial", r"^Serial Number:\s(\S+)"),
            ("last_mod", r"^.+last modified by\s(.+)"),
        ]
        .into_iter()
        .map(|(k, r)| (k, Regex::new(r).expect("a fixed pattern")))
        .collect()
    });
    const LISTS: [&str; 2] = ["interfaces", "serial"];
    let mut row = Map::new();
    for key in RULES.iter().flat_map(|(k, _)| k.split(' ')) {
        let empty = if LISTS.contains(&key) {
            json!([])
        } else {
            json!("")
        };
        row.insert(key.to_string(), empty);
    }
    let mut any = false;
    for line in raw.lines() {
        // The first rule that matches takes the line, as in the template.
        let Some((keys, caps)) = RULES
            .iter()
            .find_map(|(k, r)| r.captures(line).map(|c| (k, c)))
        else {
            continue;
        };
        any = true;
        for (i, key) in keys.split(' ').enumerate() {
            let value = caps.get(i + 1).map_or("", |m| m.as_str());
            match row.get_mut(key) {
                Some(Value::Array(list)) => list.push(json!(value)),
                Some(slot) => *slot = json!(value),
                None => {}
            }
        }
    }
    // A Threat Defense image names its own release on its model line
    // (`Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build
    // 172)`). The `Software Version` line under it, which the rules above
    // read, is the release of the ASA engine inside it: not the release
    // the device runs, and not the one its management center shows.
    static THREAT_DEFENSE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"Threat Defense\b.*\sVersion\s+(\S+)").expect("a fixed pattern")
    });
    if let Some(own) = raw
        .lines()
        .find_map(|l| THREAT_DEFENSE.captures(l))
        .and_then(|c| c.get(1))
    {
        row.insert("version".into(), json!(own.as_str()));
        any = true;
    }
    if any {
        vec![Value::Object(row)]
    } else {
        Vec::new()
    }
}

/// The words that may follow a NAT rule's addresses, each its own flag.
const FLAG_WORDS: [&str; 11] = [
    "extended",
    "flat",
    "include-reserve",
    "round-robin",
    "net-to-net",
    "dns",
    "unidirectional",
    "no-proxy-arp",
    "route-lookup",
    "inactive",
    "ipv6",
];

/// `show nat detail`: each rule as ntc's `show nat` template names its
/// parts (section, line, interfaces, real and mapped source, destination
/// and service, the flags, the description, the hit counts), and, from the
/// lines `detail` adds under it, the addresses those names stand for:
/// `Source - Origin: …, Translated: …` fills `orig_src` and `trans_src`,
/// `Destination - Origin: …` `orig_dst` and `trans_dst`, as comma lists.
/// The template stops with an error on those lines. The rule line is
/// tested against ntc's capture of `show nat` and its expected parse; the
/// detail lines are from Cisco's command reference.
pub fn nat_detail(raw: &str) -> Vec<Value> {
    const FLAGS: [&str; 11] = FLAG_WORDS;
    let mut rows: Vec<Map<String, Value>> = Vec::new();
    let mut section = String::new();
    for line in raw.lines() {
        let t = line.trim();
        if let Some(n) = t
            .strip_suffix(')')
            .and_then(|x| x.rsplit_once("(Section "))
            .map(|(_, n)| n.trim())
        {
            if t.contains("NAT Policies") {
                section = n.to_string();
                continue;
            }
        }
        if let Some(rest) = t.strip_prefix("translate_hits = ") {
            if let (Some(row), Some((a, b))) =
                (rows.last_mut(), rest.split_once(", untranslate_hits = "))
            {
                row.insert("translate_hits".into(), json!(a.trim()));
                row.insert("untranslate_hits".into(), json!(b.trim()));
            }
            continue;
        }
        for (prefix, orig, trans) in [
            ("Source - Origin:", "orig_src", "trans_src"),
            ("Destination - Origin:", "orig_dst", "trans_dst"),
        ] {
            if let (Some(rest), Some(row)) = (t.strip_prefix(prefix), rows.last_mut()) {
                let (o, tr) = rest.split_once(", Translated:").unwrap_or((rest, ""));
                row.insert(orig.into(), json!(o.trim()));
                if !tr.trim().is_empty() {
                    row.insert(trans.into(), json!(tr.trim()));
                }
            }
        }
        let tok: Vec<&str> = t.split_whitespace().collect();
        // `1 (inside) to (outside) source static A B …`
        let is_rule = tok.len() >= 7
            && tok[0].chars().all(|c| c.is_ascii_digit())
            && tok[1].starts_with('(')
            && tok[2] == "to"
            && tok[3].starts_with('(')
            && tok[4] == "source"
            && matches!(tok[5], "static" | "dynamic");
        if !is_rule {
            continue;
        }
        let mut row = Map::new();
        let put = |row: &mut Map<String, Value>, k: &str, v: String| {
            row.insert(k.into(), json!(v));
        };
        put(&mut row, "nat_section_number", section.clone());
        put(&mut row, "line_number", tok[0].into());
        put(
            &mut row,
            "source_interface",
            tok[1].trim_matches(['(', ')']).into(),
        );
        put(
            &mut row,
            "destination_interface",
            tok[3].trim_matches(['(', ')']).into(),
        );
        put(&mut row, "source_type", tok[5].into());
        // A mapped address may be two words: `interface ipv6`, `pat-pool <name>`.
        let take = |i: &mut usize| -> String {
            let first = tok.get(*i).copied().unwrap_or("");
            *i += 1;
            match (first, tok.get(*i).copied()) {
                ("interface", Some("ipv6")) | ("pat-pool", Some(_)) => {
                    let second = tok[*i];
                    *i += 1;
                    if first == "pat-pool" && second == "interface" && tok.get(*i) == Some(&"ipv6")
                    {
                        *i += 1;
                        return "pat-pool interface ipv6".into();
                    }
                    format!("{first} {second}")
                }
                _ => first.to_string(),
            }
        };
        let mut i = 6;
        put(&mut row, "source_real", tok[i].into());
        i += 1;
        let mapped = take(&mut i);
        put(&mut row, "source_mapped", mapped);
        while i < tok.len() {
            match tok[i] {
                "destination" if tok.get(i + 1) == Some(&"static") => {
                    i += 2;
                    let r = take(&mut i);
                    put(&mut row, "destination_real", r);
                    let m = tok.get(i).copied().unwrap_or("").to_string();
                    i += 1;
                    put(&mut row, "destination_mapped", m);
                }
                "service" => {
                    i += 1;
                    if matches!(tok.get(i).copied(), Some("tcp" | "udp" | "sctp")) {
                        put(&mut row, "service_protocol", tok[i].into());
                        i += 1;
                    }
                    put(
                        &mut row,
                        "service_real",
                        tok.get(i).copied().unwrap_or("").into(),
                    );
                    put(
                        &mut row,
                        "service_mapped",
                        tok.get(i + 1).copied().unwrap_or("").into(),
                    );
                    i += 2;
                }
                "description" => {
                    put(&mut row, "description", tok[i + 1..].join(" "));
                    break;
                }
                f if FLAGS.contains(&f) => {
                    put(&mut row, &f.replace('-', "_"), f.into());
                    i += 1;
                }
                _ => i += 1,
            }
        }
        rows.push(row);
    }
    rows.into_iter().map(Value::Object).collect()
}

#[cfg(test)]
mod tests {
    /// Every field ntc's own capture of `show nat` is expected to give,
    /// read by the reader as its template reads it.
    #[test]
    fn a_nat_rule_line_reads_as_ntc_s_template_reads_it() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/templates/tests/cisco_asa/show_nat");
        let raw = std::fs::read_to_string(dir.join("cisco_asa_show_nat.raw")).unwrap();
        let want: serde_yaml_ng::Value = serde_yaml_ng::from_str(
            &std::fs::read_to_string(dir.join("cisco_asa_show_nat.yml")).unwrap(),
        )
        .unwrap();
        let want = want["parsed_sample"].as_sequence().unwrap();
        let got = nat_detail(&raw);
        assert_eq!(got.len(), want.len());
        assert_eq!(
            (
                got[20]["destination_real"].as_str(),
                got[20]["destination_mapped"].as_str()
            ),
            (Some("interface ipv6"), Some("test9"))
        );
        for (g, w) in got.iter().zip(want) {
            for (k, v) in w.as_mapping().unwrap() {
                let (k, v) = (k.as_str().unwrap(), v.as_str().unwrap());
                // ntc's template reads `destination static interface ipv6 test9`
                // as real `interface`, mapped `ipv6`, and loses `test9`.
                if w["destination_real"].as_str() == Some("interface")
                    && w["destination_mapped"].as_str() == Some("ipv6")
                    && k.starts_with("destination_")
                {
                    assert_eq!(g["destination_real"], "interface ipv6");
                    continue;
                }
                let got = g.get(k).and_then(Value::as_str).unwrap_or("");
                // Where the template drops a flag the line carries
                // (`pat-pool test11 interface flat round-robin dns`), the reader keeps it.
                let line = raw
                    .lines()
                    .filter(|l| l.split_whitespace().next() == w["line_number"].as_str())
                    .any(|l| l.split_whitespace().any(|t| t == got));
                if v.is_empty() && !got.is_empty() && FLAG_WORDS.contains(&got) && line {
                    continue;
                }
                assert_eq!(
                    got,
                    v,
                    "line {} field {k}: {g:?}",
                    w["line_number"].as_str().unwrap()
                );
            }
        }
    }

    #[test]
    fn nat_detail_gives_the_addresses_behind_the_names() {
        let raw = "Manual NAT Policies (Section 1)\n1 (inside) to (outside) source static SITE-NETS SITE-NETS   destination static HQ-DC HQ-DC no-proxy-arp route-lookup\n    translate_hits = 12, untranslate_hits = 13\n    Source - Origin: 10.50.0.0/16, 10.255.50.0/24, Translated: 10.50.0.0/16, 10.255.50.0/24\n    Destination - Origin: 10.100.0.0/16, Translated: 10.100.0.0/16\n\nAuto NAT Policies (Section 2)\n2 (inside) to (outside) source dynamic USERS interface\n    translate_hits = 1, untranslate_hits = 2\n    Source - Origin: 10.50.10.0/24, Translated: 198.51.100.10/24\n";
        let rows = nat_detail(raw);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["orig_src"], "10.50.0.0/16, 10.255.50.0/24");
        assert_eq!(rows[0]["orig_dst"], "10.100.0.0/16");
        assert_eq!(rows[0]["source_real"], "SITE-NETS");
        assert_eq!(rows[1]["nat_section_number"], "2");
        assert_eq!(rows[1]["source_mapped"], "interface");
        assert_eq!(rows[1]["trans_src"], "198.51.100.10/24");
        let n = crate::tables::normalise("nat_rule", &rows[1]);
        assert_eq!(
            n.columns.get("orig_src").map(String::as_str),
            Some("10.50.10.0/24")
        );
        assert_eq!(
            n.columns.get("trans_src").map(String::as_str),
            Some("198.51.100.10/24")
        );
        assert_eq!(n.columns.get("type").map(String::as_str), Some("dynamic"));
    }

    fn ntc_capture(name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../resources/templates/tests/cisco_asa/show_failover")
                .join(name),
        )
        .unwrap()
    }

    /// A reply of the virtual ASAv 9.24(1) pair's active unit, or with
    /// `standby/` its standby's.
    fn lab(name: &str) -> String {
        let (dir, name) = match name.strip_prefix("standby/") {
            Some(n) => ("asav924_standby", n),
            None => ("asav924", name),
        };
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../corelens-discover/fixtures")
                .join(dir)
                .join(name),
        )
        .unwrap()
    }

    /// ntc's template reads these four captures as their `.yml` says; the
    /// reader reads them the same.
    #[test]
    fn show_version_reads_ntc_s_captures_as_its_template_does() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/templates/tests/cisco_asa/show_version");
        for n in 1..=4 {
            let raw = std::fs::read_to_string(dir.join(format!("cisco_asa_show_version{n}.raw")))
                .unwrap();
            let want: serde_yaml_ng::Value = serde_yaml_ng::from_str(
                &std::fs::read_to_string(dir.join(format!("cisco_asa_show_version{n}.yml")))
                    .unwrap(),
            )
            .unwrap();
            let want: Value = serde_json::to_value(&want["parsed_sample"]).expect("yaml as json");
            assert_eq!(Value::Array(version(&raw)), want, "capture {n}");
        }
    }

    /// The catalog's parser for each command a 9.24 unit's capture is of
    /// reads it: none of them stops with an error.
    #[test]
    fn the_asa_catalog_reads_every_9_24_capture() {
        let cats = corelens_catalog::load_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
        )
        .unwrap();
        let asa = cats.iter().find(|c| c.os == "cisco_asa").unwrap();
        for (cmd, file) in [
            ("show version", "show_version.txt"),
            ("show nat", "show_nat.txt"),
            ("show nat detail", "show_nat_detail.txt"),
            ("show failover", "show_failover.txt"),
            (
                "show running-config access-list",
                "show_running_config_access_list.txt",
            ),
            (
                "show running-config access-group",
                "show_running_config_access_group.txt",
            ),
            ("show nameif", "show_nameif.txt"),
        ] {
            let step = asa.commands.iter().find(|c| c.cmd == cmd).unwrap();
            let reader = step
                .parser
                .strip_prefix("reader:")
                .unwrap_or_else(|| panic!("{cmd}: {} is no Corelens reader", step.parser));
            let rows = crate::readers::read(reader, &lab(file)).unwrap();
            assert!(!rows.is_empty(), "{cmd}");
        }
    }

    #[test]
    fn show_version_of_a_9_24_unit_is_read_past_the_lines_ntc_s_template_stops_on() {
        let raw = lab("show_version.txt");
        assert!(raw.contains("Grub Platform is BIOS"));
        let rows = version(&raw);
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(r["version"], "9.24(1)");
        assert_eq!(r["hostname"], "fwa");
        assert_eq!(r["uptime"], "22 mins 11 secs");
        assert_eq!(
            r["hardware"],
            "ASAv, 4096 MB RAM, CPU Xeon E5 series 2200 MHz"
        );
        assert_eq!(r["serial"], json!(["9A0000AAA01"]));
        assert_eq!(r["failover"], "Active/Active");
        assert_eq!(r["interfaces"].as_array().map(Vec::len), Some(9));
        assert_eq!(r["image"], "boot:/asa9241-smp-k8.bin");
    }

    /// A Threat Defense image prints its own release on its model line
    /// and, under it, the release of the ASA engine inside it. The first is
    /// the release the device runs, the one its management center shows.
    /// The reply is the simulated FTD's.
    #[test]
    fn a_threat_defense_image_s_release_is_its_own_and_not_its_engine_s() {
        let raw = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../corelens-sim/networks/site-ftd-eos/ftd-1/show-version.txt"),
        )
        .unwrap();
        assert!(raw.contains("Threat Defense (77) Version 7.4.1"));
        assert!(raw.contains("Adaptive Security Appliance Software Version 9.20(2)2"));
        let rows = version(&raw);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["version"], "7.4.1");
        assert_eq!(rows[0]["hostname"], "FTD-1");
        // An ASA has no such line, and its release is its own.
        assert_eq!(
            version("Cisco Adaptive Security Appliance Software Version 9.16(4)57\nfw up 3 days\n")
                [0]["version"],
            "9.16(4)57"
        );
    }

    #[test]
    fn show_nat_of_a_9_24_unit_is_read_with_its_implicit_section() {
        // ntc's show nat template stops on `Manual NAT Policies Implicit
        // (Section 0)`, the ASA's own rules for traffic to its management
        // interface; the reader reads both commands.
        for name in ["show_nat.txt", "show_nat_detail.txt"] {
            let rows = nat_detail(&lab(name));
            assert_eq!(rows.len(), 6, "{name}: {rows:?}");
            let sections: Vec<&str> = rows
                .iter()
                .filter_map(|r| r["nat_section_number"].as_str())
                .collect();
            assert_eq!(sections, ["0", "0", "0", "1", "2", "2"], "{name}");
            assert_eq!(rows[3]["source_real"], "INSIDE-NET");
            assert_eq!(rows[3]["destination_real"], "REMOTE-NET");
            assert_eq!(rows[5]["source_type"], "dynamic");
        }
        let detail = nat_detail(&lab("show_nat_detail.txt"));
        assert_eq!(detail[4]["orig_src"], "10.10.10.50/32");
        assert_eq!(detail[4]["trans_src"], "198.51.100.50/32");
    }

    #[test]
    fn a_9_24_failover_pair_is_read_from_each_unit() {
        let active = failover(&lab("show_failover.txt"));
        assert_eq!(active.len(), 2, "{active:?}");
        assert_eq!(
            (active[0]["member"].as_str(), active[0]["role"].as_str()),
            (Some("Primary"), Some("Active"))
        );
        assert_eq!(active[0]["serial"], "9A0000AAA01");
        assert_eq!(
            active[0]["addresses"],
            "192.0.2.11, 198.51.100.1, 10.10.10.1"
        );
        assert_eq!(active[0]["peer_link"], "folink GigabitEthernet0/2 (up)");
        assert_eq!(
            (active[1]["member"].as_str(), active[1]["role"].as_str()),
            (Some("Secondary"), Some("Standby Ready"))
        );
        assert_eq!(active[1]["serial"], "9A0000AAA02");
        assert_eq!(
            active[1]["addresses"],
            "192.0.2.12, 198.51.100.2, 10.10.10.2"
        );

        // The standby names the same two units from its side.
        let standby = failover(&lab("standby/show_failover.txt"));
        assert_eq!(standby.len(), 2, "{standby:?}");
        assert_eq!(
            (standby[0]["member"].as_str(), standby[0]["role"].as_str()),
            (Some("Secondary"), Some("Standby Ready"))
        );
        assert_eq!(standby[0]["serial"], "9A0000AAA02");
        assert_eq!(standby[1]["serial"], "9A0000AAA01");
        assert_eq!(standby[1]["role"], "Active");
    }

    #[test]
    fn a_9_24_unit_s_access_lists_groups_and_names() {
        let rules = access_list(&lab("show_running_config_access_list.txt"));
        assert_eq!(rules.len(), 9, "{rules:?}");
        let web = rules
            .iter()
            .find(|r| r["service"] == "WEB-PORTS")
            .expect("the object-group rule");
        assert_eq!(web["destination"], "WEB-SERVERS");
        let off = rules
            .iter()
            .find(|r| r["enabled"] == "no")
            .expect("the inactive rule");
        assert_eq!(off["destination"], "10.10.10.51");
        assert_eq!(
            access_group(&lab("show_running_config_access_group.txt")),
            vec![
                json!({"access_list": "outside_in", "direction": "in", "interface": "outside"}),
                json!({"access_list": "inside_in", "direction": "in", "interface": "inside"}),
                json!({"access_list": "mgmt_out", "direction": "out", "interface": "management"}),
            ]
        );
        let names = nameif(&lab("show_nameif.txt"));
        assert_eq!(names.len(), 3);
        assert_eq!(names[2]["interfaces"], "Management0/0, management");
    }

    #[test]
    fn a_stand_alone_asa_is_in_no_failover_pair() {
        let raw = "Failover Off\nFailover unit Primary\nFailover LAN Interface: not Configured\nReconnect timeout 0:00:00\nMonitored Interfaces 0 of 1292 maximum\n";
        assert!(failover(raw).is_empty());
    }

    #[test]
    fn a_failover_pair_is_one_row_per_unit_from_real_captures() {
        let rows = failover(&ntc_capture("cisco_asa_show_failover.raw"));
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0]["member"], "Primary");
        assert_eq!(rows[0]["role"], "Active");
        assert_eq!(rows[0]["serial"], "JAF1610APKQ");
        assert_eq!(rows[0]["peer_link"], "failover GigabitEthernet0/4 (up)");
        assert_eq!(rows[1]["member"], "Secondary");
        assert_eq!(rows[1]["role"], "Standby Ready");
        assert_eq!(rows[1]["serial"], "JAF1610ALGM");
        assert!(rows[1].get("peer_link").is_none());

        // An ASA 7.2 prints no serials: each unit is known by the interface
        // addresses listed under it, an unset one (0.0.0.0) left out.
        let old = failover(&ntc_capture("cisco_asa_show_failover5505.raw"));
        assert!(old[0].get("serial").is_none(), "{old:?}");
        assert_eq!(
            old[0]["addresses"],
            "192.168.1.1, 192.168.2.201, 172.16.0.1, 172.23.62.138"
        );
        assert_eq!(
            old[1]["addresses"],
            "192.168.1.2, 192.168.2.211, 172.16.0.2, 172.23.62.137"
        );
        for row in failover(&ntc_capture("cisco_asa_show_failover_firepower.raw")) {
            if let Some(a) = row.get("addresses").and_then(Value::as_str) {
                assert!(!a.contains("0.0.0.0"), "{a}");
            }
        }

        let aa = failover(&ntc_capture("cisco_asa_show_failoveractiveactive.raw"));
        assert_eq!(
            aa[0]["role"], "group 1 Active, group 2 Standby Ready",
            "{aa:?}"
        );
        assert_eq!(aa[1]["role"], "group 1 Standby Ready, group 2 Active");

        for name in [
            "cisco_asa_show_failover1.raw",
            "cisco_asa_show_failover2.raw",
            "cisco_asa_show_failover5505.raw",
            "cisco_asa_show_failover_firepower.raw",
            "cisco_asa_show_failover_ips.raw",
        ] {
            let rows = failover(&ntc_capture(name));
            assert_eq!(rows.len(), 2, "{name}: {rows:?}");
            assert!(
                rows.iter().all(|r| r
                    .get("role")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty())),
                "{name}: {rows:?}"
            );
        }
    }

    use super::*;

    // Reconstructed from Cisco's ASA command reference, not captured.
    const ACL: &str = "access-list outside_in remark web servers from anywhere
access-list outside_in extended permit tcp any host 10.9.9.20 eq https
access-list outside_in extended permit tcp any object-group WEB-SERVERS object-group WEB-PORTS
access-list outside_in extended permit udp any 10.9.9.0 255.255.255.0 range 5000 5010
access-list outside_in extended permit object SVC-APP any object APP-HOST
access-list outside_in extended deny ip any4 any4 log
access-list outside_in extended permit tcp any host 10.9.9.21 eq 8080 inactive
access-list inside_in extended permit ip 10.9.9.0 255.255.255.0 any
access-list inside_in extended permit tcp any eq 1024 any eq www
access-list SPLIT standard permit 10.9.9.0 255.255.255.0
";

    #[test]
    fn each_rule_line_becomes_a_rule_with_the_asa_line_number() {
        let rows = access_list(ACL);
        assert_eq!(rows.len(), 9);
        let r = &rows[0];
        assert_eq!(
            (r["name"].as_str(), r["line"].as_str()),
            (Some("outside_in"), Some("2")),
            "a remark counts as a line"
        );
        assert_eq!(
            (
                r["action"].as_str(),
                r["source"].as_str(),
                r["destination"].as_str(),
                r["service"].as_str()
            ),
            (
                Some("permit"),
                Some("any"),
                Some("10.9.9.20"),
                Some("tcp/443")
            )
        );
        assert_eq!(
            (rows[1]["destination"].as_str(), rows[1]["service"].as_str()),
            (Some("WEB-SERVERS"), Some("WEB-PORTS"))
        );
        assert_eq!(
            (rows[2]["destination"].as_str(), rows[2]["service"].as_str()),
            (Some("10.9.9.0/24"), Some("udp/5000-5010"))
        );
        assert_eq!(
            (rows[3]["service"].as_str(), rows[3]["destination"].as_str()),
            (Some("SVC-APP"), Some("APP-HOST"))
        );
        assert_eq!(
            (rows[4]["action"].as_str(), rows[4]["service"].as_str()),
            (Some("deny"), Some("ip"))
        );
        assert_eq!(rows[5]["enabled"], "no", "an inactive line is off");
        assert_eq!(rows[6]["line"], "1", "each list is numbered on its own");
        assert_eq!(
            rows[7]["service"], "tcp/80 source eq 1024",
            "a source port is kept, not dropped"
        );
        assert_eq!(
            (rows[8]["destination"].as_str(), rows[8]["service"].as_str()),
            (Some("10.9.9.0/24"), Some("ip"))
        );
    }

    #[test]
    fn access_groups_in_out_and_global() {
        let rows = access_group("access-group outside_in in interface outside\naccess-group inside_out out interface inside\naccess-group GLOBAL-ACL global\n");
        assert_eq!(
            rows,
            vec![
                json!({"access_list": "outside_in", "direction": "in", "interface": "outside"}),
                json!({"access_list": "inside_out", "direction": "out", "interface": "inside"}),
                json!({"access_list": "GLOBAL-ACL", "direction": "global"}),
            ]
        );
    }

    #[test]
    fn nameif_joins_the_interface_to_its_name_and_level() {
        // Reconstructed from Cisco's ASA command reference, not captured.
        let raw = "Interface                Name                     Security\nGigabitEthernet0/0       outside                    0\nGigabitEthernet0/1       inside                   100\n";
        assert_eq!(
            nameif(raw),
            vec![
                json!({"name": "outside", "interfaces": "GigabitEthernet0/0, outside", "security": "0"}),
                json!({"name": "inside", "interfaces": "GigabitEthernet0/1, inside", "security": "100"}),
            ]
        );
    }

    #[test]
    fn ports_by_the_asa_names() {
        assert_eq!(port_number("https"), Some(443));
        assert_eq!(port_number("domain"), Some(53));
        assert_eq!(port_number("8443"), Some(8443));
        assert_eq!(port_number("not-a-port"), None);
    }
}
