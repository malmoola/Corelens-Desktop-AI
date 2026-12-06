//! A policy set as PAN-OS configuration-mode `set` lines: addresses,
//! address groups, services, service groups and security rules, for one
//! virtual system.
//!
//! **Written from documentation**, not checked against a firewall: the
//! syntax is Palo Alto Networks' PAN-OS CLI reference for configuration
//! mode (`set address <name> ip-netmask <prefix>`, `set address-group
//! <name> static [ … ]`, `set service <name> protocol tcp port <ports>`,
//! `set service-group <name> members [ … ]`, `set rulebase security rules
//! <name> from … to … source … destination … application … service …
//! action …`). The text says so at its top.
//!
//! A PAN-OS rule matches zones, and the map gives a PAN-OS zone for each
//! source zone. No NAT is written: a PAN-OS rule for translated traffic
//! names the destination before NAT and the zone after it, so the source's
//! NAT is listed as not translated, and each rule is written with the
//! addresses its source rule names. PAN-OS allows traffic within one zone
//! that no rule matches; a source of another vendor denies it, so the text
//! ends in a rule that denies what no earlier rule allows. An ASA denies
//! traffic that enters and leaves by one interface, so for an ASA the text
//! opens with a rule denying traffic within each zone that stands for one
//! interface. Two source zones the map puts in one PAN-OS zone are listed
//! with their rules, which would otherwise match each other's traffic.

use std::collections::BTreeSet;

use super::{
    any_is_v4, any_v4_assumption, gaps, header, map_side, renamed, Assumption, Book, Def, Map,
    Member, Report,
};
use crate::model::{Action, Addr, AddrRef, Concept, PolicySet, Rule, Svc, Vendor};
use crate::report::{not_mapped, Target};

/// Every IPv4 address, as FortiOS's `all` and an `any4` or `0.0.0.0/0`
/// match. PAN-OS's `any` matches IPv6 as well, so it is written as an
/// address of its own.
const ANY_V4: &str = "any-ipv4";

pub fn emit(set: &PolicySet, map: &Map) -> Report {
    let target = Target::Panos;
    let mut not = not_mapped(set, target);
    let mut assumptions: Vec<Assumption> = Vec::new();
    let mut book = Book::new(target);
    for builtin in ["any", "application-default", ANY_V4] {
        book.taken.insert(builtin.into());
    }
    let mut any_v4 = Vec::new();

    // An ASA global list applies after the interface lists.
    let global = |r: &Rule| {
        r.concepts
            .iter()
            .any(|c| matches!(c, Concept::GlobalPolicy { .. }))
    };
    let ordered: Vec<&Rule> = set
        .rules
        .iter()
        .filter(|r| !global(r))
        .chain(set.rules.iter().filter(|r| global(r)))
        .collect();

    let mut rules: Vec<String> = Vec::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut zones: Vec<String> = Vec::new();
    let mut to_any = Vec::new();
    let mut logged = Vec::new();
    for rule in ordered {
        let g = gaps(set, rule, target, map);
        if !g.is_empty() {
            for x in g {
                if !not.contains(&x) {
                    not.push(x);
                }
            }
            continue;
        }
        let label = rule.label();
        let from = map_side(&rule.from, map).unwrap_or_default();
        let to = map_side(&rule.to, map).unwrap_or_default();
        for z in from.iter().chain(&to) {
            if !zones.contains(z) {
                zones.push(z.clone());
            }
        }
        if to.is_empty() && !rule.from.any() {
            to_any.push(rule.cite.clone());
        }
        let mut any = |name: Option<String>, refs: &[AddrRef]| -> String {
            match name {
                Some(n) => n,
                None if any_is_v4(set, refs) => {
                    any_v4.push(rule.cite.clone());
                    ANY_V4.to_string()
                }
                None => "any".to_string(),
            }
        };
        let src = book.addresses(set, &rule.src, &format!("{label}-src"));
        let src = any(src, &rule.src);
        let dst = book.addresses(set, &rule.dst, &format!("{label}-dst"));
        let dst = any(dst, &rule.dst);
        let service = book
            .services(set, &rule.services, &format!("{label}-svc"))
            .unwrap_or_else(|| "any".into());
        let name = unique(
            &mut names,
            &mut book,
            rule.name
                .clone()
                .unwrap_or_else(|| label.replace(" line ", "-")),
        );
        let action = if rule.action == Action::Allow {
            "allow"
        } else {
            "deny"
        };
        rules.push(format!("set rulebase security rules {name} from {} to {} source {src} destination {dst} application any service {service} action {action}\n", list(&from), list(&to)));
        if !rule.enabled {
            rules.push(format!("set rulebase security rules {name} disabled yes\n"));
        }
        if rule
            .log
            .as_deref()
            .is_some_and(|l| l != "none" && l != "disable")
        {
            logged.push(rule.cite.clone());
        }
    }

    // An ASA denies traffic that enters and leaves by one interface, whatever
    // its lists say, unless `same-security-traffic permit intra-interface`
    // is set; a PAN-OS rule `to any` matches it. Each zone that stands for
    // one interface gets a deny within itself ahead of every rule.
    let mut within = Vec::new();
    if set.vendor == Vendor::Asa {
        let mut first = Vec::new();
        for z in &map.targets() {
            if map.interfaces.values().filter(|v| *v == z).count() != 1 {
                continue;
            }
            let name = unique(&mut names, &mut book, format!("same-interface-{z}"));
            first.push(format!("set rulebase security rules {name} from {z} to {z} source any destination any application any service any action deny\n"));
            if !zones.contains(z) {
                zones.push(z.clone());
            }
            within.push(name);
        }
        first.append(&mut rules);
        rules = first;
    }

    // Traffic within one zone that no rule matches: PAN-OS allows it, every
    // other source vendor denies it.
    let mut closing = None;
    if set.vendor != Vendor::Panos {
        let name = unique(&mut names, &mut book, "deny-remaining".into());
        rules.push(format!("set rulebase security rules {name} from any to any source any destination any application any service any action deny\n"));
        closing = Some(name);
    }

    // A group holds names only: its literal members become objects.
    let order = book.order.clone();
    for name in &order {
        match book.defs.get(name).cloned() {
            Some(Def::AddrGroup(ms)) => {
                let named = ms
                    .iter()
                    .map(|m| {
                        Member::Name(match m {
                            Member::Name(n) => n.clone(),
                            Member::Lit(a) => book.lit_addr(a),
                        })
                    })
                    .collect();
                book.defs.insert(name.clone(), Def::AddrGroup(named));
            }
            Some(Def::SvcGroup(ms)) => {
                let named = ms
                    .iter()
                    .map(|m| {
                        Member::Name(match m {
                            Member::Name(n) => n.clone(),
                            Member::Lit(s) => book.lit_svc(s),
                        })
                    })
                    .collect();
                book.defs.insert(name.clone(), Def::SvcGroup(named));
            }
            _ => {}
        }
    }

    let mut text = header(set, target, "#", &not);
    if !any_v4.is_empty() {
        text.push_str(&format!("set address {ANY_V4} ip-netmask 0.0.0.0/0\n"));
    }
    let leaves = book.order.iter().filter(|n| !book.defs[*n].is_group());
    let groups = book.order.iter().filter(|n| book.defs[*n].is_group());
    for n in leaves.chain(groups) {
        text.push_str(&definition(&book, n));
    }
    for r in &rules {
        text.push_str(r);
    }

    if !zones.is_empty() {
        assumptions.push(Assumption { text: format!("The zones {} are taken to exist on the firewall with these names and their interfaces in them.", zones.join(", ")), cites: Vec::new() });
    }
    if !rules.is_empty() {
        assumptions.push(Assumption { text: "Each rule is added at the bottom of the rulebase, in the order the source evaluates its rules; on a firewall that already has rules, they are to be moved into place.".into(), cites: Vec::new() });
    }
    if let Some(name) = closing {
        let cites = set.implicit.iter().flat_map(|i| i.cites.clone()).collect();
        assumptions.push(Assumption {
            text: format!("PAN-OS allows traffic within one zone that no rule matches (intrazone-default); the last rule, {name}, denies what no earlier rule allows, between zones and within one, as {} does.", set.vendor.label()),
            cites,
        });
    }
    if !within.is_empty() {
        let cites = set.implicit.iter().flat_map(|i| i.cites.clone()).collect();
        assumptions.push(Assumption {
            text: format!("An ASA denies traffic that enters and leaves by one interface unless `same-security-traffic permit intra-interface` is set, which was not collected; the first rules, {}, deny traffic within each zone, which stands for one interface, before a rule `to any` could allow it.", within.join(", ")),
            cites,
        });
    }
    if !to_any.is_empty() {
        assumptions.push(Assumption { text: "The source rule does not say which zone traffic leaves by (an ASA list bound inbound), so its rule has `to any`.".into(), cites: to_any });
    }
    if !any_v4.is_empty() {
        assumptions.push(any_v4_assumption(
            set,
            &format!("the address {ANY_V4} (0.0.0.0/0)"),
            "PAN-OS",
            any_v4,
        ));
    }
    if !logged.is_empty() {
        assumptions.push(Assumption { text: "Logging is left at PAN-OS's default, a log at the end of each session a rule matches; the source's log settings are not carried.".into(), cites: logged });
    }
    if set.vendor == Vendor::Asa
        && set
            .nat
            .iter()
            .any(|n| matches!(n.kind, crate::model::NatKind::Static))
    {
        let cites = set
            .nat
            .iter()
            .filter(|n| matches!(n.kind, crate::model::NatKind::Static))
            .flat_map(|n| n.cites.clone())
            .collect();
        assumptions.push(Assumption {
            text: "The rules name the real addresses of hosts the ASA publishes by static NAT, as the ASA's lists do. On PAN-OS a rule for translated traffic names the public address and the zone after NAT; where the NAT is written by hand, those rules are to be rewritten with it.".into(),
            cites,
        });
    }
    assumptions.extend(renamed(&book));
    Report {
        text,
        not_mapped: not,
        assumptions,
    }
}

/// A rule name the rulebase has not used, as PAN-OS accepts it.
fn unique(names: &mut BTreeSet<String>, book: &mut Book, want: String) -> String {
    let base: String = super::clean(Target::Panos, &want)
        .chars()
        .take(63)
        .collect();
    let mut name = base.clone();
    let mut n = 2;
    while names.contains(&name) {
        let suffix = format!("-{n}");
        name = format!(
            "{}{suffix}",
            base.chars().take(63 - suffix.len()).collect::<String>()
        );
        n += 1;
    }
    names.insert(name.clone());
    if name != want {
        book.renamed.push((want, name.clone()));
    }
    name
}

/// Zones as a rule names them: `any`, one zone, or `[ a b ]`.
fn list(zones: &[String]) -> String {
    match zones {
        [] => "any".into(),
        [z] => z.clone(),
        many => format!("[ {} ]", many.join(" ")),
    }
}

fn ports(p: Option<(u16, u16)>) -> String {
    match p {
        Some((a, z)) if a == z => a.to_string(),
        Some((a, z)) => format!("{a}-{z}"),
        None => "0-65535".into(),
    }
}

fn definition(book: &Book, name: &str) -> String {
    fn names<T>(ms: &[Member<T>]) -> String {
        let n: Vec<&str> = ms
            .iter()
            .filter_map(|m| {
                if let Member::Name(n) = m {
                    Some(n.as_str())
                } else {
                    None
                }
            })
            .collect();
        format!("[ {} ]", n.join(" "))
    }
    match &book.defs[name] {
        Def::Addr(Addr::Net { net }) => format!("set address {name} ip-netmask {net}\n"),
        Def::Addr(Addr::Range { from, to }) => format!("set address {name} ip-range {from}-{to}\n"),
        Def::Addr(Addr::Fqdn { name: f }) => format!("set address {name} fqdn {f}\n"),
        Def::Addr(_) => String::new(),
        Def::AddrGroup(ms) => format!("set address-group {name} static {}\n", names(ms)),
        Def::Svc(Svc::Proto { proto, ports: p }) if *proto == 6 || *proto == 17 => format!(
            "set service {name} protocol {} port {}\n",
            if *proto == 6 { "tcp" } else { "udp" },
            ports(*p)
        ),
        Def::Svc(_) => String::new(),
        Def::SvcGroup(ms) => format!("set service-group {name} members {}\n", names(ms)),
    }
}
