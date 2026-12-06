//! A policy set as Juniper SRX configuration-mode `set` lines: zones, the
//! global address book's addresses and address sets, applications and
//! application sets, security policies per zone pair, the default policy,
//! and NAT where the source's NAT has an SRX form.
//!
//! **Written from documentation**, not checked against a device: Corelens
//! has no SRX of its own and no SRX capture. The syntax is Juniper's Junos
//! OS documentation for security policies, address books, applications
//! and NAT (`set security zones security-zone <zone>`, `set security
//! address-book global address <name> <prefix>`, `… address-set <name>
//! address <name>`, `set applications application <name> protocol tcp
//! destination-port <ports>`, `set security policies from-zone <a> to-zone
//! <b> policy <name> match source-address …`, `… then permit`, `set
//! security policies default-policy deny-all`, `set security nat static
//! rule-set …`, `set security nat source rule-set … then source-nat
//! interface`). The text says so at its top.
//!
//! An SRX policy belongs to one pair of zones. A rule from or to any zone
//! is written once for each pair of the map's zones it covers, keeping the
//! source's order within each pair: the same zone on both sides included,
//! except for an ASA, which denies traffic that enters and leaves by one
//! interface. An SRX checks its policies after destination and static NAT, as
//! an ASA checks its lists, so rules name real addresses; an ASA static NAT
//! that publishes one host becomes an SRX static NAT, two-way as the ASA's
//! is. Applications (App-ID) and FortiOS virtual IPs are not translated.

use std::collections::BTreeSet;

use super::{
    any_is_v4, any_v4_assumption, gaps, header, map_side, renamed, Assumption, Book, Def, Map,
    Member, Report,
};
use crate::model::{Action, Addr, AddrRef, Concept, PolicySet, Rule, RuleNat, Svc, Vendor};
use crate::report::{nat_form, not_mapped, NatForm, NotMapped, Target};

/// FortiOS's `all`, and an `any4` or `0.0.0.0/0`, is every IPv4 address;
/// the SRX's `any` matches IPv6 as well, and `any-ipv4` is its predefined
/// IPv4-only address.
const ANY_V4: &str = "any-ipv4";

/// One static NAT publishing a host.
struct Static {
    rule: String,
    zone: String,
    real: String,
    mapped: String,
}

pub fn emit(set: &PolicySet, map: &Map) -> Report {
    let target = Target::Srx;
    let mut not = not_mapped(set, target);
    let mut assumptions: Vec<Assumption> = Vec::new();
    let mut book = Book::new(target);
    for builtin in ["any", "any-ipv4", "any-ipv6"] {
        book.taken.insert(builtin.into());
    }
    let mut any_v4 = Vec::new();
    // An ASA denies traffic that enters and leaves by one interface unless
    // `same-security-traffic permit intra-interface` is set.
    let no_uturn = set.vendor == Vendor::Asa;
    let mut uturn = Vec::new();
    let every = map.targets();

    let mut statics: Vec<Static> = Vec::new();
    let mut static_cites = Vec::new();
    let mut nat_names: BTreeSet<String> = BTreeSet::new();
    for n in &set.nat {
        let Ok(NatForm::Publish {
            name,
            real,
            mapped,
            mapped_if,
            ..
        }) = nat_form(set, n, target)
        else {
            continue;
        };
        let Some(z) = mapped_if.as_ref() else {
            continue;
        };
        let Some(zone) = map.get(z).cloned() else {
            not.push(NotMapped::new(
                n.label(),
                "zone",
                format!("Not translated: the map gives no Juniper SRX zone for {z}."),
                n.cites.clone(),
            ));
            continue;
        };
        let rule = unique(&mut nat_names, &mut book, name);
        static_cites.extend(n.cites.clone());
        statics.push(Static {
            rule,
            zone,
            real,
            mapped,
        });
    }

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

    let mut policies: Vec<String> = Vec::new();
    let mut source_nat: Vec<String> = Vec::new();
    let mut nat_cites = Vec::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut zones: Vec<String> = Vec::new();
    let mut spread = Vec::new();
    let mut logs = Vec::new();
    let mut quiet_logs = Vec::new();
    for rule in ordered {
        let mut g = gaps(set, rule, target, map);
        // The source NAT rule names prefixes; a range or a name DNS resolves has none.
        let nat_src: Vec<String> = rule
            .src
            .iter()
            .flat_map(|a| &a.resolved)
            .filter_map(|a| {
                if let Addr::Net { net } = a {
                    Some(net.clone())
                } else {
                    None
                }
            })
            .collect();
        let nat_any = rule
            .src
            .iter()
            .all(|a| a.resolved.iter().all(|x| *x == Addr::Any));
        // A rule from or to any zone is written for the map's zones; with none, it cannot be written.
        if g.is_empty() && every.is_empty() && (rule.from.any() || rule.to.any()) {
            g.push(NotMapped::new(rule.label(), "zone", "Not translated: it applies from or to any zone, an SRX policy names one zone on each side, and the map names no Juniper SRX zone to write it for.".into(), vec![rule.cite.clone()]));
        }
        if rule.nat == RuleNat::Interface
            && g.is_empty()
            && !nat_any
            && nat_src.len() != rule.src.iter().map(|a| a.resolved.len()).sum::<usize>()
        {
            g.push(NotMapped::new(rule.label(), "nat", "Not translated: its NAT translates sources an SRX source NAT rule names only by prefix, and some of them are ranges or names DNS resolves.".into(), vec![rule.cite.clone()]));
        }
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
        let froms = if from.is_empty() {
            every.clone()
        } else {
            from.clone()
        };
        let tos = if to.is_empty() {
            every.clone()
        } else {
            to.clone()
        };
        let pairs: Vec<(&String, &String)> = froms
            .iter()
            .flat_map(|f| tos.iter().map(move |t| (f, t)))
            .filter(|(f, t)| !(no_uturn && f == t))
            .collect();
        if pairs.is_empty() {
            not.push(NotMapped::new(rule.label(), "zone", format!("Not translated: under the map it matches only traffic entering and leaving by one interface, which {} denies; no policy is written for it.", set.vendor.label()), vec![rule.cite.clone()]));
            continue;
        }
        if pairs.len() < froms.len() * tos.len() {
            uturn.push(rule.cite.clone());
        }
        if from.is_empty() || to.is_empty() {
            spread.push(rule.cite.clone());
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
        let app = book
            .services(set, &rule.services, &format!("{label}-svc"))
            .unwrap_or_else(|| "any".into());
        let action = if rule.action == Action::Allow {
            "permit"
        } else {
            "deny"
        };
        let log = match (set.vendor, rule.log.as_deref()) {
            (Vendor::Asa, Some("log")) | (Vendor::Fortios, Some("all")) => {
                logs.push(rule.cite.clone());
                true
            }
            (Vendor::Fortios, Some("disable")) | (_, None) | (Vendor::Asa, _) => false,
            (_, Some(_)) => {
                quiet_logs.push(rule.cite.clone());
                false
            }
        };
        let base = rule
            .name
            .clone()
            .unwrap_or_else(|| label.replace(" line ", "-"));
        for (f, t) in pairs {
            if !zones.contains(f) {
                zones.push(f.clone());
            }
            if !zones.contains(t) {
                zones.push(t.clone());
            }
            let name = unique(&mut names, &mut book, base.clone());
            let at = format!("security policies from-zone {f} to-zone {t} policy {name}");
            let mut p = format!("set {at} match source-address {src}\nset {at} match destination-address {dst}\nset {at} match application {app}\nset {at} then {action}\n");
            if log {
                p.push_str(&format!("set {at} then log session-close\n"));
            }
            if !rule.enabled {
                p.push_str(&format!("deactivate {at}\n"));
            }
            policies.push(p);
        }
        if rule.nat == RuleNat::Interface {
            let rs = unique(&mut nat_names, &mut book, format!("{base}-nat"));
            let at = format!("security nat source rule-set {rs}");
            let mut s = String::new();
            for f in &from {
                s.push_str(&format!("set {at} from zone {f}\n"));
            }
            for t in &to {
                s.push_str(&format!("set {at} to zone {t}\n"));
            }
            let srcs = if nat_any {
                vec!["0.0.0.0/0".to_string()]
            } else {
                nat_src.clone()
            };
            for a in &srcs {
                s.push_str(&format!("set {at} rule {rs} match source-address {a}\n"));
            }
            s.push_str(&format!("set {at} rule {rs} match destination-address 0.0.0.0/0\nset {at} rule {rs} then source-nat interface\n"));
            // A disabled policy's NAT translates nothing: its rule set is
            // written deactivated, as the policy is.
            if !rule.enabled {
                s.push_str(&format!("deactivate {at}\n"));
            }
            source_nat.push(s);
            nat_cites.push(rule.cite.clone());
        }
    }

    // A set holds names only: its literal members become definitions.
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
    for s in &statics {
        if !zones.contains(&s.zone) {
            zones.push(s.zone.clone());
        }
    }
    for z in &zones {
        text.push_str(&format!("set security zones security-zone {z}\n"));
    }
    let leaves = book.order.iter().filter(|n| !book.defs[*n].is_group());
    let groups = book.order.iter().filter(|n| book.defs[*n].is_group());
    for n in leaves.chain(groups) {
        text.push_str(&definition(&book, n));
    }
    for p in &policies {
        text.push_str(p);
    }
    text.push_str("set security policies default-policy deny-all\n");
    // One static rule set per zone the published addresses arrive in.
    let mut sets: Vec<&str> = Vec::new();
    for s in &statics {
        if !sets.contains(&s.zone.as_str()) {
            sets.push(&s.zone);
        }
    }
    for z in sets {
        let rs = super::clean(target, &format!("static-from-{z}"));
        text.push_str(&format!(
            "set security nat static rule-set {rs} from zone {z}\n"
        ));
        for s in statics.iter().filter(|s| s.zone == z) {
            text.push_str(&format!(
                "set security nat static rule-set {rs} rule {} match destination-address {}/32\n",
                s.rule, s.mapped
            ));
            text.push_str(&format!(
                "set security nat static rule-set {rs} rule {} then static-nat prefix {}/32\n",
                s.rule, s.real
            ));
        }
    }
    for s in &source_nat {
        text.push_str(s);
    }

    if !zones.is_empty() {
        assumptions.push(Assumption {
            text: format!("The zones {} are declared with no interfaces; the interfaces are to be bound to them, with what each zone accepts for the device itself, by hand.", zones.join(", ")),
            cites: Vec::new(),
        });
    }
    let cites: Vec<_> = set.implicit.iter().flat_map(|i| i.cites.clone()).collect();
    assumptions.push(Assumption {
        text: format!("The default policy is set to deny-all, so what no policy allows is denied, as {} denies it. Each policy is added at the end of its zone pair's list in the source's order; on a device that already has policies, they are to be moved into place.", set.vendor.label()),
        cites,
    });
    if !spread.is_empty() {
        assumptions.push(Assumption {
            text: format!(
                "A rule from or to any zone (an ASA list bound inbound does not say where traffic leaves) is written once for each pair of the map's zones it covers, {}; an SRX policy belongs to one pair of zones.",
                if no_uturn { "except from a zone to itself" } else { "the same zone on both sides included" }
            ),
            cites: spread,
        });
    }
    if !uturn.is_empty() {
        assumptions.push(Assumption {
            text: format!("{} denies traffic that enters and leaves by one interface unless `same-security-traffic permit intra-interface` is set, which was not collected; no policy is written from a zone to itself for these rules, so the default policy denies that traffic.", set.vendor.label()),
            cites: uturn,
        });
    }
    if !any_v4.is_empty() {
        assumptions.push(any_v4_assumption(set, ANY_V4, "the SRX", any_v4));
    }
    if !logs.is_empty() {
        assumptions.push(Assumption { text: "A rule that logs its traffic is written with `then log session-close`; one that does not, with no log. The SRX logs nothing else of a policy's sessions by default.".into(), cites: logs });
    }
    if !quiet_logs.is_empty() {
        assumptions.push(Assumption { text: "These policies log only security events on FortiOS; their SRX policies have no log.".into(), cites: quiet_logs });
    }
    if !statics.is_empty() {
        let list: Vec<String> = statics
            .iter()
            .map(|s| format!("{} as {} (arriving in {})", s.real, s.mapped, s.zone))
            .collect();
        assumptions.push(Assumption {
            text: format!("Static NAT publishes {}; on an SRX it is two-way, as the ASA's is, and the policies name the real address, since an SRX checks its policies after static NAT.", list.join(", ")),
            cites: static_cites,
        });
    }
    if !source_nat.is_empty() {
        assumptions.push(Assumption {
            text: "A FortiOS policy's NAT becomes an SRX source NAT rule set from its zones to its zones, translating its sources to the leaving interface's address; it applies to that traffic whichever policy allowed it. A disabled policy's rule set is written deactivated.".into(),
            cites: nat_cites,
        });
    }
    assumptions.extend(renamed(&book));
    Report {
        text,
        not_mapped: not,
        assumptions,
    }
}

/// A name not used yet among `names`, as an SRX accepts it.
fn unique(names: &mut BTreeSet<String>, book: &mut Book, want: String) -> String {
    let base: String = super::clean(Target::Srx, &want).chars().take(63).collect();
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
    // A copy for another zone pair is numbered; only a name the SRX does
    // not accept as written is said to be changed.
    if base != want && !book.renamed.iter().any(|(w, _)| *w == want) {
        book.renamed.push((want, base));
    }
    name
}

fn definition(book: &Book, name: &str) -> String {
    let group = |n: &str| book.defs.get(n).map(Def::is_group).unwrap_or(false);
    match &book.defs[name] {
        Def::Addr(Addr::Net { net }) => {
            format!("set security address-book global address {name} {net}\n")
        }
        Def::Addr(Addr::Range { from, to }) => format!(
            "set security address-book global address {name} range-address {from} to {to}\n"
        ),
        Def::Addr(Addr::Fqdn { name: f }) => {
            format!("set security address-book global address {name} dns-name {f}\n")
        }
        Def::Addr(_) => String::new(),
        Def::AddrGroup(ms) => ms
            .iter()
            .filter_map(|m| {
                if let Member::Name(n) = m {
                    Some(n)
                } else {
                    None
                }
            })
            .map(|n| {
                format!(
                    "set security address-book global address-set {name} {} {n}\n",
                    if group(n) { "address-set" } else { "address" }
                )
            })
            .collect(),
        Def::Svc(Svc::Proto { proto, ports }) => {
            let p = match proto {
                6 => "tcp".to_string(),
                17 => "udp".to_string(),
                1 => "icmp".to_string(),
                n => n.to_string(),
            };
            let port = match (proto, ports) {
                (6 | 17, Some((a, z))) if a == z => format!(" destination-port {a}"),
                (6 | 17, Some((a, z))) => format!(" destination-port {a}-{z}"),
                (6 | 17, None) => " destination-port 0-65535".into(),
                _ => String::new(),
            };
            format!("set applications application {name} protocol {p}{port}\n")
        }
        Def::Svc(_) => String::new(),
        Def::SvcGroup(ms) => ms
            .iter()
            .filter_map(|m| {
                if let Member::Name(n) = m {
                    Some(n)
                } else {
                    None
                }
            })
            .map(|n| {
                format!(
                    "set applications application-set {name} {} {n}\n",
                    if group(n) {
                        "application-set"
                    } else {
                        "application"
                    }
                )
            })
            .collect(),
    }
}
