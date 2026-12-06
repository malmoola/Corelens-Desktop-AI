//! Junos configuration read as XML — what the operational `show` commands
//! do not carry: the SRX's address books, firewall filters as access
//! lists (and the terms that steer traffic into another routing instance,
//! filter-based forwarding), the interfaces each filter is applied to, and
//! the RADIUS and TACACS+ servers; and the filters' counters.
//!
//! **Built from Juniper's documentation of the configuration schema
//!**: `show configuration security address-book | display xml`, `show
//! configuration firewall | display xml`, `show configuration interfaces |
//! display xml`, `show configuration system radius-server | display xml`
//! (and `tacplus-server`), and of `show firewall | display xml`. The
//! catalog asks the firewall, interfaces and server configuration with
//! `| display inheritance` before `| display xml`, so what a group applies
//! is in the reply; its elements carry a `junos:group` attribute and read
//! the same. No device met yet.

use serde_json::{json, Value};

fn text_of<'a>(n: roxmltree::Node<'a, 'a>, tag: &str) -> Option<String> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == tag)
        .and_then(|c| c.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn children<'a>(
    n: roxmltree::Node<'a, 'a>,
    tag: &'a str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'a>> {
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == tag)
}

/// `show configuration security address-book | display xml`: every
/// `address` in every book — a prefix (`ip-prefix`), a name (`dns-name`),
/// a range (`range-address` from/to) or a wildcard — and every
/// `address-set` as one row per member. The book's name rides along in
/// `book`; a zone-attached book (pre-11.2 style) is read the same way.
pub fn address_book(raw: &str) -> Vec<Value> {
    let Ok(doc) = roxmltree::Document::parse(raw.trim()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for book in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "book")
    {
        let book_name = text_of(book, "name").unwrap_or_else(|| "global".into());
        for a in children(book, "address") {
            let Some(name) = text_of(a, "name") else {
                continue;
            };
            let mut row = json!({"name": name, "book": book_name});
            if let Some(p) = text_of(a, "ip-prefix") {
                match p.split_once('/') {
                    Some((n, l)) => {
                        row["network"] = json!(n);
                        row["mask"] = json!(l);
                    }
                    None => row["host"] = json!(p),
                }
            } else if let Some(d) = text_of(a, "dns-name").or_else(|| {
                a.children()
                    .find(|c| c.is_element() && c.tag_name().name() == "dns-name")
                    .and_then(|c| text_of(c, "name"))
            }) {
                row["fqdn"] = json!(d);
            } else if let Some(r) = a
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "range-address")
            {
                if let (Some(f), Some(t)) = (
                    text_of(r, "name").or_else(|| text_of(r, "from")),
                    r.children()
                        .find(|c| c.is_element() && c.tag_name().name() == "to")
                        .and_then(|c| text_of(c, "name"))
                        .or_else(|| text_of(r, "to")),
                ) {
                    row["range_start"] = json!(f);
                    row["range_end"] = json!(t);
                }
            } else if let Some(w) = a
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "wildcard-address")
            {
                if let Some(n) = text_of(w, "name") {
                    row["wildcard"] = json!(n);
                }
            }
            out.push(row);
        }
        for set in children(book, "address-set") {
            let Some(name) = text_of(set, "name") else {
                continue;
            };
            for m in set.children().filter(|c| {
                c.is_element()
                    && (c.tag_name().name() == "address" || c.tag_name().name() == "address-set")
            }) {
                if let Some(member) = text_of(m, "name") {
                    out.push(json!({"name": name, "book": book_name, "member": member}));
                }
            }
        }
    }
    out
}

/// `show configuration firewall | display xml`: the terms of every
/// `family inet` filter whose action sends the packet elsewhere — `then
/// routing-instance <x>` (filter-based forwarding) or `then next-ip`. One
/// policy-route row per such term: the filter and term as the sequence,
/// its `from` addresses, protocol and destination port, and the instance
/// or next hop it steers into. Terms that only accept, discard or count
/// are not policy routes and are left out. Which interfaces apply the
/// filter is in `show configuration interfaces`, not here.
pub fn fbf(raw: &str) -> Vec<Value> {
    let Ok(doc) = roxmltree::Document::parse(raw.trim()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for filter in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "filter" && is_definition(*n))
    {
        let Some(fname) = text_of(filter, "name") else {
            continue;
        };
        for term in children(filter, "term") {
            let Some(tname) = text_of(term, "name") else {
                continue;
            };
            let Some(then) = term
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "then")
            else {
                continue;
            };
            let instance = routing_instance_of(then);
            let next_ip = then
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "next-ip")
                .and_then(|c| {
                    text_of(c, "address").or_else(|| c.text().map(|t| t.trim().to_string()))
                });
            if instance.is_none() && next_ip.is_none() {
                continue;
            }
            let mut row = json!({"seq": format!("{fname} {tname}")});
            if let Some(from) = term
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "from")
            {
                let list = |tag: &str| -> Vec<String> {
                    children(from, tag)
                        .filter_map(|c| {
                            text_of(c, "name").or_else(|| c.text().map(|t| t.trim().to_string()))
                        })
                        .filter(|s| !s.is_empty())
                        .collect()
                };
                let src = list("source-address");
                let dst = list("destination-address");
                let any = list("address");
                if !src.is_empty() {
                    row["src"] = json!(src.join(", "));
                }
                if !dst.is_empty() {
                    row["dst"] = json!(dst.join(", "));
                } else if !any.is_empty() {
                    row["dst"] = json!(any.join(", "));
                }
                let proto = list("protocol");
                if !proto.is_empty() {
                    row["proto"] = json!(proto.join(", "));
                }
                let port = list("destination-port");
                if !port.is_empty() {
                    row["port"] = json!(port.join(", "));
                }
            }
            if let Some(i) = instance {
                row["action_vrf"] = json!(i);
            }
            if let Some(n) = next_ip {
                row["action_nh"] = json!(n.split('/').next().unwrap_or(&n));
            }
            out.push(row);
        }
    }
    out
}

fn element<'a>(n: roxmltree::Node<'a, 'a>, tag: &str) -> Option<roxmltree::Node<'a, 'a>> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == tag)
}

/// A leaf's value as Junos writes a list entry or a named argument: its
/// `name` (or `filter-name`, `routing-instance-name`) child, or its own
/// text.
fn value_of(n: roxmltree::Node) -> Option<String> {
    text_of(n, "name")
        .or_else(|| text_of(n, "filter-name"))
        .or_else(|| text_of(n, "routing-instance-name"))
        .or_else(|| {
            n.text()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
        })
}

/// The routing instance a term's `then` steers into, written as the
/// element's own text or as a container holding its name.
fn routing_instance_of(then: roxmltree::Node) -> Option<String> {
    element(then, "routing-instance").and_then(value_of)
}

/// Whether a `filter` element is a filter's definition rather than a
/// term's reference to another filter (`term t { filter OTHER; }`).
fn is_definition(filter: roxmltree::Node) -> bool {
    filter
        .parent_element()
        .is_none_or(|p| p.tag_name().name() != "term")
}

/// A filter family as the access-list facts name it.
fn family_kind(family: &str) -> String {
    match family {
        "inet" => "ipv4".into(),
        "inet6" => "ipv6".into(),
        other => other.into(),
    }
}

/// Junos port values (`ssh`, `22`, `1024-65535`) as one port test: the
/// single ports as `eq a b`, each range as `range a b`.
fn port_spec(values: &[String]) -> Option<String> {
    let (ranges, singles): (Vec<&String>, Vec<&String>) = values.iter().partition(|v| {
        v.split_once('-').is_some_and(|(a, b)| {
            a.chars().all(|c| c.is_ascii_digit())
                && b.chars().all(|c| c.is_ascii_digit())
                && !a.is_empty()
        })
    });
    let mut parts = Vec::new();
    if !singles.is_empty() {
        parts.push(format!(
            "eq {}",
            singles
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    for r in ranges {
        let (a, b) = r.split_once('-').unwrap_or((r, r));
        parts.push(format!("range {a} {b}"));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// `show configuration firewall | display xml`: every term of every
/// filter, in any family (`inet`, `inet6`, `ethernet-switching`, …, or a
/// filter written directly under `firewall`, which is `inet`), as a rule of
/// the access-list facts. The filter is the list and the term its rule,
/// with its place in the filter beside it; the `from` addresses (prefix
/// lists as `prefix-list <name>`, an excepted one as `except <a>`),
/// protocols and ports are its ends, and a match on either end (`address`,
/// `prefix-list`, `port`) is in both ends' columns as `either <match>`, so
/// no such rule reads as one on any address; `then accept` is permit, `discard`
/// and `reject` deny, a term with no terminating action accepts, as Junos
/// does; `next term` and `routing-instance` are said as they are, and a
/// term that references another filter is `filter <name>`. The
/// counter a term counts into is kept, since `show firewall` gives hits
/// by counter, not by term. Every other match condition is a modifier.
pub fn filters(raw: &str) -> Vec<Value> {
    let Ok(doc) = roxmltree::Document::parse(raw.trim()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    const SRC: &[&str] = &["source-address", "ip-source-address", "source-mac-address"];
    const DST: &[&str] = &[
        "destination-address",
        "ip-destination-address",
        "destination-mac-address",
    ];
    const SRC_LISTS: &[&str] = &["source-prefix-list", "ip-source-prefix-list"];
    const DST_LISTS: &[&str] = &["destination-prefix-list", "ip-destination-prefix-list"];
    // What matches the packet's source or its destination, either.
    const EITHER: &[&str] = &["address", "ip-address"];
    const EITHER_LISTS: &[&str] = &["prefix-list", "ip-prefix-list"];
    const PROTO: &[&str] = &[
        "protocol",
        "ip-protocol",
        "next-header",
        "payload-protocol",
        "ether-type",
    ];
    const PORTS: &[&str] = &["source-port", "destination-port", "port"];
    for filter in doc.descendants().filter(|n| {
        n.is_element()
            && n.tag_name().name() == "filter"
            && is_definition(*n)
            && n.ancestors().any(|a| a.tag_name().name() == "firewall")
    }) {
        let Some(fname) = text_of(filter, "name") else {
            continue;
        };
        let family = filter
            .parent_element()
            .filter(|p| {
                p.parent_element()
                    .is_some_and(|g| g.tag_name().name() == "family")
            })
            .map(|p| p.tag_name().name().to_string())
            .unwrap_or_else(|| "inet".into());
        for (pos, term) in children(filter, "term").enumerate() {
            let Some(tname) = text_of(term, "name") else {
                continue;
            };
            let from = element(term, "from");
            let list = |tags: &[&str]| -> Vec<String> {
                let Some(f) = from else { return Vec::new() };
                f.children()
                    .filter(|c| c.is_element() && tags.contains(&c.tag_name().name()))
                    .filter_map(|c| {
                        let v = value_of(c)?;
                        Some(if element(c, "except").is_some() {
                            format!("except {v}")
                        } else {
                            v
                        })
                    })
                    .collect()
            };
            let addresses = |addrs: &[&str], lists: &[&str]| -> Vec<String> {
                let mut all = list(addrs);
                all.extend(list(lists).into_iter().map(|p| format!("prefix-list {p}")));
                all
            };
            // An end as its own matches say, then what matches either end:
            // `10.0.0.0/8`, `either prefix-list PEERS`, `192.0.2.0/24;
            // either 10.9.0.0/16`. Neither is `any`.
            let either = addresses(EITHER, EITHER_LISTS);
            let either_port = port_spec(&list(&["port"]));
            let side = |own: Option<String>, both: Option<&String>| -> Option<String> {
                match (own, both) {
                    (Some(o), Some(b)) => Some(format!("{o}; either {b}")),
                    (Some(o), None) => Some(o),
                    (None, Some(b)) => Some(format!("either {b}")),
                    (None, None) => None,
                }
            };
            let either_addr = (!either.is_empty()).then(|| either.join(", "));
            let end = |addrs: &[&str], lists: &[&str]| -> String {
                let own = addresses(addrs, lists);
                side(
                    (!own.is_empty()).then(|| own.join(", ")),
                    either_addr.as_ref(),
                )
                .unwrap_or_else(|| "any".into())
            };
            let mut row = serde_json::Map::new();
            row.insert("acl_name".into(), json!(fname));
            row.insert("acl_type".into(), json!(family_kind(&family)));
            row.insert("seq".into(), json!(tname));
            row.insert("position".into(), json!((pos + 1).to_string()));
            row.insert("family".into(), json!(family));
            row.insert("src".into(), json!(end(SRC, SRC_LISTS)));
            row.insert("dst".into(), json!(end(DST, DST_LISTS)));
            if let Some(a) = &either_addr {
                row.insert("either_address".into(), json!(a));
            }
            let proto = list(PROTO);
            if !proto.is_empty() {
                row.insert("protocol".into(), json!(proto.join(", ")));
            }
            if let Some(p) = side(port_spec(&list(&["source-port"])), either_port.as_ref()) {
                row.insert("src_port_spec".into(), json!(p));
            }
            if let Some(p) = side(
                port_spec(&list(&["destination-port"])),
                either_port.as_ref(),
            ) {
                row.insert("dst_port_spec".into(), json!(p));
            }
            if let Some(p) = &either_port {
                row.insert("either_port".into(), json!(p));
            }
            let mut modifiers: Vec<String> = from
                .map(|f| {
                    f.children()
                        .filter(|c| c.is_element())
                        .filter(|c| {
                            let t = c.tag_name().name();
                            !SRC.contains(&t)
                                && !DST.contains(&t)
                                && !SRC_LISTS.contains(&t)
                                && !DST_LISTS.contains(&t)
                                && !EITHER.contains(&t)
                                && !EITHER_LISTS.contains(&t)
                                && !PROTO.contains(&t)
                                && !PORTS.contains(&t)
                        })
                        .map(|c| match value_of(c) {
                            Some(v) => format!("{} {v}", c.tag_name().name()),
                            None => c.tag_name().name().to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let then = element(term, "then");
            let has = |tag: &str| then.and_then(|t| element(t, tag)).is_some();
            let action = if let Some(other) = element(term, "filter").and_then(value_of) {
                // The packet is evaluated by the named filter's terms here.
                format!("filter {other}")
            } else if has("accept") {
                "permit".to_string()
            } else if has("discard") || has("reject") {
                "deny".to_string()
            } else if let Some(n) = then.and_then(|t| text_of(t, "next")) {
                format!("next {n}")
            } else if let Some(ri) = then.and_then(routing_instance_of) {
                format!("routing-instance {ri}")
            } else {
                "permit".to_string()
            };
            row.insert("action".into(), json!(action));
            if let Some(c) = then.and_then(|t| text_of(t, "count")) {
                row.insert("counter".into(), json!(c));
            }
            for flag in ["log", "syslog"] {
                if has(flag) {
                    modifiers.push(flag.to_string());
                }
            }
            if !modifiers.is_empty() {
                row.insert("modifiers".into(), json!(modifiers.join(" ")));
            }
            out.push(Value::Object(row));
        }
    }
    out
}

/// `show configuration firewall | display xml`, read once for both things
/// it holds: every term as an access-list rule (`filters`), and the terms
/// that steer traffic elsewhere as policy routes (`fbf`). Each row names
/// the table it belongs in.
pub fn firewall(raw: &str) -> Vec<Value> {
    let tagged = |rows: Vec<Value>, table: &str| -> Vec<Value> {
        rows.into_iter()
            .map(|mut r| {
                r[crate::tables::TABLE_KEY] = json!(table);
                r
            })
            .collect()
    };
    let mut out = tagged(filters(raw), "acl");
    out.extend(tagged(fbf(raw), "policy_route"));
    out
}

/// `show firewall | display xml`: each filter's counters, a row each in
/// the access-list facts typed `counter`, named `counter <name>` in the
/// filter, its packets as the hits and its bytes beside them. Junos counts
/// by the counter a term names (`then count <name>`), not by term; the
/// term's own row names its counter, and once both commands have answered
/// `tables::across_commands` makes each counter the hits of its term, so
/// a counter is a row of its own only where no term read names it.
pub fn firewall_counters(raw: &str) -> Vec<Value> {
    let Ok(doc) = roxmltree::Document::parse(raw.trim()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for fi in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "filter-information")
    {
        let Some(fname) = text_of(fi, "filter-name") else {
            continue;
        };
        for c in children(fi, "counter") {
            let Some(cname) = text_of(c, "counter-name") else {
                continue;
            };
            let mut row = json!({"acl_name": fname, "acl_type": "counter", "seq": format!("counter {cname}"), "counter": cname});
            if let Some(p) = text_of(c, "packet-count") {
                row["hits"] = json!(p);
            }
            if let Some(b) = text_of(c, "byte-count") {
                row["bytes"] = json!(b);
            }
            out.push(row);
        }
    }
    out
}

/// The ports `ge-0/0/[3-4]` or `ge-0/0/[1,5]` names, a list or range in
/// its last part; a name with none is itself. `None` for a pattern this
/// cannot list (`ge-0/*/*`).
fn member_ports(name: &str) -> Option<Vec<String>> {
    let Some(open) = name.find('[') else {
        return (!name.contains('*')).then(|| vec![name.to_string()]);
    };
    let (head, rest) = name.split_at(open);
    let inside = rest.strip_prefix('[')?.strip_suffix(']')?;
    if head.contains(['*', '[']) || !head.ends_with('/') {
        return None;
    }
    let mut out = Vec::new();
    for part in inside.split(',') {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let (a, b): (u32, u32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        if b < a || b - a > 1024 {
            return None;
        }
        out.extend((a..=b).map(|n| format!("{head}{n}")));
    }
    Some(out)
}

/// The ports from `start` to `end` when they differ only in their last
/// number (`ge-0/0/0` to `ge-0/0/47`). `None` across slots, whose ports
/// the configuration does not list.
fn member_range(start: &str, end: &str) -> Option<Vec<String>> {
    let ((h1, a), (h2, b)) = (start.rsplit_once('/')?, end.rsplit_once('/')?);
    let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
    (h1 == h2 && a <= b && b - a <= 1024).then(|| (a..=b).map(|n| format!("{h1}/{n}")).collect())
}

/// `show configuration interfaces | display inheritance | display xml`:
/// every filter applied to a logical interface, a binding each: the
/// filter, the unit (`ge-0/0/12.0`), `in` for `input` and `input-list`,
/// `out` for `output` and `output-list` (a list's filters with their place
/// in it), and the family. A filter on `lo0` guards the routing engine
/// itself. A filter applied to an `interface-range` binds each of its
/// members (`member`, with a bracketed list or range, and `member-range`),
/// with the range's name beside it; members the configuration does not list
/// one by one (a range across slots, a wildcard) are bound as the range,
/// by its name, with the members as written. Groups appear in the reply
/// only with `display inheritance`, which is why the command asks for it.
pub fn filter_bindings(raw: &str) -> Vec<Value> {
    let Ok(doc) = roxmltree::Document::parse(raw.trim()) else {
        return Vec::new();
    };
    let mut out: Vec<Value> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let places = doc.descendants().filter(|n| {
        n.is_element()
            && matches!(n.tag_name().name(), "interface" | "interface-range")
            && n.parent_element()
                .is_some_and(|p| p.tag_name().name() == "interfaces")
    });
    for iface in places {
        let Some(iname) = text_of(iface, "name") else {
            continue;
        };
        let guards = if iname == "lo0" {
            "control-plane"
        } else {
            "interface"
        };
        // The ports this applies on, and for a range what it could not list.
        let (ports, range, unlisted): (Vec<String>, Option<&str>, Vec<String>) =
            if iface.tag_name().name() == "interface-range" {
                let mut ports = Vec::new();
                let mut unlisted = Vec::new();
                for m in children(iface, "member").filter_map(value_of) {
                    match member_ports(&m) {
                        Some(p) => ports.extend(p),
                        None => unlisted.push(m),
                    }
                }
                for r in children(iface, "member-range") {
                    let (Some(start), Some(end)) = (text_of(r, "name"), text_of(r, "end-range"))
                    else {
                        continue;
                    };
                    match member_range(&start, &end) {
                        Some(p) => ports.extend(p),
                        None => unlisted.push(format!("{start} to {end}")),
                    }
                }
                (ports, Some(iname.as_str()), unlisted)
            } else {
                (vec![iname.clone()], None, Vec::new())
            };
        for unit in children(iface, "unit") {
            let unit_name = text_of(unit, "name").unwrap_or_else(|| "0".into());
            for fam in
                children(unit, "family").flat_map(|f| f.children().filter(|c| c.is_element()))
            {
                for filter in children(fam, "filter") {
                    for (tag, dir) in [
                        ("input", "in"),
                        ("output", "out"),
                        ("input-list", "in"),
                        ("output-list", "out"),
                    ] {
                        for (k, el) in children(filter, tag).enumerate() {
                            let Some(name) = value_of(el) else { continue };
                            let family = family_kind(fam.tag_name().name());
                            let row = |place: String| {
                                let mut row = json!({"access_list": name, "interface": place, "direction": dir, "family": family, "applies_to": guards});
                                if tag.ends_with("-list") {
                                    row["position"] = json!((k + 1).to_string());
                                }
                                row
                            };
                            let mut push = |mut r: Value| {
                                let key = (
                                    name.clone(),
                                    r["interface"].as_str().unwrap_or("").to_string(),
                                    dir,
                                    family.clone(),
                                );
                                if seen.insert(key) {
                                    if let Some(range) = range {
                                        r["interface_range"] = json!(range);
                                    }
                                    out.push(r);
                                }
                            };
                            for port in &ports {
                                push(row(format!("{port}.{unit_name}")));
                            }
                            if !unlisted.is_empty() {
                                let mut r = row(format!("{iname}.{unit_name}"));
                                r["members"] = json!(unlisted.join(", "));
                                push(r);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// `show configuration system radius-server | display inheritance |
/// display xml` and `… tacplus-server …`: each server the device logs its administrators in
/// through, its address, ports, routing instance, timeout and source
/// address. A shared secret is never read. Junos's configuration says
/// nothing of whether a server answers, so no row has a state.
pub fn aaa_servers(raw: &str) -> Vec<Value> {
    let Ok(doc) = roxmltree::Document::parse(raw.trim()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for el in doc.descendants().filter(|n| {
        n.is_element()
            && matches!(n.tag_name().name(), "radius-server" | "tacplus-server")
            && n.parent_element()
                .is_some_and(|p| p.tag_name().name() == "system")
    }) {
        let Some(address) = text_of(el, "name") else {
            continue;
        };
        let mut row = serde_json::Map::new();
        row.insert(
            "proto".into(),
            json!(if el.tag_name().name() == "radius-server" {
                "radius"
            } else {
                "tacacs+"
            }),
        );
        row.insert("address".into(), json!(address));
        for (tag, col) in [
            ("port", "auth_port"),
            ("accounting-port", "acct_port"),
            ("routing-instance", "vrf"),
            ("timeout", "timeout"),
            ("source-address", "source_address"),
        ] {
            if let Some(v) = text_of(el, tag) {
                row.insert(col.into(), json!(v));
            }
        }
        out.push(Value::Object(row));
    }
    out
}

/// `show network-access aaa radius-servers`: each RADIUS server of each
/// access profile (the profiles subscriber and network access
/// authenticate through, a server in several of them a row each), with
/// its ports and its state: `up`, `down` (the seconds it stays down
/// beside it) or `unreachable`, as the device holds it. The profile is
/// the server's group. Built from the command's documentation for MX
/// Series, not captured. The servers the device logs its administrators
/// in through (`system radius-server`) are not in it, and Junos documents
/// no state for them.
pub fn network_access_radius_servers(raw: &str) -> Vec<Value> {
    let mut out: Vec<serde_json::Map<String, Value>> = Vec::new();
    let mut profile: Option<String> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        let Some((key, value)) = line.trim().split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Profile" => profile = Some(value.to_string()).filter(|v| !v.is_empty()),
            "Server address" => {
                let mut row = serde_json::Map::new();
                row.insert("proto".into(), json!("radius"));
                row.insert("address".into(), json!(value));
                if let Some(p) = &profile {
                    row.insert("group".into(), json!(p));
                }
                out.push(row);
            }
            k => {
                let Some(row) = out.last_mut() else { continue };
                match k {
                    "Authentication port" => {
                        row.insert("auth_port".into(), json!(value));
                    }
                    "Accounting port" => {
                        row.insert("acct_port".into(), json!(value));
                    }
                    "Status" => {
                        let (state, rest) =
                            value.split_once(char::is_whitespace).unwrap_or((value, ""));
                        row.insert("state".into(), json!(state.to_ascii_lowercase()));
                        let secs: String = rest.chars().filter(char::is_ascii_digit).collect();
                        if !secs.is_empty() {
                            row.insert("state_seconds".into(), json!(secs));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out.into_iter().map(Value::Object).collect()
}

#[cfg(test)]
mod tests {
    //! Juniper's configuration XML shapes with invented values.
    use super::*;

    /// Reconstructed from the Junos firewall filter configuration guide
    /// (and its `| display xml` schema), not captured: an `inet` filter
    /// guarding management, an `ethernet-switching` filter on a user port,
    /// and a filter-based forwarding term in a third.
    const FIREWALL: &str = r#"<rpc-reply xmlns:junos="http://xml.juniper.net/junos/21.4R0/junos">
    <configuration junos:commit-user="sim">
        <firewall>
            <family>
                <inet>
                    <filter>
                        <name>MGMT-IN</name>
                        <term>
                            <name>allow-ssh</name>
                            <from>
                                <source-address><name>10.255.7.0/24</name></source-address>
                                <source-address><name>10.255.7.99/32</name><except/></source-address>
                                <protocol>tcp</protocol>
                                <destination-port>ssh</destination-port>
                            </from>
                            <then><count>ssh-accepted</count><accept/></then>
                        </term>
                        <term>
                            <name>allow-high</name>
                            <from>
                                <source-prefix-list><name>NMS</name></source-prefix-list>
                                <protocol>udp</protocol>
                                <destination-port>161</destination-port>
                                <destination-port>1024-65535</destination-port>
                            </from>
                            <then><accept/></then>
                        </term>
                        <term>
                            <name>deny-rest</name>
                            <then><count>mgmt-denied</count><syslog/><discard/></then>
                        </term>
                    </filter>
                    <filter>
                        <name>FBF</name>
                        <term>
                            <name>to-isp-b</name>
                            <from><source-address><name>10.1.0.0/16</name></source-address></from>
                            <then><routing-instance>ISP-B</routing-instance></then>
                        </term>
                    </filter>
                </inet>
                <ethernet-switching>
                    <filter>
                        <name>USERS-IN</name>
                        <term>
                            <name>block-mgmt</name>
                            <from><ip-destination-address><name>10.255.7.0/24</name></ip-destination-address></from>
                            <then><count>users-to-mgmt</count><discard/></then>
                        </term>
                        <term>
                            <name>allow-rest</name>
                            <then><accept/></then>
                        </term>
                    </filter>
                </ethernet-switching>
            </family>
        </firewall>
    </configuration>
    <cli><banner>{master:0}</banner></cli>
</rpc-reply>"#;

    #[test]
    fn every_term_of_every_filter_is_an_access_list_rule() {
        use crate::tables::normalise_all;
        let n = normalise_all(&["acl".to_string()], &filters(FIREWALL));
        let r = |i: usize| {
            [
                "name", "type", "seq", "action", "proto", "src", "src_port", "dst", "dst_port",
                "hits",
            ]
            .map(|c| n[i].columns.get(c).cloned().unwrap_or_default())
        };
        assert_eq!(n.len(), 6, "{n:#?}");
        assert_eq!(
            r(0),
            [
                "MGMT-IN",
                "ipv4",
                "allow-ssh",
                "permit",
                "tcp",
                "10.255.7.0/24, except 10.255.7.99/32",
                "",
                "any",
                "eq ssh",
                ""
            ]
            .map(String::from)
        );
        assert_eq!(n[0].extra.get("counter"), Some(&json!("ssh-accepted")));
        assert_eq!(n[0].extra.get("position"), Some(&json!("1")));
        assert_eq!(
            (r(1)[5].as_str(), r(1)[8].as_str()),
            ("prefix-list NMS", "eq 161, range 1024 65535")
        );
        assert_eq!((r(2)[3].as_str(), r(2)[5].as_str()), ("deny", "any"));
        assert_eq!(n[2].extra.get("modifiers"), Some(&json!("syslog")));
        assert_eq!(r(3)[3], "routing-instance ISP-B");
        assert_eq!(
            r(4),
            [
                "USERS-IN",
                "ethernet-switching",
                "block-mgmt",
                "deny",
                "",
                "any",
                "",
                "10.255.7.0/24",
                "",
                ""
            ]
            .map(String::from)
        );
        assert_eq!(r(5)[3], "permit");
    }

    /// Reconstructed from the firewall filter match conditions: `address`,
    /// `prefix-list` and `port` match either end, so each end's column says
    /// so; a term with a direction's own match as well keeps both.
    #[test]
    fn a_match_on_either_end_is_in_both_ends_columns() {
        use crate::tables::normalise_all;
        let xml = r#"<rpc-reply><configuration><firewall><family><inet>
          <filter><name>PROTECT-RE</name>
            <term><name>bgp</name><from><prefix-list><name>BGP-PEERS</name></prefix-list><protocol>tcp</protocol><port>bgp</port></from><then><accept/></then></term>
            <term><name>block</name><from><address><name>10.0.0.0/8</name></address></from><then><discard/></then></term>
            <term><name>mixed</name><from><source-address><name>192.0.2.0/24</name></source-address><address><name>10.9.0.0/16</name></address><protocol>udp</protocol><destination-port>snmp</destination-port><port>161</port></from><then><accept/></then></term>
          </filter>
        </inet></family></firewall></configuration></rpc-reply>"#;
        let n = normalise_all(&["acl".to_string()], &filters(xml));
        let r = |i: usize| {
            ["action", "proto", "src", "src_port", "dst", "dst_port"]
                .map(|c| n[i].columns.get(c).cloned().unwrap_or_default())
        };
        assert_eq!(
            r(0),
            [
                "permit",
                "tcp",
                "either prefix-list BGP-PEERS",
                "either eq bgp",
                "either prefix-list BGP-PEERS",
                "either eq bgp"
            ]
            .map(String::from)
        );
        assert_eq!(
            r(1),
            ["deny", "", "either 10.0.0.0/8", "", "either 10.0.0.0/8", ""].map(String::from)
        );
        assert_eq!(
            r(2),
            [
                "permit",
                "udp",
                "192.0.2.0/24; either 10.9.0.0/16",
                "either eq 161",
                "either 10.9.0.0/16",
                "eq snmp; either eq 161"
            ]
            .map(String::from)
        );
    }

    /// One read of the firewall configuration fills both tables, each with
    /// its own rows.
    #[test]
    fn the_firewall_configuration_gives_rules_and_policy_routes_apart() {
        use crate::tables::normalise_all;
        let n = normalise_all(
            &["acl".to_string(), "policy_route".to_string()],
            &firewall(FIREWALL),
        );
        let acl: Vec<&str> = n
            .iter()
            .filter(|n| n.table == "acl")
            .map(|n| n.columns["seq"].as_str())
            .collect();
        let pbr: Vec<&str> = n
            .iter()
            .filter(|n| n.table == "policy_route")
            .map(|n| n.columns["seq"].as_str())
            .collect();
        assert_eq!(
            acl,
            [
                "allow-ssh",
                "allow-high",
                "deny-rest",
                "to-isp-b",
                "block-mgmt",
                "allow-rest"
            ]
        );
        assert_eq!(pbr, ["FBF to-isp-b"]);
    }

    /// Reconstructed from the `show firewall` documentation's XML: a
    /// filter's counters are its hits, by counter.
    #[test]
    fn a_filter_s_counters_are_its_hits() {
        let xml = r#"<rpc-reply xmlns:junos="http://xml.juniper.net/junos/21.4R0/junos">
    <firewall-information xmlns="http://xml.juniper.net/junos/21.4R0/junos-filter">
        <filter-information>
            <filter-name>MGMT-IN</filter-name>
            <counter><counter-name>mgmt-denied</counter-name><packet-count>212</packet-count><byte-count>12720</byte-count></counter>
            <counter><counter-name>ssh-accepted</counter-name><packet-count>4801</packet-count><byte-count>392170</byte-count></counter>
        </filter-information>
        <filter-information><filter-name>__default_bpdu_filter__</filter-name></filter-information>
    </firewall-information>
</rpc-reply>"#;
        let n = crate::tables::normalise_all(&["acl".to_string()], &firewall_counters(xml));
        let got: Vec<[&str; 4]> = n
            .iter()
            .map(|n| {
                ["name", "type", "seq", "hits"]
                    .map(|c| n.columns.get(c).map(String::as_str).unwrap_or(""))
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ["MGMT-IN", "counter", "counter mgmt-denied", "212"],
                ["MGMT-IN", "counter", "counter ssh-accepted", "4801"]
            ]
        );
        assert_eq!(n[1].extra.get("bytes"), Some(&json!("392170")));
    }

    /// Reconstructed from the interfaces configuration schema: a filter by
    /// name under `family inet`, one under `ethernet-switching`, an output
    /// list, and `lo0`'s filter guarding the routing engine.
    #[test]
    fn each_filter_applied_to_a_unit_is_a_binding() {
        let xml = r#"<rpc-reply><configuration><interfaces>
            <interface><name>ge-0/0/12</name><description>user desk</description><unit><name>0</name><family><ethernet-switching><vlan><members>USERS</members></vlan><filter><input>USERS-IN</input></filter></ethernet-switching></family></unit></interface>
            <interface><name>irb</name><unit><name>99</name><family><inet><filter><input><filter-name>MGMT-IN</filter-name></input><output-list>COUNT-OUT</output-list><output-list>POLICE-OUT</output-list></filter><address><name>10.255.7.11/24</name></address></inet></family></unit></interface>
            <interface><name>lo0</name><unit><name>0</name><family><inet><filter><input><filter-name>PROTECT-RE</filter-name></input></filter></inet><inet6><filter><input><filter-name>PROTECT-RE6</filter-name></input></filter></inet6></family></unit></interface>
            <interface><name>ge-0/1/0</name><unit><name>0</name><family><ethernet-switching><interface-mode>trunk</interface-mode></ethernet-switching></family></unit></interface>
        </interfaces></configuration></rpc-reply>"#;
        let rows = filter_bindings(xml);
        let n = crate::tables::normalise_all(&["fw_binding".to_string()], &rows);
        let got: Vec<[&str; 3]> = n
            .iter()
            .map(|n| ["policy", "interface", "direction"].map(|c| n.columns[c].as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                ["USERS-IN", "ge-0/0/12.0", "in"],
                ["MGMT-IN", "irb.99", "in"],
                ["COUNT-OUT", "irb.99", "out"],
                ["POLICE-OUT", "irb.99", "out"],
                ["PROTECT-RE", "lo0.0", "in"],
                ["PROTECT-RE6", "lo0.0", "in"]
            ]
        );
        assert_eq!(
            (rows[0]["family"].as_str(), rows[3]["position"].as_str()),
            (Some("ethernet-switching"), Some("2"))
        );
        assert_eq!(
            (rows[4]["applies_to"].as_str(), rows[5]["family"].as_str()),
            (Some("control-plane"), Some("ipv6"))
        );
    }

    /// Reconstructed from the interface-range configuration schema: a
    /// filter applied to a range binds each member, those named one by one,
    /// a bracketed list and a member range alike; a range across slots,
    /// whose members the configuration does not list, binds the range by
    /// its name. A member also configured on its own is bound once.
    #[test]
    fn a_filter_applied_to_an_interface_range_binds_every_member() {
        let xml = r#"<rpc-reply xmlns:junos="http://xml.juniper.net/junos/21.4R0/junos"><configuration><interfaces>
            <interface-range><name>USERS</name>
                <member><name>ge-0/0/1</name></member>
                <member><name>ge-0/0/[3-4]</name></member>
                <member-range><name>ge-0/0/10</name><end-range>ge-0/0/12</end-range></member-range>
                <unit><name>0</name><family><ethernet-switching><filter><input>USERS-IN</input></filter></ethernet-switching></family></unit>
            </interface-range>
            <interface-range><name>STACK</name>
                <member-range><name>ge-0/0/40</name><end-range>ge-1/0/47</end-range></member-range>
                <unit><name>0</name><family><ethernet-switching><filter><output>STACK-OUT</output></filter></ethernet-switching></family></unit>
            </interface-range>
            <interface junos:group="ACCESS"><name>ge-0/0/1</name><unit><name>0</name><family><ethernet-switching><filter><input>USERS-IN</input></filter></ethernet-switching></family></unit></interface>
        </interfaces></configuration></rpc-reply>"#;
        let rows = filter_bindings(xml);
        let n = crate::tables::normalise_all(&["fw_binding".to_string()], &rows);
        let got: Vec<[&str; 3]> = n
            .iter()
            .map(|n| ["policy", "interface", "direction"].map(|c| n.columns[c].as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                ["USERS-IN", "ge-0/0/1.0", "in"],
                ["USERS-IN", "ge-0/0/3.0", "in"],
                ["USERS-IN", "ge-0/0/4.0", "in"],
                ["USERS-IN", "ge-0/0/10.0", "in"],
                ["USERS-IN", "ge-0/0/11.0", "in"],
                ["USERS-IN", "ge-0/0/12.0", "in"],
                ["STACK-OUT", "STACK.0", "out"],
            ]
        );
        assert_eq!(
            (
                rows[0]["interface_range"].as_str(),
                rows[6]["members"].as_str()
            ),
            (Some("USERS"), Some("ge-0/0/40 to ge-1/0/47"))
        );
    }

    /// Reconstructed from the system authentication configuration schema,
    /// with a secret that is obviously not one: it is never read.
    #[test]
    fn the_radius_and_tacacs_servers_are_aaa_servers() {
        let xml = r#"<rpc-reply><configuration><system>
            <radius-server><name>10.100.0.11</name><port>1812</port><accounting-port>1813</accounting-port><secret>$9$FAKE-NOT-A-SECRET</secret><source-address>10.255.7.11</source-address></radius-server>
            <tacplus-server><name>10.100.0.21</name><port>49</port><secret>$9$FAKE-NOT-A-SECRET</secret><routing-instance>mgmt_junos</routing-instance></tacplus-server>
        </system></configuration></rpc-reply>"#;
        let rows = aaa_servers(xml);
        let n = crate::tables::normalise_all(&["aaa_server".to_string()], &rows);
        let got: Vec<[&str; 4]> = n
            .iter()
            .map(|n| {
                ["proto", "address", "auth_port", "acct_port"]
                    .map(|c| n.columns.get(c).map(String::as_str).unwrap_or(""))
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ["radius", "10.100.0.11", "1812", "1813"],
                ["tacacs+", "10.100.0.21", "49", ""]
            ]
        );
        assert_eq!(rows[1]["vrf"], "mgmt_junos");
        assert!(!serde_json::to_string(&rows)
            .unwrap()
            .contains("FAKE-NOT-A-SECRET"));
    }

    /// Reconstructed from the firewall filter configuration schema, not
    /// captured: Junos writes a named argument as a container holding its
    /// name, so `then routing-instance ISP-B` may arrive as
    /// `<routing-instance><routing-instance-name>ISP-B</routing-instance-name></routing-instance>`.
    /// Either form is the same term.
    #[test]
    fn a_routing_instance_written_as_a_container_is_still_the_term_s_action() {
        use crate::tables::normalise_all;
        let xml = r#"<rpc-reply><configuration><firewall><family><inet>
          <filter><name>FBF</name>
            <term><name>to-isp-b</name><from><source-address><name>10.1.0.0/16</name></source-address></from><then>
              <routing-instance>
                <routing-instance-name>ISP-B</routing-instance-name>
              </routing-instance>
            </then></term>
          </filter>
        </inet></family></firewall></configuration></rpc-reply>"#;
        let n = normalise_all(&["acl".to_string()], &filters(xml));
        assert_eq!(
            n[0].columns.get("action").map(String::as_str),
            Some("routing-instance ISP-B"),
            "{n:#?}"
        );
        assert_eq!(
            fbf(xml),
            vec![json!({"seq": "FBF to-isp-b", "src": "10.1.0.0/16", "action_vrf": "ISP-B"})]
        );
    }

    /// Reconstructed from the nested firewall filter documentation, not
    /// captured: a term that names another filter (`term t { filter
    /// OTHER; }`) hands the packet to that filter's terms, so it is no
    /// permit of any address, and the filter it names is no filter of its
    /// own here.
    #[test]
    fn a_term_that_references_another_filter_says_so() {
        use crate::tables::normalise_all;
        let xml = r#"<rpc-reply><configuration><firewall><family><inet>
          <filter><name>ACCEPT-SSH</name><term><name>ssh</name><from><protocol>tcp</protocol><destination-port>ssh</destination-port></from><then><accept/></then></term></filter>
          <filter><name>PROTECT-RE</name>
            <term><name>1</name><filter>ACCEPT-SSH</filter></term>
            <term><name>2</name><filter><name>DISCARD-ALL</name></filter></term>
          </filter>
        </inet></family></firewall></configuration></rpc-reply>"#;
        let n = normalise_all(&["acl".to_string()], &filters(xml));
        let got: Vec<[&str; 3]> = n
            .iter()
            .map(|n| {
                ["name", "seq", "action"]
                    .map(|c| n.columns.get(c).map(String::as_str).unwrap_or(""))
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ["ACCEPT-SSH", "ssh", "permit"],
                ["PROTECT-RE", "1", "filter ACCEPT-SSH"],
                ["PROTECT-RE", "2", "filter DISCARD-ALL"]
            ]
        );
        assert!(fbf(xml).is_empty());
    }

    /// Reconstructed from the documentation of `show network-access aaa
    /// radius-servers`, not captured: one server up, one down for its
    /// revert interval, each in its profile.
    #[test]
    fn network_access_servers_carry_their_profile_and_state() {
        let raw = "
Profile: SUBSCRIBERS
    Server address: 192.0.2.188
      Authentication port: 1645
      Accounting port: 1646
      Status: UP
  Profile: DOT1X
    Server address: 192.0.2.190
      Authentication port: 1812
      Accounting port: 1813
      Status: DOWN ( 60 seconds )
";
        let rows = network_access_radius_servers(raw);
        let n = crate::tables::normalise_all(&["aaa_server".to_string()], &rows);
        let got: Vec<[&str; 5]> = n
            .iter()
            .map(|n| {
                ["proto", "address", "auth_port", "acct_port", "state"]
                    .map(|c| n.columns.get(c).map(String::as_str).unwrap_or(""))
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ["radius", "192.0.2.188", "1645", "1646", "up"],
                ["radius", "192.0.2.190", "1812", "1813", "down"]
            ]
        );
        assert_eq!(
            (
                rows[0]["group"].as_str(),
                rows[1]["group"].as_str(),
                rows[1]["state_seconds"].as_str()
            ),
            (Some("SUBSCRIBERS"), Some("DOT1X"), Some("60"))
        );
    }

    #[test]
    fn address_books_give_objects_and_set_members() {
        let xml = r#"<rpc-reply><configuration><security><address-book><book><name>global</name>
          <address><name>web-srv</name><ip-prefix>192.0.2.10/32</ip-prefix></address>
          <address><name>lan</name><ip-prefix>10.0.0.0/8</ip-prefix></address>
          <address><name>vendor</name><dns-name><name>vendor.example.test</name></dns-name></address>
          <address><name>dhcp-pool</name><range-address><name>198.51.100.10</name><to><name>198.51.100.50</name></to></range-address></address>
          <address-set><name>servers</name><address><name>web-srv</name></address><address><name>lan</name></address></address-set>
        </book></address-book></security></configuration></rpc-reply>"#;
        let rows = address_book(xml);
        assert_eq!(rows.len(), 6, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"name": "web-srv", "book": "global", "network": "192.0.2.10", "mask": "32"})
        );
        assert_eq!(
            rows[2],
            json!({"name": "vendor", "book": "global", "fqdn": "vendor.example.test"})
        );
        assert_eq!(
            rows[3],
            json!({"name": "dhcp-pool", "book": "global", "range_start": "198.51.100.10", "range_end": "198.51.100.50"})
        );
        assert_eq!(
            rows[4],
            json!({"name": "servers", "book": "global", "member": "web-srv"})
        );
        assert_eq!(rows[5]["member"], "lan");
        use crate::tables::normalise_all;
        let n = normalise_all(&["fw_object".into()], &rows);
        assert_eq!(
            (
                n[0].columns["name"].as_str(),
                n[0].columns["network"].as_str(),
                n[0].columns["mask"].as_str()
            ),
            ("web-srv", "192.0.2.10", "32")
        );
        assert_eq!(n[4].columns["member"], "web-srv");
    }

    #[test]
    fn filter_based_forwarding_terms_are_policy_routes() {
        let xml = r#"<rpc-reply><configuration><firewall><family><inet>
          <filter><name>FBF</name>
            <term><name>to-isp-b</name><from><source-address><name>10.1.0.0/16</name></source-address><destination-address><name>0.0.0.0/0</name></destination-address><protocol>tcp</protocol><destination-port>443</destination-port></from><then><routing-instance>ISP-B</routing-instance></then></term>
            <term><name>steer</name><from><source-address><name>10.2.0.0/16</name></source-address></from><then><next-ip><address>198.51.100.1/32</address></next-ip></then></term>
            <term><name>rest</name><then><accept/></then></term>
          </filter>
          <filter><name>PROTECT</name><term><name>drop</name><from><protocol>icmp</protocol></from><then><discard/></then></term></filter>
        </inet></family></firewall></configuration></rpc-reply>"#;
        let rows = fbf(xml);
        assert_eq!(
            rows,
            vec![
                json!({"seq": "FBF to-isp-b", "src": "10.1.0.0/16", "dst": "0.0.0.0/0", "proto": "tcp", "port": "443", "action_vrf": "ISP-B"}),
                json!({"seq": "FBF steer", "src": "10.2.0.0/16", "action_nh": "198.51.100.1"}),
            ]
        );
    }
}
