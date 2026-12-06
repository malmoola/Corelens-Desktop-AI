//! A policy set as FortiOS configuration: addresses, address groups,
//! custom services, service groups, virtual IPs and firewall policies, in
//! the CLI's `config … end` blocks.

use std::collections::BTreeSet;

use super::{gaps, header, map_side, renamed, Assumption, Book, Def, Map, Member, Report};
use crate::model::{Action, Addr, Concept, PolicySet, Rule, RuleNat, Svc, Vendor};
use crate::report::{nat_form, not_mapped, NatForm, NotMapped, Target};

/// A virtual IP written for an ASA static NAT that publishes a host.
struct Vip {
    name: String,
    real: String,
    mapped: String,
    extintf: Option<String>,
    /// The source interfaces where the published address arrives, and where the host is.
    mapped_zone: String,
    real_target: Option<String>,
}

pub fn emit(set: &PolicySet, map: &Map) -> Report {
    let target = Target::Fortios;
    let mut not = not_mapped(set, target);
    let mut assumptions: Vec<Assumption> = Vec::new();
    let mut book = Book::new(target);
    for builtin in ["all", "ALL", "any"] {
        book.taken.insert(builtin.into());
    }

    let mut vips: Vec<Vip> = Vec::new();
    for n in &set.nat {
        let Ok(NatForm::Publish {
            name,
            real,
            mapped,
            real_if,
            mapped_if,
        }) = nat_form(set, n, target)
        else {
            continue;
        };
        let missing: Vec<String> = [&real_if, &mapped_if]
            .into_iter()
            .flatten()
            .filter(|z| map.get(z).is_none())
            .cloned()
            .collect();
        if !missing.is_empty() {
            not.push(NotMapped::new(
                n.label(),
                "zone",
                format!(
                    "Not translated: the map gives no FortiOS interface for {}.",
                    missing.join(", ")
                ),
                n.cites.clone(),
            ));
            continue;
        }
        let vip = book.fresh(&format!("{name}-vip"));
        vips.push(Vip {
            name: vip,
            real,
            mapped,
            extintf: mapped_if.as_ref().and_then(|z| map.get(z)).cloned(),
            mapped_zone: mapped_if.unwrap_or_default(),
            real_target: real_if.as_ref().and_then(|z| map.get(z)).cloned(),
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
    let mut policy_names: BTreeSet<String> = BTreeSet::new();
    let mut any_out = Vec::new();
    let mut logs = Vec::new();
    let mut unreached = Vec::new();
    for rule in ordered {
        let mut g = gaps(set, rule, target, map);
        if let (RuleNat::Pool { pool }, Vendor::Fortios) = (&rule.nat, set.vendor) {
            g.push(NotMapped::new(rule.label(), "nat", format!("Not translated: it translates the source to the IP pool {pool}, whose definition is not written here."), vec![rule.cite.clone()]));
        }
        if !g.is_empty() {
            for x in g {
                if !not.contains(&x) {
                    not.push(x);
                }
            }
            continue;
        }
        let src_if = map_side(&rule.from, map).unwrap_or_default();
        let mut dst_if = map_side(&rule.to, map).unwrap_or_default();
        let label = rule.label();
        let srcaddr = book
            .addresses(set, &rule.src, &format!("{label}-src"))
            .unwrap_or_else(|| "all".into());
        // The published server: a policy from where its address arrives,
        // to that one host, allows it through the VIP.
        let vip = vips.iter().find(|v| {
            (rule.from.any() || rule.from.zones.iter().any(|z| z == &v.mapped_zone))
                && rule.dst.len() == 1
                && rule.dst[0].resolved
                    == [Addr::Net {
                        net: format!("{}/32", v.real),
                    }]
        });
        let dstaddr = match vip {
            Some(v) => {
                if dst_if.is_empty() {
                    if let Some(t) = &v.real_target {
                        dst_if = vec![t.clone()];
                    }
                }
                v.name.clone()
            }
            None => {
                for v in vips.iter().filter(|v| {
                    rule.from.any() || rule.from.zones.iter().any(|z| z == &v.mapped_zone)
                }) {
                    let host: Option<std::net::IpAddr> = v.real.parse().ok();
                    let covers = rule.dst.iter().flat_map(|a| &a.resolved).any(|a| match a {
                        Addr::Any => true,
                        Addr::Net { net } => host
                            .zip(corelens_path::model::Prefix::parse(net))
                            .map(|(h, p)| p.contains(h))
                            .unwrap_or(false),
                        _ => false,
                    });
                    if covers && rule.action == Action::Allow {
                        unreached.push((
                            rule.cite.clone(),
                            label.clone(),
                            v.name.clone(),
                            v.real.clone(),
                        ));
                    }
                }
                book.addresses(set, &rule.dst, &format!("{label}-dst"))
                    .unwrap_or_else(|| "all".into())
            }
        };
        let service = book
            .services(set, &rule.services, &format!("{label}-svc"))
            .unwrap_or_else(|| "ALL".into());
        if dst_if.is_empty() {
            any_out.push(rule.cite.clone());
        }
        let want = rule
            .name
            .clone()
            .unwrap_or_else(|| label.replace(" line ", "-"));
        let mut name: String = super::clean(target, &want).chars().take(35).collect();
        let mut n = 2;
        while policy_names.contains(&name) {
            let suffix = format!("-{n}");
            name = format!(
                "{}{suffix}",
                super::clean(target, &want)
                    .chars()
                    .take(35 - suffix.len())
                    .collect::<String>()
            );
            n += 1;
        }
        policy_names.insert(name.clone());
        if name != want {
            book.renamed.push((want, name.clone()));
        }
        let q = |v: &[String]| {
            if v.is_empty() {
                "\"any\"".to_string()
            } else {
                v.iter()
                    .map(|x| format!("\"{x}\""))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        };
        let mut p = String::new();
        p.push_str(&format!("    edit {}\n", policies.len() + 1));
        p.push_str(&format!("        set name \"{name}\"\n"));
        p.push_str(&format!("        set srcintf {}\n", q(&src_if)));
        p.push_str(&format!("        set dstintf {}\n", q(&dst_if)));
        p.push_str(&format!(
            "        set action {}\n",
            if rule.action == Action::Allow {
                "accept"
            } else {
                "deny"
            }
        ));
        p.push_str(&format!("        set srcaddr \"{srcaddr}\"\n"));
        p.push_str(&format!("        set dstaddr \"{dstaddr}\"\n"));
        p.push_str("        set schedule \"always\"\n");
        p.push_str(&format!("        set service \"{service}\"\n"));
        let log = match (set.vendor, rule.log.as_deref()) {
            (Vendor::Asa, Some("log")) => Some("all"),
            (Vendor::Asa, _) => Some("disable"),
            (Vendor::Fortios, Some(l)) => Some(l),
            _ => None,
        };
        if let Some(l) = log {
            p.push_str(&format!("        set logtraffic {l}\n"));
            if set.vendor == Vendor::Asa {
                logs.push(rule.cite.clone());
            }
        }
        if rule.nat == RuleNat::Interface {
            p.push_str("        set nat enable\n");
        }
        if !rule.enabled {
            p.push_str("        set status disable\n");
        }
        p.push_str("    next\n");
        policies.push(p);
    }

    // An ASA denies traffic that enters and leaves by one interface, whatever
    // its lists say, unless `same-security-traffic permit intra-interface`
    // is set; a policy to `dstintf any` matches it. Each interface that
    // stands for one of the ASA's gets a deny to itself ahead of every
    // policy, and the policies are numbered again in order.
    let mut within = Vec::new();
    if set.vendor == Vendor::Asa && !policies.is_empty() {
        let mut first = Vec::new();
        for i in map.targets() {
            if map.interfaces.values().filter(|v| **v == i).count() != 1 {
                continue;
            }
            let want = format!("same-interface-{i}");
            let mut name: String = super::clean(target, &want).chars().take(35).collect();
            let mut n = 2;
            while policy_names.contains(&name) {
                let suffix = format!("-{n}");
                name = format!(
                    "{}{suffix}",
                    super::clean(target, &want)
                        .chars()
                        .take(35 - suffix.len())
                        .collect::<String>()
                );
                n += 1;
            }
            policy_names.insert(name.clone());
            first.push(format!("    edit 0\n        set name \"{name}\"\n        set srcintf \"{i}\"\n        set dstintf \"{i}\"\n        set action deny\n        set srcaddr \"all\"\n        set dstaddr \"all\"\n        set schedule \"always\"\n        set service \"ALL\"\n    next\n"));
            within.push(name);
        }
        first.append(&mut policies);
        policies = first
            .into_iter()
            .enumerate()
            .map(|(n, p)| {
                let rest = p.split_once('\n').map(|(_, r)| r).unwrap_or_default();
                format!("    edit {}\n{rest}", n + 1)
            })
            .collect();
    }

    // Literal members of groups become addresses and services of their own.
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
    let block = |title: &str, body: Vec<String>| -> String {
        if body.is_empty() {
            String::new()
        } else {
            format!("config {title}\n{}end\n", body.concat())
        }
    };
    let entries = |want: fn(&Def) -> bool, render: &dyn Fn(&str, &Def) -> String| -> Vec<String> {
        book.order
            .iter()
            .filter(|n| book.defs.get(*n).map(want).unwrap_or(false))
            .map(|n| render(n, &book.defs[n]))
            .collect()
    };
    text.push_str(&block(
        "firewall address",
        entries(|d| matches!(d, Def::Addr(_)), &|n, d| {
            format!("    edit \"{n}\"\n{}    next\n", address(d))
        }),
    ));
    text.push_str(&block(
        "firewall addrgrp",
        entries(|d| matches!(d, Def::AddrGroup(_)), &|n, d| {
            format!(
                "    edit \"{n}\"\n        set member {}\n    next\n",
                members(d)
            )
        }),
    ));
    text.push_str(&block(
        "firewall service custom",
        entries(|d| matches!(d, Def::Svc(_)), &|n, d| {
            format!("    edit \"{n}\"\n{}    next\n", service(d))
        }),
    ));
    text.push_str(&block(
        "firewall service group",
        entries(|d| matches!(d, Def::SvcGroup(_)), &|n, d| {
            format!(
                "    edit \"{n}\"\n        set member {}\n    next\n",
                members(d)
            )
        }),
    ));
    text.push_str(&block(
        "firewall vip",
        vips.iter()
            .map(|v| {
                let ext = v.extintf.as_ref().map(|i| format!("        set extintf \"{i}\"\n")).unwrap_or_default();
                format!("    edit \"{}\"\n        set extip {}\n        set mappedip \"{}\"\n{ext}    next\n", v.name, v.mapped, v.real)
            })
            .collect(),
    ));
    text.push_str(&block("firewall policy", policies.clone()));

    if !policies.is_empty() {
        assumptions.push(Assumption { text: "The policies are numbered from 1 in the order the source evaluates its rules; on a FortiGate that already has policies, they are to be renumbered or moved into place.".into(), cites: Vec::new() });
    }
    if !within.is_empty() {
        let cites = set.implicit.iter().flat_map(|i| i.cites.clone()).collect();
        assumptions.push(Assumption {
            text: format!("An ASA denies traffic that enters and leaves by one interface unless `same-security-traffic permit intra-interface` is set, which was not collected; the first policies, {}, deny traffic from each interface to itself, before a policy to any interface could allow it.", within.join(", ")),
            cites,
        });
    }
    if !any_out.is_empty() {
        assumptions.push(Assumption {
            text: "The source rule does not say which interface traffic leaves by (an ASA list bound inbound, or a rule from any zone), so its policy has `dstintf any`, which matches every interface.".into(),
            cites: any_out,
        });
    }
    if !logs.is_empty() {
        assumptions.push(Assumption { text: "An ASA line with `log` logs all its traffic (`logtraffic all`), one without logs none (`logtraffic disable`); the ASA still logs denied connections to syslog by default.".into(), cites: logs });
    }
    if set.vendor == Vendor::Asa && !policies.is_empty() {
        let cites = set.bindings.iter().map(|b| b.cite.clone()).collect();
        assumptions.push(Assumption { text: "Each ASA list ends in an implicit deny; FortiOS's policy 0 denies the same traffic, what no policy allows.".into(), cites });
    }
    if let Some(i) = set
        .implicit
        .iter()
        .find(|i| i.concept == Concept::PanInterzoneDeny)
    {
        assumptions.push(Assumption { text: "PAN-OS denies traffic between zones that no rule allows; FortiOS's policy 0 denies the same traffic.".into(), cites: i.cites.clone() });
    }
    for v in &vips {
        let cites = set.nat.iter().filter(|n| matches!(nat_form(set, n, target), Ok(NatForm::Publish { ref real, .. }) if *real == v.real)).flat_map(|n| n.cites.clone()).collect();
        assumptions.push(Assumption { text: format!("{} publishes {} as {}; the policy that allowed arriving traffic to {} names the virtual IP, since FortiOS matches translated traffic only on a policy naming it.", v.name, v.real, v.mapped, v.real), cites });
    }
    for (cite, label, vip, real) in unreached {
        assumptions.push(Assumption { text: format!("{label} allows traffic to {real} among other addresses, and on FortiOS it no longer reaches that server through {vip}: only a policy naming the virtual IP does."), cites: vec![cite] });
    }
    assumptions.extend(renamed(&book));
    Report {
        text,
        not_mapped: not,
        assumptions,
    }
}

fn address(d: &Def) -> String {
    match d {
        Def::Addr(Addr::Net { net }) => {
            let (a, m) = crate::model::dotted(net).unwrap_or_default();
            format!("        set subnet {a} {m}\n")
        }
        Def::Addr(Addr::Range { from, to }) => format!(
            "        set type iprange\n        set start-ip {from}\n        set end-ip {to}\n"
        ),
        Def::Addr(Addr::Fqdn { name }) => {
            format!("        set type fqdn\n        set fqdn \"{name}\"\n")
        }
        _ => String::new(),
    }
}

fn service(d: &Def) -> String {
    match d {
        Def::Svc(Svc::Proto { proto: 6, ports }) => {
            format!("        set tcp-portrange {}\n", range(*ports))
        }
        Def::Svc(Svc::Proto { proto: 17, ports }) => {
            format!("        set udp-portrange {}\n", range(*ports))
        }
        Def::Svc(Svc::Proto { proto: 1, .. }) => "        set protocol ICMP\n".into(),
        Def::Svc(Svc::Proto { proto, .. }) => {
            format!("        set protocol IP\n        set protocol-number {proto}\n")
        }
        _ => String::new(),
    }
}

fn range(ports: Option<(u16, u16)>) -> String {
    match ports {
        Some((a, z)) if a == z => a.to_string(),
        Some((a, z)) => format!("{a}-{z}"),
        None => "1-65535".into(),
    }
}

fn members(d: &Def) -> String {
    let names: Vec<String> = match d {
        Def::AddrGroup(ms) => ms
            .iter()
            .filter_map(|m| {
                if let Member::Name(n) = m {
                    Some(format!("\"{n}\""))
                } else {
                    None
                }
            })
            .collect(),
        Def::SvcGroup(ms) => ms
            .iter()
            .filter_map(|m| {
                if let Member::Name(n) = m {
                    Some(format!("\"{n}\""))
                } else {
                    None
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    names.join(" ")
}
