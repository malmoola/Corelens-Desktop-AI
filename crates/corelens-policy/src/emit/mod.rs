//! A policy set written as another vendor's configuration, for a person to
//! review: Cisco ASA, FortiOS, PAN-OS or Juniper SRX.
//!
//! The text is never sent anywhere by Corelens: it is shown, copied or
//! exported, and says at its top that it is untested on a device. Each
//! emitter takes the engineer's map from the source's zones and interfaces
//! to the target's interfaces, and returns a [`Report`]: the text, what was
//! not translated (every item of [`crate::report::not_mapped`], and any rule
//! whose zone the map does not name), and the assumptions the text rests
//! on, each with the rows it concerns. A rule is translated whole or not
//! at all: nothing is narrowed, widened or left out without being listed.
//!
//! Only names, addresses, ports and the vendor's keywords are written: no
//! description, remark or other free text of the source reaches the text.
//!
//! The PAN-OS and SRX texts are written from the vendors' documentation of
//! their configuration-mode `set` syntax, not checked against a device's
//! parser, and each says so at its top.

pub mod asa;
pub mod fortios;
pub mod panos;
pub mod srx;

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::model::{
    literal_addr, literal_svc, Addr, AddrRef, Cite, ObjectKind, PolicySet, Rule, Side, Svc, SvcRef,
    Vendor,
};
use crate::report::{rule_gaps, NotMapped, Target};

/// The engineer's map: each source zone or interface, by the name the
/// source's rules use, to the target interface it becomes (ASA, FortiOS)
/// or the target zone (PAN-OS, SRX, whose rules name zones).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Map {
    pub interfaces: BTreeMap<String, String>,
}

impl Map {
    pub fn new(pairs: &[(&str, &str)]) -> Map {
        Map {
            interfaces: pairs
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        }
    }

    /// The target interface a source zone or interface becomes.
    pub fn get(&self, zone: &str) -> Option<&String> {
        self.interfaces.get(zone).or_else(|| {
            self.interfaces
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(zone))
                .map(|(_, v)| v)
        })
    }

    /// The target interfaces, once each, in the map's order.
    pub fn targets(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for v in self.interfaces.values() {
            if !out.contains(v) {
                out.push(v.clone());
            }
        }
        out
    }
}

/// Something the text takes as given, which a person should check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assumption {
    pub text: String,
    pub cites: Vec<Cite>,
}

/// A translation and everything that is not in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub text: String,
    pub not_mapped: Vec<NotMapped>,
    pub assumptions: Vec<Assumption>,
}

/// `set` written for `target` under `map`.
pub fn emit(set: &PolicySet, target: Target, map: &Map) -> Report {
    match target {
        Target::Asa => asa::emit(set, map),
        Target::Fortios => fortios::emit(set, map),
        Target::Panos => panos::emit(set, map),
        Target::Srx => srx::emit(set, map),
    }
}

/// What the map gives a target: interfaces, or zones.
fn place(target: Target) -> &'static str {
    if target.by_zone() {
        "zone"
    } else {
        "interface"
    }
}

/// A side's zones as target interfaces: `Ok(empty)` for any, or the zones
/// the map does not name.
fn map_side(side: &Side, map: &Map) -> Result<Vec<String>, Vec<String>> {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for z in &side.zones {
        match map.get(z) {
            Some(t) => {
                if !out.contains(t) {
                    out.push(t.clone());
                }
            }
            None => missing.push(z.clone()),
        }
    }
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(missing)
    }
}

fn is_v6(net: &str) -> bool {
    net.contains(':')
}

/// Every reason `rule` is not translated: the report's, the zones the map
/// does not name, and IPv6, which these emitters do not write.
fn gaps(set: &PolicySet, rule: &Rule, target: Target, map: &Map) -> Vec<NotMapped> {
    let mut out = rule_gaps(set, rule, target);
    for side in [&rule.from, &rule.to] {
        if let Err(missing) = map_side(side, map) {
            out.push(NotMapped::new(
                rule.label(),
                "zone",
                format!(
                    "Not translated: the map gives no {} {} for {}.",
                    target.label(),
                    place(target),
                    missing.join(", ")
                ),
                vec![rule.cite.clone()],
            ));
        }
    }
    // Two source zones in one target zone: each one's rules would match the
    // other's traffic, and one's last deny would come before the other's
    // rules.
    if target.by_zone() {
        for z in rule.from.zones.iter().chain(&rule.to.zones) {
            let Some(t) = map.get(z) else { continue };
            let others: Vec<&str> = map
                .interfaces
                .iter()
                .filter(|(k, v)| *v == t && !k.eq_ignore_ascii_case(z))
                .map(|(k, _)| k.as_str())
                .collect();
            if others.is_empty() {
                continue;
            }
            let x = NotMapped::new(rule.label(), "zone", format!("Not translated: the map puts {z} and {} in one {} zone, {t}, so this rule would match their traffic as well as {z}'s, and the order of their rules would change.", others.join(", "), target.label()), vec![rule.cite.clone()]);
            if !out.contains(&x) {
                out.push(x);
            }
        }
    }
    let v6 = rule
        .src
        .iter()
        .chain(&rule.dst)
        .flat_map(|a| &a.resolved)
        .any(|a| match a {
            Addr::Net { net } => is_v6(net),
            Addr::Range { from, .. } => is_v6(from),
            _ => false,
        });
    if v6 {
        out.push(NotMapped::new(
            rule.label(),
            "address",
            "Not translated: it names IPv6 addresses, which this translation does not write."
                .into(),
            vec![rule.cite.clone()],
        ));
    }
    out
}

/// Whether a rule side that matches every address matches every IPv4
/// address only: FortiOS's `all`, or an `any4`, a `0.0.0.0/0` or an
/// object holding it, which read as any but leave IPv6 out. Only a bare
/// `any` matches both families.
fn any_is_v4(set: &PolicySet, refs: &[AddrRef]) -> bool {
    if set.vendor == Vendor::Fortios {
        return true;
    }
    let any: Vec<&AddrRef> = refs
        .iter()
        .filter(|r| r.resolved.contains(&Addr::Any))
        .collect();
    !any.is_empty()
        && !any.iter().any(|r| {
            !r.named && matches!(r.written.trim().to_ascii_lowercase().as_str(), "any" | "*")
        })
}

/// The assumption a text's IPv4-only `any` rests on.
fn any_v4_assumption(set: &PolicySet, name: &str, target: &str, cites: Vec<Cite>) -> Assumption {
    let what = if set.vendor == Vendor::Fortios {
        "FortiOS's `all` matches".to_string()
    } else {
        "An address written as `any4` or `0.0.0.0/0`, or an object holding it, matches".to_string()
    };
    Assumption { text: format!("{what} every IPv4 address and no IPv6 one; it is written as {name}, since {target}'s `any` matches IPv6 as well."), cites }
}

/// A member of a group: another definition by name, or a literal.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Member<T> {
    Name(String),
    Lit(T),
}

/// A target definition.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Def {
    Addr(Addr),
    AddrGroup(Vec<Member<Addr>>),
    Svc(Svc),
    SvcGroup(Vec<Member<Svc>>),
}

impl Def {
    fn is_group(&self) -> bool {
        matches!(self, Def::AddrGroup(_) | Def::SvcGroup(_))
    }
}

/// The definitions a translation writes, in the order they must be written
/// (members before the groups that hold them), under names the target
/// accepts.
struct Book {
    target: Target,
    order: Vec<String>,
    defs: BTreeMap<String, Def>,
    /// Source name → target name, for objects already defined.
    by_source: BTreeMap<(bool, String), String>,
    taken: BTreeSet<String>,
    renamed: Vec<(String, String)>,
}

impl Book {
    fn new(target: Target) -> Book {
        Book {
            target,
            order: Vec::new(),
            defs: BTreeMap::new(),
            by_source: BTreeMap::new(),
            taken: BTreeSet::new(),
            renamed: Vec::new(),
        }
    }

    /// A name the target accepts, unused so far.
    fn fresh(&mut self, want: &str) -> String {
        let base = clean(self.target, want);
        let mut name = base.clone();
        let mut n = 2;
        while self.taken.contains(&name) {
            name = clean(self.target, &format!("{base}-{n}"));
            n += 1;
        }
        self.taken.insert(name.clone());
        if name != want {
            self.renamed.push((want.to_string(), name.clone()));
        }
        name
    }

    fn put(&mut self, name: &str, def: Def) {
        self.order.push(name.to_string());
        self.defs.insert(name.to_string(), def);
    }

    /// A literal as a definition of its own, named for what it is.
    fn lit_addr(&mut self, a: &Addr) -> String {
        let want = match a {
            Addr::Net { net } if crate::model::is_host(net) => {
                format!("h-{}", net.split('/').next().unwrap_or(net))
            }
            Addr::Net { net } => format!("n-{}", net.replace('/', "_")),
            Addr::Range { from, to } => format!("r-{from}_{to}"),
            Addr::Fqdn { name } => name.clone(),
            Addr::Any | Addr::Other { .. } => "all".into(),
        };
        if let Some(n) = self.by_source.get(&(false, format!("lit:{want}"))) {
            return n.clone();
        }
        let name = self.fresh(&want);
        self.by_source
            .insert((false, format!("lit:{want}")), name.clone());
        self.put(&name, Def::Addr(a.clone()));
        name
    }

    fn lit_svc(&mut self, s: &Svc) -> String {
        let want = svc_word(s);
        if let Some(n) = self.by_source.get(&(true, format!("lit:{want}"))) {
            return n.clone();
        }
        let name = self.fresh(&want);
        self.by_source
            .insert((true, format!("lit:{want}")), name.clone());
        self.put(&name, Def::Svc(s.clone()));
        name
    }

    /// A source address object, and every object it holds, defined; its
    /// target name. `None` where it stands for every address.
    fn addr_object(&mut self, set: &PolicySet, name: &str, depth: usize) -> Option<String> {
        if let Some(n) = self.by_source.get(&(false, name.to_string())) {
            return Some(n.clone());
        }
        let o = set.object(ObjectKind::Address, name);
        let mut members: Vec<Member<Addr>> = Vec::new();
        match o {
            Some(o) if o.fqdn.is_some() => members.push(Member::Lit(Addr::Fqdn {
                name: o.fqdn.clone().unwrap_or_default(),
            })),
            Some(o) => {
                for m in &o.members {
                    let m = m.trim();
                    let nested = set
                        .object(ObjectKind::Address, m)
                        .map(|x| !x.members.is_empty() || x.fqdn.is_some())
                        .unwrap_or(false);
                    if nested && depth < 8 {
                        match self.addr_object(set, m, depth + 1) {
                            Some(n) => members.push(Member::Name(n)),
                            None => members.push(Member::Lit(Addr::Any)),
                        }
                    } else if let Some(a) = literal_addr(m) {
                        members.push(Member::Lit(a));
                    }
                }
            }
            None => {}
        }
        if members.contains(&Member::Lit(Addr::Any)) {
            return None;
        }
        let def = match members.as_slice() {
            [Member::Lit(a)] => Def::Addr(a.clone()),
            _ => Def::AddrGroup(members),
        };
        let target = self.fresh(name);
        self.by_source
            .insert((false, name.to_string()), target.clone());
        self.put(&target, def);
        Some(target)
    }

    /// A source service, object or predefined name, defined; its target
    /// name. `None` where it stands for every service.
    fn svc_object(
        &mut self,
        set: &PolicySet,
        r: &SvcRef,
        name: &str,
        depth: usize,
    ) -> Option<String> {
        if let Some(n) = self.by_source.get(&(true, name.to_string())) {
            return Some(n.clone());
        }
        let mut members: Vec<Member<Svc>> = Vec::new();
        match set
            .object(ObjectKind::Service, name)
            .filter(|o| !o.members.is_empty())
        {
            Some(o) => {
                for m in &o.members {
                    let m = m.trim();
                    if set
                        .object(ObjectKind::Service, m)
                        .map(|x| !x.members.is_empty())
                        .unwrap_or(false)
                        && depth < 8
                    {
                        match self.svc_object(set, r, m, depth + 1) {
                            Some(n) => members.push(Member::Name(n)),
                            None => members.push(Member::Lit(Svc::Any)),
                        }
                    } else if let Some(s) = literal_svc(m) {
                        members.push(Member::Lit(s));
                    } else if let Some(list) =
                        corelens_path::firewall::predefined(set.vendor.kind(), m)
                    {
                        for (p, a, z) in list {
                            members.push(Member::Lit(Svc::Proto {
                                proto: *p,
                                ports: if *p == 1 { None } else { Some((*a, *z)) },
                            }));
                        }
                    }
                }
            }
            // A vendor's predefined name: what the vendor defines it as.
            None => members.extend(r.resolved.iter().cloned().map(Member::Lit)),
        }
        if members.contains(&Member::Lit(Svc::Any)) {
            return None;
        }
        let def = match members.as_slice() {
            [Member::Lit(s)] => Def::Svc(s.clone()),
            _ => Def::SvcGroup(members),
        };
        let target = self.fresh(name);
        self.by_source
            .insert((true, name.to_string()), target.clone());
        self.put(&target, def);
        Some(target)
    }

    /// One side of a rule as one name: `None` for any. Several written
    /// items become one group named for the rule.
    fn addresses(&mut self, set: &PolicySet, refs: &[AddrRef], group: &str) -> Option<String> {
        let mut names: Vec<Member<Addr>> = Vec::new();
        for r in refs {
            if r.resolved.contains(&Addr::Any) {
                return None;
            }
            // A FortiOS virtual IP is its server's real address.
            if r.named && set.vip(&r.written).is_none() {
                names.push(Member::Name(self.addr_object(set, &r.written, 0)?));
            } else {
                names.extend(r.resolved.iter().cloned().map(Member::Lit));
            }
        }
        match names.as_slice() {
            [] => None,
            [Member::Name(n)] => Some(n.clone()),
            [Member::Lit(a)] => Some(self.lit_addr(a)),
            _ => {
                let name = self.fresh(group);
                self.put(&name, Def::AddrGroup(names));
                Some(name)
            }
        }
    }

    fn services(&mut self, set: &PolicySet, refs: &[SvcRef], group: &str) -> Option<String> {
        let mut names: Vec<Member<Svc>> = Vec::new();
        for r in refs {
            if r.resolved.contains(&Svc::Any) {
                return None;
            }
            if r.named {
                names.push(Member::Name(self.svc_object(set, r, &r.written, 0)?));
            } else {
                names.extend(r.resolved.iter().cloned().map(Member::Lit));
            }
        }
        match names.as_slice() {
            [] => None,
            [Member::Name(n)] => Some(n.clone()),
            [Member::Lit(s)] => Some(self.lit_svc(s)),
            _ => {
                let name = self.fresh(group);
                self.put(&name, Def::SvcGroup(names));
                Some(name)
            }
        }
    }
}

/// A name as the target accepts it: an ASA name has no spaces and at most
/// 64 characters; a FortiOS name no quote and at most 79; a PAN-OS or SRX
/// name letters, digits, `-`, `_` and `.`, at most 63, written here
/// without spaces so that no line needs quoting.
fn clean(target: Target, name: &str) -> String {
    let (max, ok): (usize, fn(char) -> bool) = match target {
        Target::Asa => (64, |c: char| c.is_ascii_graphic() && c != '"' && c != '?'),
        Target::Fortios => (79, |c: char| !c.is_control() && c != '"' && c != '\\'),
        Target::Panos | Target::Srx => {
            (63, |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c))
        }
    };
    let mut s: String = name
        .trim()
        .chars()
        .map(|c| if ok(c) { c } else { '_' })
        .collect();
    // A PAN-OS or SRX name starts with a letter or digit, and Junos keeps
    // names starting `junos-` for its own applications.
    if target.by_zone()
        && (!s.starts_with(|c: char| c.is_ascii_alphanumeric()) || s.starts_with("junos-"))
    {
        s = format!("x{s}");
    }
    s.chars().take(max).collect()
}

/// A service literal's name: `tcp-443`, `udp-1812-1813`, `icmp`, `ip-47`.
fn svc_word(s: &Svc) -> String {
    match s {
        Svc::Proto { proto, ports } => {
            let p = proto_word(*proto);
            match ports {
                Some((a, z)) if a == z => format!("{p}-{a}"),
                Some((a, z)) => format!("{p}-{a}-{z}"),
                None => p,
            }
        }
        Svc::Any => "ALL".into(),
        Svc::Other { item, .. } => item.clone(),
    }
}

fn proto_word(p: u8) -> String {
    match p {
        6 => "tcp".into(),
        17 => "udp".into(),
        1 => "icmp".into(),
        n => format!("ip-{n}"),
    }
}

/// The renames a book made, as one assumption.
fn renamed(book: &Book) -> Option<Assumption> {
    if book.renamed.is_empty() {
        return None;
    }
    let list: Vec<String> = book
        .renamed
        .iter()
        .map(|(a, b)| format!("{a} as {b}"))
        .collect();
    Some(Assumption {
        text: format!(
            "Names the target does not accept as written are changed: {}.",
            list.join(", ")
        ),
        cites: Vec::new(),
    })
}

/// The lines that open every translation, as comments in the target's syntax.
fn header(set: &PolicySet, target: Target, comment: &str, not_mapped: &[NotMapped]) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{comment} Translated by Corelens from {} ({}) to {}, for review.\n",
        set.name,
        set.vendor.label(),
        target.label()
    ));
    out.push_str(&format!(
        "{comment} Untested on a device. Corelens has not sent it anywhere.\n"
    ));
    if target.by_zone() {
        out.push_str(&format!("{comment} Written from {} documentation of the configuration-mode set syntax; not checked against a device.\n", if target == Target::Srx { "Juniper's" } else { "Palo Alto Networks'" }));
    }
    if not_mapped.is_empty() {
        out.push_str(&format!(
            "{comment} Everything read from the source is translated below.\n"
        ));
    } else {
        out.push_str(&format!(
            "{comment} Not translated ({}; the report says why and where each was read):\n",
            not_mapped.len()
        ));
        let mut seen: Vec<String> = Vec::new();
        for n in not_mapped {
            let subject: String = n
                .subject
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let line = format!("{comment}   {subject} [{}]\n", n.code);
            if !seen.contains(&line) {
                out.push_str(&line);
                seen.push(line);
            }
        }
    }
    out
}
