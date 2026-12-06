//! What of a policy has no form on another vendor.
//!
//! [`not_mapped`] lists every rule, NAT rule and implicit behaviour of a
//! policy set that a translation to the target cannot carry, each with the
//! rows it was read from and the reason. A translation leaves out exactly
//! what is listed here and nothing else; nothing is carried in part, so
//! a rule is either translated whole or listed.

use serde::Serialize;

use crate::model::{
    Action, Addr, Cite, Concept, Nat, NatKind, PolicySet, Rule, RuleNat, Svc, Vendor,
};

/// The vendor a policy is translated to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Asa,
    Fortios,
    Panos,
    /// Juniper SRX (Junos security policies).
    Srx,
}

impl Target {
    /// Every target, in the order a person is offered them.
    pub const ALL: [Target; 4] = [Target::Asa, Target::Fortios, Target::Panos, Target::Srx];

    pub fn label(self) -> &'static str {
        match self {
            Target::Asa => "Cisco ASA",
            Target::Fortios => "FortiOS",
            Target::Panos => "PAN-OS",
            Target::Srx => "Juniper SRX",
        }
    }

    /// The short word a request names it by: `asa`, `fortios`, `panos`, `srx`.
    pub fn word(self) -> &'static str {
        match self {
            Target::Asa => "asa",
            Target::Fortios => "fortios",
            Target::Panos => "panos",
            Target::Srx => "srx",
        }
    }

    /// The target named by its word, in any case.
    pub fn of_word(word: &str) -> Option<Target> {
        Target::ALL
            .into_iter()
            .find(|t| t.word().eq_ignore_ascii_case(word.trim()))
    }

    /// The catalog a collection of such a firewall is read with.
    pub fn os(self) -> &'static str {
        match self {
            Target::Asa => "cisco_asa",
            Target::Fortios => "fortios",
            Target::Panos => "panos",
            Target::Srx => "juniper_junos",
        }
    }

    /// Whether the target's rules name zones rather than interfaces, so the
    /// engineer's map gives a zone for each source zone.
    pub fn by_zone(self) -> bool {
        matches!(self, Target::Panos | Target::Srx)
    }

    /// The source vendor the target is, where a policy is read from it.
    fn vendor(self) -> Option<Vendor> {
        match self {
            Target::Asa => Some(Vendor::Asa),
            Target::Fortios => Some(Vendor::Fortios),
            Target::Panos => Some(Vendor::Panos),
            Target::Srx => None,
        }
    }
}

/// One thing with no form on the target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotMapped {
    /// What it is: a rule's label, a NAT rule's, or the device's behaviour.
    pub subject: String,
    /// A short stable code: a concept's, or `unresolved`, `attribute`, `address`, `service`, `action`, `nat`, `zone`.
    pub code: String,
    pub reason: String,
    pub cites: Vec<Cite>,
}

impl NotMapped {
    pub fn new(subject: String, code: &str, reason: String, cites: Vec<Cite>) -> NotMapped {
        NotMapped {
            subject,
            code: code.to_string(),
            reason,
            cites,
        }
    }
}

fn item(subject: String, code: &str, reason: String, cites: Vec<Cite>) -> NotMapped {
    NotMapped::new(subject, code, reason, cites)
}

/// How a NAT rule is written on the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NatForm {
    /// One address published as another: a FortiOS VIP, an ASA object static
    /// NAT. `mapped_if` is where the published address arrives, `None` for
    /// any interface.
    Publish {
        name: String,
        real: String,
        mapped: String,
        real_if: Option<String>,
        mapped_if: Option<String>,
    },
}

/// Every part of `rule` with no form on `target`. Empty when the rule is
/// translated whole.
pub fn rule_gaps(set: &PolicySet, rule: &Rule, target: Target) -> Vec<NotMapped> {
    let s = || rule.label();
    let c = || vec![rule.cite.clone()];
    let mut out = Vec::new();
    for k in &rule.concepts {
        let why = match k {
            Concept::AppId { applications } => Some(match target {
                // The listing a PAN-OS rule is read from gives its applications with their ports resolved, not which port went with which application.
                Target::Panos => format!(
                    "it matches applications ({}), and the policy listing it was read from gives their ports resolved: not the services as configured (named, or each application's defaults), nor which port goes with which application, so a rule written from it could match otherwise",
                    applications.join(", ")
                ),
                Target::Srx => format!(
                    "it matches applications ({}) by what the traffic is, not by its port; an SRX policy matches Junos applications by protocol and port, and the rule's ports alone would allow other applications on them",
                    applications.join(", ")
                ),
                _ => format!("it matches applications ({}) by what the traffic is, not by its port; {} matches by port, and the rule's ports alone would allow other applications on them", applications.join(", "), target.label()),
            }),
            Concept::NotApplied { list } => Some(format!("no access-group binds the access list {list}, so it is not an access policy; what uses it (a crypto map, NAT, a capture) was not collected")),
            Concept::Outbound { list, interface } => Some(format!("{list} is bound outbound on {interface}, where it filters after the inbound list has allowed; {} has no second list on the way out", target.label())),
            Concept::FtdFromFmc => Some("the rule came from the FMC, whose intrusion, file and identity settings were not collected".to_string()),
            Concept::VipBound { vip } if target == Target::Panos => Some(format!("its destination is the virtual IP {vip}; a PAN-OS rule for translated traffic names the address before NAT and the zone after it, and this translation does not write FortiOS virtual IPs for PAN-OS")),
            Concept::VipBound { vip } if target == Target::Srx => Some(format!("its destination is the virtual IP {vip}; an SRX policy after destination NAT sees the server's real address and would also allow traffic sent to that address directly, which a FortiOS policy naming the virtual IP does not")),
            Concept::VipBound { vip } if target == Target::Asa => {
                match set.vip(vip).map(|n| nat_form(set, n, target)) {
                    Some(Ok(_)) => None,
                    Some(Err(e)) => Some(format!("its destination is the virtual IP {vip}, which is not translated: {}", e.reason)),
                    None => Some(format!("its destination is the virtual IP {vip}, which the tables do not define")),
                }
            }
            _ => None,
        };
        if let Some(why) = why {
            out.push(item(s(), k.code(), format!("Not translated: {why}."), c()));
        }
    }
    let unresolved = rule.unresolved();
    if !unresolved.is_empty() {
        out.push(item(
            s(),
            "unresolved",
            format!(
                "Not translated: it names {} that the collected tables do not define.",
                quoted(&unresolved)
            ),
            c(),
        ));
    }
    for a in rule.src.iter().chain(&rule.dst) {
        for x in &a.resolved {
            if let Addr::Other { item: what, why } = x {
                out.push(item(
                    s(),
                    "address",
                    format!(
                        "Not translated: \"{what}\" is {why}, which {} policy cannot name.",
                        target.label()
                    ),
                    c(),
                ));
            }
        }
    }
    for v in &rule.services {
        for x in &v.resolved {
            match x {
                Svc::Other { item: what, why } => out.push(item(s(), "service", format!("Not translated: the service \"{what}\" is {why}."), c())),
                Svc::Proto { proto, ports: Some(_) } if *proto != 6 && *proto != 17 => out.push(item(s(), "service", format!("Not translated: \"{}\" gives ports for protocol {proto}, and only TCP and UDP ports are translated.", v.written), c())),
                // A PAN-OS service is TCP or UDP ports; ICMP and other protocols are matched there by application.
                Svc::Proto { proto, .. } if target == Target::Panos && *proto != 6 && *proto != 17 => out.push(item(
                    s(),
                    "service",
                    format!("Not translated: \"{}\" is IP protocol {proto}, and a PAN-OS service names only TCP or UDP ports; PAN-OS matches other protocols by application, which this translation does not choose.", v.written),
                    c(),
                )),
                _ => {}
            }
        }
    }
    if let Action::Other(w) = &rule.action {
        out.push(item(
            s(),
            "action",
            format!("Not translated: the action \"{w}\" is neither allow nor deny."),
            c(),
        ));
    }
    if !rule.attributes.is_empty() {
        let list: Vec<String> = rule
            .attributes
            .iter()
            .map(|a| format!("{} {}", a.key.replace('_', "-"), a.value))
            .collect();
        out.push(item(s(), "attribute", format!("Not translated: it sets {} on {}, which this translation has no form for; without them the rule would allow more than it does.", list.join(", "), set.vendor.label()), c()));
    }
    match (&rule.nat, target) {
        (RuleNat::None, _) => {}
        (RuleNat::Interface, Target::Asa | Target::Srx) => {
            let any_dst = rule.dst.iter().all(|a| a.resolved.iter().all(|x| *x == Addr::Any));
            let any_svc = rule.services.iter().all(|v| v.resolved.iter().all(|x| *x == Svc::Any));
            if rule.from.any() || rule.to.any() || !any_dst || !any_svc {
                let (what, places) = if target == Target::Asa { ("an ASA NAT rule", "interfaces") } else { ("an SRX source NAT rule set", "zones") };
                out.push(item(s(), "nat", format!("Not translated: it translates the source to the egress interface's address, and {what} for it needs the arriving and leaving {places} named and the rule to cover every destination and service, which this one does not."), c()));
            }
        }
        (RuleNat::Interface, Target::Panos) => out.push(item(s(), "nat", "Not translated: it translates the source to the egress interface's address, and a PAN-OS NAT rule names that interface, which the zone map does not give.".into(), c())),
        (RuleNat::Pool { pool }, Target::Asa | Target::Panos | Target::Srx) => out.push(item(s(), "nat", format!("Not translated: it translates the source to the IP pool {pool}, which this translation does not carry to {}.", target.label()), c())),
        // Only FortiOS sets NAT on a policy.
        (_, Target::Fortios) => {}
    }
    out
}

/// How `nat` is written on `target`, or why it cannot be.
pub fn nat_form(set: &PolicySet, nat: &Nat, target: Target) -> Result<NatForm, NotMapped> {
    let code = nat.concepts.first().map(|c| c.code()).unwrap_or("nat");
    let no = |why: String| {
        Err(item(
            nat.label(),
            code,
            format!("Not translated: {why}."),
            nat.cites.clone(),
        ))
    };
    if Some(set.vendor) == target.vendor() {
        return no(format!(
            "NAT is translated between vendors only, and this is already {}",
            target.label()
        ));
    }
    let host = |a: &Option<crate::model::AddrRef>| -> Option<String> {
        let a = a.as_ref()?;
        if !a.unresolved.is_empty() {
            return None;
        }
        match a.resolved.as_slice() {
            [Addr::Net { net }] if crate::model::is_host(net) => {
                Some(net.split('/').next().unwrap_or(net).to_string())
            }
            _ => None,
        }
    };
    match (set.vendor, &nat.kind, target) {
        (Vendor::Asa, NatKind::Static, Target::Panos) => no("PAN-OS matches a security rule on the destination before NAT and the zone after it, so the rules that allow the published host would have to name its public address; this translation writes them with the real address, as the ASA's lists name it, and does not write the NAT".into()),
        (Vendor::Asa, NatKind::Static, Target::Fortios | Target::Srx) => match (host(&nat.orig_src), host(&nat.trans_src), &nat.real_if, &nat.mapped_if) {
            (Some(real), Some(mapped), Some(real_if), Some(mapped_if)) => {
                let name = nat.orig_src.as_ref().filter(|a| a.named).map(|a| a.written.clone()).unwrap_or_else(|| real.clone());
                Ok(NatForm::Publish { name, real, mapped, real_if: Some(real_if.clone()), mapped_if: Some(mapped_if.clone()) })
            }
            _ => no("a static NAT is translated where it publishes one host as another between two named interfaces, and this one does not".into()),
        },
        (Vendor::Asa, NatKind::Twice, _) => no(format!(
            "it translates source and destination together{}; {} has no single rule for that",
            if nat.concepts.contains(&Concept::TwiceNat { identity: true }) { " (to themselves, an exemption from other NAT)" } else { "" },
            target.label()
        )),
        (Vendor::Asa, NatKind::Dynamic | NatKind::Interface, Target::Panos | Target::Srx) => no(format!("the ASA's dynamic NAT is not translated to {}; its source NAT is to be written there by hand", target.label())),
        (Vendor::Asa, NatKind::Dynamic | NatKind::Interface, Target::Fortios) => no("FortiOS sets source NAT on a policy toward its egress interface, and the policies translated from inbound access lists name no egress interface; set NAT on the policy toward the mapped interface by hand".into()),
        (Vendor::Fortios, NatKind::Vip, Target::Asa) => {
            if nat.service.is_some() {
                return no("it forwards a port, and the port it forwards to was not collected".into());
            }
            match (host(&nat.orig_dst), host(&nat.trans_dst)) {
                (Some(mapped), Some(real)) => Ok(NatForm::Publish { name: nat.name.clone().unwrap_or_else(|| nat.id.clone()), real, mapped, real_if: None, mapped_if: nat.mapped_if.clone() }),
                _ => no("a virtual IP is translated where it publishes one host as one host, and this one does not".into()),
            }
        }
        (Vendor::Fortios, NatKind::Vip, Target::Panos) => no("a PAN-OS rule for translated traffic names the address before NAT and the zone after it, and this translation does not write FortiOS virtual IPs for PAN-OS".into()),
        (Vendor::Fortios, NatKind::Vip, Target::Srx) => no("an SRX policy after destination NAT sees the server's real address and would also allow traffic sent to that address directly, which a FortiOS policy naming the virtual IP does not, so the virtual IP and the policies naming it are not translated".into()),
        (Vendor::Fortios, NatKind::Pool, _) => no(format!("an IP pool is not carried to {}", target.label())),
        (Vendor::Panos, _, _) => no("PAN-OS NAT is matched on the zones before NAT and is not translated".into()),
        (_, k, t) => no(format!("{} NAT of this kind ({k:?}) has no translation to {}", set.vendor.label(), t.label())),
    }
}

/// Every rule, NAT rule and behaviour of `source` with no form on `target`.
pub fn not_mapped(source: &PolicySet, target: Target) -> Vec<NotMapped> {
    let mut out = Vec::new();
    for r in &source.rules {
        out.extend(rule_gaps(source, r, target));
    }
    for n in &source.nat {
        match nat_form(source, n, target) {
            Err(e) => out.push(e),
            Ok(NatForm::Publish { real, mapped, .. })
                if source.vendor == Vendor::Asa && target == Target::Fortios =>
            {
                // An ASA static NAT also sends the host out as its mapped address.
                out.push(item(n.label(), "nat", format!("Not translated in part: the virtual IP publishes {real} as {mapped} to arriving traffic; the ASA also sends {real} out as {mapped}, and that half is set on the FortiOS policy that lets it out, which this translation does not choose."), n.cites.clone()));
            }
            Ok(_) => {}
        }
    }
    for i in &source.implicit {
        let why = match (&i.concept, target) {
            (Concept::SecurityLevels { .. }, t) if t != Target::Asa => Some(format!("ASA security levels have no {} form: {} denies what no rule allows, whatever the interface. {}", t.label(), t.label(), i.detail)),
            (Concept::SameSecurity { .. }, t) if t != Target::Asa => Some(i.detail.clone()),
            (Concept::PanIntrazoneAllow, t) if t != Target::Panos => Some(format!("PAN-OS allows traffic within one zone that no rule matches; {} denies it unless a rule allows it.", target.label())),
            _ => None,
        };
        if let Some(why) = why {
            out.push(item(
                format!("{}'s implicit behaviour", source.name),
                i.concept.code(),
                why,
                i.cites.clone(),
            ));
        }
    }
    out
}

fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("\"{n}\""))
        .collect::<Vec<_>>()
        .join(", ")
}
