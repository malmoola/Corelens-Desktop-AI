//! Whether a translation does what its source does, in Corelens's model.
//!
//! The translated text is read back the way a collection reads a
//! firewall's replies: an ASA's access lists through the ASA access-list
//! reader and its objects through the catalog's templates, FortiOS blocks
//! through the FortiOS CLI reader, PAN-OS objects through the PAN-OS
//! configuration reader. A PAN-OS rulebase's `set` lines and an SRX's
//! `set` lines are read by no catalog command (a collection reads a
//! PAN-OS's rules from its policy listing, and an SRX's from XML), so they
//! are read here into the rows those commands give, from the vendors'
//! documented syntax. Both the source's rows and the text's are then asked
//! the same questions through the path model's firewall verdicts, one per
//! flow class.
//!
//! Flow classes come from both rule sets' boundaries: each pair of the
//! map's zones (one to another), each stretch of addresses and of ports
//! that no rule of either side splits, and one protocol no rule names. A
//! class stands for every flow in it, since no rule tells those flows
//! apart. Classes are taken rule by rule in turn, every rule's first before
//! any rule's second, up to [`CAP`]; the result says when the cap was
//! reached and which rules had classes left.
//!
//! NAT is compared on the policy sets only: an ASA's NAT is read from the
//! running device's own output (`show nat`), not from configuration text,
//! so the text's NAT cannot be read back the way its access lists are.
//!
//! The source's rules that never decide anything, because earlier rules
//! match every flow they would (shadowed, or redundant where those rules
//! do the same), are listed with the rules that match first.
//!
//! Every result is equivalence in Corelens's model and nothing more: the
//! text has not met a device.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::net::Ipv4Addr;

use corelens_catalog::Catalog;
use corelens_collect::run::RunOptions;
use corelens_path::firewall::{self, Flow, FwVerdict, Verdict};
use corelens_path::model::{Box_, Prefix};
use corelens_topology::ifname::key;
use corelens_topology::{DeviceIn, Row};
use serde::Serialize;
use serde_json::Value;

use crate::emit::{Map, Report};
use crate::model::{
    Action, Addr, AddrRef, Cite, Concept, NatKind, PolicySet, Rule, Side, Svc, SvcRef, Vendor,
};
use crate::report::{nat_form, NatForm, Target};

/// The most flow classes one comparison asks about.
pub const CAP: usize = 400;

/// What every result says of itself.
pub const STATEMENT: &str = "Equivalent in Corelens's model, not proven on a device.";

/// The most class checks the search for shadowed rules makes; past it a
/// rule is said not to have been checked rather than guessed about.
const SHADOW_BUDGET: usize = 2_000_000;

/// How the text is read back: the target's catalog, and the options a
/// collection reads replies with (the template engine among them).
pub struct Reading<'a> {
    pub catalog: &'a Catalog,
    pub options: &'a RunOptions,
}

/// One flow class, named by the flow that stands for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowClass {
    /// The source's zones (or interfaces), as its rules name them.
    pub from: String,
    pub to: String,
    pub src: String,
    pub dst: String,
    pub protocol: u8,
    pub port: Option<u16>,
}

impl FlowClass {
    /// `tcp/8443 from 10.60.20.0 (trust) to 172.20.60.10 (dmz)`.
    pub fn text(&self) -> String {
        let svc = match (self.protocol, self.port) {
            (6, Some(p)) => format!("tcp/{p}"),
            (17, Some(p)) => format!("udp/{p}"),
            (1, _) => "icmp".into(),
            (p, _) => format!("protocol {p}"),
        };
        format!(
            "{svc} from {} ({}) to {} ({})",
            self.src, self.from, self.dst, self.to
        )
    }
}

/// What one side decided for a class.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub verdict: Verdict,
    /// The rule that decided, as the side names it, or its default.
    pub rule: Option<String>,
    pub reason: String,
}

impl Decision {
    fn of(v: FwVerdict) -> Decision {
        Decision {
            verdict: v.verdict,
            rule: v.policy,
            reason: v.reason,
        }
    }
}

/// A class the source and the text decide differently.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    pub flow: FlowClass,
    pub source: Decision,
    pub target: Decision,
    /// The source rule whose flows these are: the first that matches the
    /// class, or `None` where none does and the vendor's default decides.
    pub source_rule: Option<String>,
    /// That rule's row, or the rows that show the default.
    pub cites: Vec<Cite>,
}

/// The differences of one source rule, or of the source's default.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleDifferences {
    /// The rule's label, or `None` for the vendor's default.
    pub rule: Option<String>,
    pub flows: Vec<FlowClass>,
    pub cites: Vec<Cite>,
}

/// A class one side could not decide, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unjudged {
    pub flow: FlowClass,
    pub source: Decision,
    pub target: Decision,
}

/// A source rule that never decides.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shadow {
    pub rule: String,
    /// `shadowed`: earlier rules match all its flows and some of them do
    /// otherwise; `redundant`: they match all its flows and do the same.
    pub kind: String,
    /// The earlier rules that match its flows first.
    pub by: Vec<String>,
    pub reason: String,
    /// The rule's row, then those of the rules before it.
    pub cites: Vec<Cite>,
}

/// One source NAT rule, compared on the policy sets.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NatCheck {
    pub subject: String,
    /// `carried`: in the text, and read back where the target's NAT can
    /// be; `model_only`: in the text, compared in the model only;
    /// `not_carried`: listed as not translated; `differs`: written, and
    /// read back otherwise.
    pub outcome: String,
    pub detail: String,
    pub cites: Vec<Cite>,
}

/// A translation compared with its source.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Equivalence {
    /// Always [`STATEMENT`].
    pub statement: String,
    /// The source device's name and vendor, and the target.
    pub source: String,
    pub source_vendor: String,
    pub target: Target,
    pub cap: usize,
    /// Flow classes compared, and whether the cap stopped the comparison
    /// with classes left.
    pub compared: usize,
    pub capped: bool,
    /// Rules with classes not compared because of the cap.
    pub not_all_compared: Vec<String>,
    /// Rules no class was built for, and why: a name the tables do not
    /// define, an IPv6 or FQDN address, a service with no protocol.
    pub not_sampled: Vec<String>,
    pub equal: usize,
    pub differences: Vec<Difference>,
    pub by_rule: Vec<RuleDifferences>,
    pub undetermined: usize,
    /// The first undetermined classes, with each side's reason.
    pub unjudged: Vec<Unjudged>,
    pub shadowed: Vec<Shadow>,
    pub nat: Vec<NatCheck>,
    /// Lines of the text no reader takes, said rather than passed over.
    pub unread: Vec<String>,
    /// What the comparison does not cover; always all of it.
    pub limits: Vec<String>,
}

// ------------------------------------------------------------ reading back

/// The text as the rows a collection of a firewall answering with it
/// would store, and the lines no reader takes.
pub fn read_back(text: &str, target: Target, reading: &Reading) -> (DeviceIn, Vec<String>) {
    let (parts, mut unread, mut extra_rows) = match target {
        Target::Asa => with_none(asa_parts(text)),
        Target::Fortios => with_none(fortios_parts(text)),
        Target::Panos => panos_parts(text),
        Target::Srx => srx_rows(text),
    };
    let mut stored: Vec<((String, String, i64), corelens_collect::tables::Normalised)> = Vec::new();
    for (seq, (cmd, raw)) in parts.into_iter().enumerate() {
        let seq = seq as i64 + 1;
        if cmd == FORTI_SERVICES {
            match forti_services(&raw, seq) {
                Ok(rows) => {
                    extra_rows.extend(rows.into_iter().map(|r| ("fw_object".to_string(), r)))
                }
                Err(e) => unread.push(format!("{cmd}: {e}")),
            }
            continue;
        }
        let Some(c) = reading.catalog.commands.iter().find(|c| c.cmd == cmd) else {
            unread.push(format!(
                "{cmd}: no command of the {} catalog reads it",
                reading.catalog.os
            ));
            continue;
        };
        let mut step = corelens_collect::reply::step_of(c);
        step.parser = c.ssh_parser().to_string();
        let got =
            corelens_collect::reply::rows_from_reply(&step, &raw, reading.catalog, reading.options);
        if got.outcome.status != "ok" {
            unread.push(format!(
                "{cmd}: {}",
                got.outcome.error.clone().unwrap_or(got.outcome.status)
            ));
            continue;
        }
        stored.extend(
            got.rows
                .into_iter()
                .map(|n| ((step.id.clone(), step.cmd.clone(), seq), n)),
        );
    }
    corelens_collect::tables::across_commands(&mut stored, |s: &(String, String, i64)| {
        s.0.as_str()
    });
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for ((step, cmd, seq), n) in stored {
        let mut columns = n.columns;
        columns.insert("_cmd".into(), cmd);
        let mut extra = n.extra;
        extra.insert("_seq".into(), seq.into());
        tables.entry(n.table).or_default().push(Row {
            command: step,
            columns,
            extra,
            at: None,
        });
    }
    for (t, r) in extra_rows {
        tables.entry(t).or_default().push(r);
    }
    (
        DeviceIn {
            device_id: "translation".into(),
            os: Some(target.os().into()),
            tables,
            ..Default::default()
        },
        unread,
    )
}

/// Rows read here rather than by a catalog command: (table, row).
type Shaped = Vec<(String, Row)>;

fn with_none(
    (parts, unread): (Vec<(String, String)>, Vec<String>),
) -> (Vec<(String, String)>, Vec<String>, Shaped) {
    (parts, unread, Vec::new())
}

/// A row as a collection stores it: the step's id, the command as sent and its log line.
fn shaped_row(step: &str, cmd: &str, seq: i64, cols: Vec<(&str, String)>) -> Row {
    let mut columns: BTreeMap<String, String> = cols
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    columns.insert("_cmd".into(), cmd.into());
    let mut extra = serde_json::Map::new();
    extra.insert("_seq".into(), seq.into());
    Row {
        command: step.into(),
        columns,
        extra,
        at: None,
    }
}

/// A `set` line's words, a `[ a b ]` list as one word `a, b`.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut list: Option<Vec<String>> = None;
    for w in line.split_whitespace() {
        match (w, list.as_mut()) {
            ("[", None) => list = Some(Vec::new()),
            ("]", Some(_)) => out.push(list.take().unwrap_or_default().join(", ")),
            (w, Some(l)) => l.push(w.to_string()),
            (w, None) => out.push(w.to_string()),
        }
    }
    if let Some(l) = list {
        out.push(l.join(", "));
    }
    out
}

/// The `show running security-policy` command a PAN-OS rule's rows come from.
const PAN_RULES: (&str, &str) = (
    "show_running_security_policy",
    "show running security-policy",
);

/// The text's PAN-OS `set` lines: objects as the reply to `show config
/// running` (in its `set` form, which the PAN-OS configuration reader
/// reads), and each security rule as the row its policy listing gives:
/// name, position, zones, addresses, services, applications, action and
/// whether it is enabled.
fn panos_parts(text: &str) -> (Vec<(String, String)>, Vec<String>, Shaped) {
    let mut config = String::new();
    let mut unread = Vec::new();
    let mut order: Vec<String> = Vec::new();
    let mut rules: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let w = words(t);
        let at = |i: usize| w.get(i).map(String::as_str);
        match (at(0), at(1), at(2), at(3)) {
            (
                Some("set"),
                Some("address" | "address-group" | "service" | "service-group" | "zone"),
                _,
                _,
            ) => {
                config.push_str(t);
                config.push('\n');
            }
            (Some("set"), Some("rulebase"), Some("security"), Some("rules")) if w.len() >= 5 => {
                let name = w[4].clone();
                if !order.contains(&name) {
                    order.push(name.clone());
                }
                let r = rules.entry(name).or_default();
                for pair in w[5..].chunks(2) {
                    if let [k, v] = pair {
                        r.insert(k.clone(), v.clone());
                    } else {
                        unread.push(format!("{t} (a setting with no value)"));
                    }
                }
            }
            _ => unread.push(t.to_string()),
        }
    }
    let mut shaped = Vec::new();
    for (i, name) in order.iter().enumerate() {
        let r = &rules[name];
        let get = |k: &str| r.get(k).cloned().unwrap_or_default();
        let apps = get("application");
        let mut row = shaped_row(
            PAN_RULES.0,
            PAN_RULES.1,
            2,
            vec![
                ("name", name.clone()),
                ("seq", (i + 1).to_string()),
                ("src_zones", get("from")),
                ("dst_zones", get("to")),
                ("src_addr", get("source")),
                ("dst_addr", get("destination")),
                ("services", get("service")),
                ("action", get("action")),
                (
                    "enabled",
                    if get("disabled") == "yes" {
                        "no".into()
                    } else {
                        String::new()
                    },
                ),
            ],
        );
        if !apps.is_empty() && apps != "any" {
            row.extra.insert("applications".into(), Value::String(apps));
        }
        shaped.push(("fw_policy".to_string(), row));
    }
    let parts = if config.is_empty() {
        Vec::new()
    } else {
        vec![("show config running".to_string(), config)]
    };
    (parts, unread, shaped)
}

/// The commands an SRX's rows are named for: the configuration in `set`
/// form, as an engineer reads it with `show configuration | display set`.
const SRX_CONFIG: (&str, &str) = (
    "show_configuration_display_set",
    "show configuration | display set",
);

/// The text's SRX `set` lines as the rows a collection keeps of an SRX:
/// zones, the global address book's addresses and sets, applications and
/// sets, policies in each zone pair's order, and NAT rules.
fn srx_rows(text: &str) -> (Vec<(String, String)>, Vec<String>, Shaped) {
    let mut unread = Vec::new();
    let mut zones: Vec<String> = Vec::new();
    let mut objects: Vec<SrxObject> = Vec::new();
    let mut policies: Vec<SrxPolicy> = Vec::new();
    // NAT rule sets: name → (kind, from zones, to zones); rules: (set, rule) → settings.
    let mut sets: BTreeMap<String, (String, Vec<String>, Vec<String>)> = BTreeMap::new();
    let mut nat: Vec<SrxNat> = Vec::new();
    // Deactivated NAT rule sets translate nothing.
    let mut inactive: BTreeSet<String> = BTreeSet::new();
    let mut default = None;
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        let deactivate = w.first() == Some(&"deactivate");
        match w.as_slice() {
            ["set", "security", "zones", "security-zone", z] => {
                if !zones.iter().any(|x| x == z) {
                    zones.push(z.to_string());
                }
            }
            ["set", "security", "address-book", "global", "address", name, rest @ ..] => {
                let cols = match rest {
                    ["range-address", a, "to", z] => {
                        vec![("range_start", a.to_string()), ("range_end", z.to_string())]
                    }
                    ["dns-name", f] => vec![("fqdn", f.to_string())],
                    [p] => match p.split_once('/') {
                        Some((ip, len)) if (len == "32" && !ip.contains(':')) || len == "128" => {
                            vec![("host", ip.to_string())]
                        }
                        Some((ip, len)) => {
                            vec![("network", ip.to_string()), ("mask", len.to_string())]
                        }
                        None => vec![("host", p.to_string())],
                    },
                    _ => {
                        unread.push(t.to_string());
                        continue;
                    }
                };
                objects.push(SrxObject {
                    kind: "address".into(),
                    name: name.to_string(),
                    cols,
                    members: Vec::new(),
                });
            }
            ["set", "security", "address-book", "global", "address-set", name, "address" | "address-set", m] => {
                member(&mut objects, "address-group", name, m)
            }
            ["set", "applications", "application", name, "protocol", p, rest @ ..] => {
                let mut cols = vec![("protocol", p.to_string())];
                match rest {
                    [] => {}
                    ["destination-port", ports] => match ports.split_once('-') {
                        Some((a, z)) => cols.extend([
                            ("port_op", "range".to_string()),
                            ("port_start", a.to_string()),
                            ("port_end", z.to_string()),
                        ]),
                        None => cols.extend([
                            ("port_op", "eq".to_string()),
                            ("port_start", ports.to_string()),
                            ("port_end", ports.to_string()),
                        ]),
                    },
                    _ => {
                        unread.push(t.to_string());
                        continue;
                    }
                }
                objects.push(SrxObject {
                    kind: "service".into(),
                    name: name.to_string(),
                    cols,
                    members: Vec::new(),
                });
            }
            ["set", "applications", "application-set", name, "application" | "application-set", m] => {
                member(&mut objects, "service-group", name, m)
            }
            ["set" | "deactivate", "security", "policies", "from-zone", f, "to-zone", to, "policy", name, rest @ ..] =>
            {
                let key = (f.to_string(), to.to_string(), name.to_string());
                let at = match policies.iter().position(|p| p.key == key) {
                    Some(i) => i,
                    None => {
                        policies.push(SrxPolicy {
                            key,
                            matches: BTreeMap::new(),
                            action: String::new(),
                            enabled: true,
                        });
                        policies.len() - 1
                    }
                };
                let p = &mut policies[at];
                match rest {
                    [] if deactivate => p.enabled = false,
                    ["match", k, v] => p
                        .matches
                        .entry(k.to_string())
                        .or_default()
                        .push(v.to_string()),
                    ["then", "log", ..] => {}
                    ["then", a] => p.action = a.to_string(),
                    _ => unread.push(t.to_string()),
                }
            }
            ["set", "security", "policies", "default-policy", d] => default = Some(d.to_string()),
            ["deactivate", "security", "nat", "static" | "source", "rule-set", rs] => {
                inactive.insert(rs.to_string());
            }
            ["set", "security", "nat", kind @ ("static" | "source"), "rule-set", rs, rest @ ..] => {
                let s = sets
                    .entry(rs.to_string())
                    .or_insert_with(|| (kind.to_string(), Vec::new(), Vec::new()));
                match rest {
                    ["from", "zone", z] => s.1.push(z.to_string()),
                    ["to", "zone", z] => s.2.push(z.to_string()),
                    ["rule", r, setting @ ..] if setting.len() >= 2 => {
                        let key = (rs.to_string(), r.to_string());
                        let at = match nat.iter().position(|n| n.0 == key) {
                            Some(i) => i,
                            None => {
                                nat.push((key, BTreeMap::new()));
                                nat.len() - 1
                            }
                        };
                        let k = setting[..setting.len() - 1].join(" ");
                        nat[at]
                            .1
                            .entry(k)
                            .or_default()
                            .push(setting[setting.len() - 1].to_string());
                    }
                    _ => unread.push(t.to_string()),
                }
            }
            _ => unread.push(t.to_string()),
        }
    }
    let (step, cmd) = SRX_CONFIG;
    let mut out: Shaped = Vec::new();
    for z in &zones {
        out.push((
            "fw_zone".into(),
            shaped_row(step, cmd, 1, vec![("name", z.clone())]),
        ));
    }
    for SrxObject {
        kind,
        name,
        cols,
        members,
    } in objects
    {
        let mut c = vec![("name", name), ("kind", kind)];
        c.extend(cols);
        if !members.is_empty() {
            c.push(("member", members.join(", ")));
        }
        out.push(("fw_object".into(), shaped_row(step, cmd, 1, c)));
    }
    let join = |m: &BTreeMap<String, Vec<String>>, k: &str| {
        m.get(k).map(|v| v.join(", ")).unwrap_or_default()
    };
    for (
        i,
        SrxPolicy {
            key: (f, to, name),
            matches: m,
            action,
            enabled,
        },
    ) in policies.into_iter().enumerate()
    {
        let cols = vec![
            ("name", name),
            ("seq", (i + 1).to_string()),
            ("src_zones", f),
            ("dst_zones", to),
            ("src_addr", join(&m, "source-address")),
            ("dst_addr", join(&m, "destination-address")),
            ("services", join(&m, "application")),
            ("action", action),
            ("enabled", if enabled { String::new() } else { "no".into() }),
        ];
        out.push(("fw_policy".into(), shaped_row(step, cmd, 1, cols)));
    }
    if let Some(d) = default.filter(|d| d != "deny-all") {
        unread.push(format!("set security policies default-policy {d} (a default other than deny-all is not compared)"));
    }
    for ((rs, r), m) in nat
        .into_iter()
        .filter(|((rs, _), _)| !inactive.contains(rs))
    {
        let (kind, from, to) = sets.get(&rs).cloned().unwrap_or_default();
        let strip = |v: String| v.trim_end_matches("/32").to_string();
        let cols = match kind.as_str() {
            "static" => vec![
                ("seq", r),
                ("type", "static".to_string()),
                ("orig_dst", strip(join(&m, "match destination-address"))),
                ("trans_dst", strip(join(&m, "then static-nat prefix"))),
                ("in_zone_if", from.join(", ")),
            ],
            _ => vec![
                ("seq", r),
                ("type", "source-interface".to_string()),
                ("orig_src", join(&m, "match source-address")),
                ("orig_dst", join(&m, "match destination-address")),
                ("in_zone_if", from.join(", ")),
                ("out_zone_if", to.join(", ")),
            ],
        };
        out.push(("nat_rule".into(), shaped_row(step, cmd, 1, cols)));
    }
    (Vec::new(), unread, out)
}

/// An SRX address, application or set, as its `set` lines define it.
struct SrxObject {
    /// `address`, `address-group`, `service` or `service-group`, as the object rows name them.
    kind: String,
    name: String,
    cols: Vec<(&'static str, String)>,
    members: Vec<String>,
}

/// An SRX policy: its zone pair and name, what it matches, its action, and whether it is active.
struct SrxPolicy {
    key: (String, String, String),
    matches: BTreeMap<String, Vec<String>>,
    action: String,
    enabled: bool,
}

/// An SRX NAT rule: its rule set and name, and its settings.
type SrxNat = ((String, String), BTreeMap<String, Vec<String>>);

/// A member added to a set, the set made where it is first named.
fn member(objects: &mut Vec<SrxObject>, kind: &str, name: &str, m: &str) {
    match objects
        .iter_mut()
        .find(|o| o.name == name && o.kind == kind)
    {
        Some(o) => o.members.push(m.to_string()),
        None => objects.push(SrxObject {
            kind: kind.to_string(),
            name: name.to_string(),
            cols: Vec::new(),
            members: vec![m.to_string()],
        }),
    }
}

/// The text's ASA lines, each kind as the reply to the command that
/// shows it.
fn asa_parts(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut parts: BTreeMap<&str, String> = BTreeMap::new();
    let mut order: Vec<&str> = Vec::new();
    let mut unread = Vec::new();
    let mut block: Option<&str> = None;
    for line in text.lines() {
        if line.trim().is_empty() || line.starts_with('!') {
            block = None;
            continue;
        }
        let cmd = if line.starts_with(' ') {
            match block {
                // An object's NAT is shown by `show running-config nat`, not with the object.
                Some(_) if line.trim_start().starts_with("nat ") => {
                    unread.push(format!(
                        "{} (an object's NAT, compared in the model only)",
                        line.trim()
                    ));
                    continue;
                }
                Some(b) => b,
                None => {
                    unread.push(line.trim().to_string());
                    continue;
                }
            }
        } else {
            let c = if line.starts_with("access-list ") {
                Some("show running-config access-list")
            } else if line.starts_with("access-group ") {
                Some("show running-config access-group")
            } else if line.starts_with("object network ") {
                Some("show running-config object network")
            } else if line.starts_with("object service ") {
                Some("show running-config object service")
            } else if line.starts_with("object-group network ") {
                Some("show running-config object-group network")
            } else if line.starts_with("object-group service ") {
                Some("show running-config object-group service")
            } else {
                None
            };
            block = c.filter(|c| c.contains("object"));
            match c {
                Some(c) => c,
                None => {
                    let why = if line.starts_with("nat ") {
                        " (NAT, compared in the model only)"
                    } else {
                        ""
                    };
                    unread.push(format!("{}{why}", line.trim()));
                    continue;
                }
            }
        };
        if !parts.contains_key(cmd) {
            order.push(cmd);
        }
        let p = parts.entry(cmd).or_default();
        p.push_str(line);
        p.push('\n');
    }
    // Objects before the lists that name them, as a collection reads them.
    order.sort_by_key(|c| if c.contains("object") { 0 } else { 1 });
    (
        order
            .into_iter()
            .map(|c| (c.to_string(), parts.remove(c).unwrap_or_default()))
            .collect(),
        unread,
    )
}

/// FortiOS custom services and service groups: no catalog command reads
/// them, so they are read by the FortiOS CLI reader and shaped here.
const FORTI_SERVICES: &str = "show firewall service";

/// The text's FortiOS `config … end` blocks, each as the reply to the
/// `show` of its table.
fn fortios_parts(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut unread = Vec::new();
    let mut current: Option<(String, String)> = None;
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if let Some(title) = line.strip_prefix("config ") {
            let cmd = if title.starts_with("firewall service ") {
                FORTI_SERVICES.to_string()
            } else {
                format!("show {}", title.trim())
            };
            current = Some((cmd, format!("{line}\n")));
            continue;
        }
        match current.as_mut() {
            Some((_, body)) => {
                body.push_str(line);
                body.push('\n');
                if line == "end" {
                    let (cmd, body) = current.take().expect("a block is open");
                    match out.iter_mut().find(|(c, _)| *c == cmd) {
                        Some((_, b)) => b.push_str(&body),
                        None => out.push((cmd, body)),
                    }
                }
            }
            None => unread.push(line.trim().to_string()),
        }
    }
    if let Some((cmd, _)) = current {
        unread.push(format!("{cmd}: the block has no end"));
    }
    (out, unread)
}

/// FortiOS custom services and service groups as object rows: one row per
/// port range of a service, a group's members in one row.
fn forti_services(raw: &str, seq: i64) -> Result<Vec<Row>, String> {
    let mut out = Vec::new();
    let row = |table: &str, cols: Vec<(&str, String)>| {
        let mut columns: BTreeMap<String, String> =
            cols.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        columns.insert(
            "_cmd".into(),
            format!("show {}", table.replace(['.', '/'], " ")),
        );
        let mut extra = serde_json::Map::new();
        extra.insert("_seq".into(), seq.into());
        Row {
            command: format!("show_{}", table.replace(['.', '/'], "_")),
            columns,
            extra,
            at: None,
        }
    };
    for b in corelens_collect::readers::fortios_cli::blocks(raw)? {
        let table = corelens_collect::api::fortios::cmdb_table(&b.path).to_string();
        for e in &b.results {
            let Some(name) = e.get("name").and_then(Value::as_str).map(str::to_string) else {
                continue;
            };
            if table.ends_with("service/group") {
                let members: Vec<String> = e
                    .get("member")
                    .and_then(Value::as_array)
                    .map(|m| {
                        m.iter()
                            .filter_map(|x| {
                                x.get("name").and_then(Value::as_str).map(str::to_string)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                out.push(row(
                    &table,
                    vec![
                        ("name", name),
                        ("kind", "service-group".into()),
                        ("member", members.join(",")),
                    ],
                ));
                continue;
            }
            let mut any = false;
            for (attr, proto) in [("tcp-portrange", "tcp"), ("udp-portrange", "udp")] {
                let Some(ranges) = e.get(attr).and_then(Value::as_str) else {
                    continue;
                };
                for r in ranges.split_whitespace() {
                    // `dst[:src]`: only the destination ports are written.
                    let dst = r.split(':').next().unwrap_or(r);
                    let (a, z) = dst.split_once('-').unwrap_or((dst, dst));
                    let op = if a == z { "eq" } else { "range" };
                    out.push(row(
                        &table,
                        vec![
                            ("name", name.clone()),
                            ("kind", "service".into()),
                            ("protocol", proto.into()),
                            ("port_op", op.into()),
                            ("port_start", a.into()),
                            ("port_end", z.into()),
                        ],
                    ));
                    any = true;
                }
            }
            if !any {
                let proto = match e
                    .get("protocol")
                    .and_then(Value::as_str)
                    .map(|p| p.to_ascii_uppercase())
                {
                    Some(p) if p == "ICMP" => "icmp".to_string(),
                    Some(p) if p == "IP" => e
                        .get("protocol-number")
                        .and_then(Value::as_str)
                        .unwrap_or("ip")
                        .to_string(),
                    _ => "ip".to_string(),
                };
                out.push(row(
                    &table,
                    vec![
                        ("name", name),
                        ("kind", "service".into()),
                        ("protocol", proto),
                    ],
                ));
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------ regions

/// An inclusive stretch of IPv4 addresses.
type Iv = (u32, u32);

/// One service stretch: a protocol and, for TCP and UDP, ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct SvcIv {
    proto: u8,
    ports: (u16, u16),
}

/// What a rule matches, in the terms classes are built in. `None` is any.
#[derive(Debug, Clone)]
struct Region {
    label: String,
    cite: Option<Cite>,
    allow: bool,
    from: Option<Vec<String>>,
    to: Option<Vec<String>>,
    src: Option<Vec<Iv>>,
    dst: Option<Vec<Iv>>,
    svc: Option<Vec<SvcIv>>,
}

fn v4(s: &str) -> Option<u32> {
    s.parse::<Ipv4Addr>().ok().map(u32::from)
}

/// A side's addresses as stretches, `Ok(None)` for any, or why not.
fn addr_ivs(refs: &[AddrRef]) -> Result<Option<Vec<Iv>>, String> {
    let mut out = Vec::new();
    for r in refs {
        if !r.unresolved.is_empty() {
            return Err(format!(
                "it names {} that the tables do not define",
                r.unresolved.join(", ")
            ));
        }
        for a in &r.resolved {
            match a {
                Addr::Any => return Ok(None),
                Addr::Net { net } => {
                    let p = Prefix::parse(net).ok_or_else(|| format!("{net} is not an address"))?;
                    if p.v6 {
                        return Err("it names IPv6 addresses".into());
                    }
                    let lo = v4(&p.ip().to_string()).ok_or("it names IPv6 addresses")?;
                    let size = if p.len == 0 {
                        u32::MAX
                    } else {
                        (1u64 << (32 - p.len as u64)).saturating_sub(1) as u32
                    };
                    out.push((lo, lo.saturating_add(size)));
                }
                Addr::Range { from, to } => match (v4(from), v4(to)) {
                    (Some(a), Some(z)) => out.push((a.min(z), a.max(z))),
                    _ => return Err("it names IPv6 addresses".into()),
                },
                Addr::Fqdn { name } => {
                    return Err(format!(
                        "it names {name}, whose addresses are resolved by DNS"
                    ))
                }
                Addr::Other { item, .. } => {
                    return Err(format!("it names {item}, which is no address"))
                }
            }
        }
    }
    Ok(Some(out))
}

fn svc_ivs(refs: &[SvcRef]) -> Result<Option<Vec<SvcIv>>, String> {
    let mut out = Vec::new();
    for r in refs {
        if !r.unresolved.is_empty() {
            return Err(format!(
                "it names {} that the tables do not define",
                r.unresolved.join(", ")
            ));
        }
        for s in &r.resolved {
            match s {
                Svc::Any => return Ok(None),
                Svc::Proto { proto, ports } if *proto == 6 || *proto == 17 => out.push(SvcIv {
                    proto: *proto,
                    ports: ports.unwrap_or((0, 65535)),
                }),
                Svc::Proto { proto, .. } => out.push(SvcIv {
                    proto: *proto,
                    ports: (0, 65535),
                }),
                Svc::Other { item, why } => return Err(format!("its service {item} is {why}")),
            }
        }
    }
    Ok(Some(out))
}

fn side_zones(side: &Side) -> Option<Vec<String>> {
    if side.any() {
        None
    } else {
        Some(side.zones.iter().chain(&side.interfaces).cloned().collect())
    }
}

/// The rule as a region, or why none can be built.
fn region(rule: &Rule) -> Result<Region, String> {
    let allow = match &rule.action {
        Action::Allow => true,
        Action::Deny => false,
        Action::Other(w) => return Err(format!("its action is {w}")),
    };
    Ok(Region {
        label: rule.label(),
        cite: Some(rule.cite.clone()),
        allow,
        from: side_zones(&rule.from),
        to: side_zones(&rule.to),
        src: addr_ivs(&rule.src)?,
        dst: addr_ivs(&rule.dst)?,
        svc: svc_ivs(&rule.services)?,
    })
}

/// Whether a rule applies as an ordinary access rule: enabled, and for an
/// ASA bound inbound or globally.
fn applies(rule: &Rule) -> bool {
    rule.enabled
        && !rule
            .concepts
            .iter()
            .any(|c| matches!(c, Concept::NotApplied { .. } | Concept::Outbound { .. }))
}

/// The rules in the order the device evaluates them: an ASA's global list
/// after its interface lists.
fn in_order(set: &PolicySet) -> Vec<&Rule> {
    let global = |r: &Rule| {
        r.concepts
            .iter()
            .any(|c| matches!(c, Concept::GlobalPolicy { .. }))
    };
    set.rules
        .iter()
        .filter(|r| !global(r))
        .chain(set.rules.iter().filter(|r| global(r)))
        .collect()
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || key(a) == key(b)
}

// ------------------------------------------------------------ atoms

/// The stretches no boundary splits: each starts at a boundary.
fn atoms_of(bounds: &BTreeSet<u64>, max: u64) -> Vec<(u64, u64)> {
    let mut b: Vec<u64> = bounds.iter().copied().filter(|x| *x <= max).collect();
    if b.first() != Some(&0) {
        b.insert(0, 0);
    }
    b.iter()
        .enumerate()
        .map(|(i, lo)| (*lo, b.get(i + 1).map(|n| n - 1).unwrap_or(max)))
        .collect()
}

/// A class's service: a protocol and, for TCP and UDP, a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SvcAtom {
    proto: u8,
    lo: u16,
    hi: u16,
}

struct Atoms {
    addrs: Vec<(u64, u64)>,
    svcs: Vec<SvcAtom>,
}

impl Atoms {
    fn of(regions: &[&Region], routes: &[Route]) -> Atoms {
        let mut bounds: BTreeSet<u64> = BTreeSet::new();
        // Each atom routes one way.
        for r in routes {
            bounds.insert(r.net.0 as u64);
            bounds.insert(r.net.1 as u64 + 1);
        }
        let mut ports: BTreeMap<u8, BTreeSet<u64>> =
            BTreeMap::from([(6, BTreeSet::new()), (17, BTreeSet::new())]);
        let mut protos: BTreeSet<u8> = BTreeSet::from([1]);
        for r in regions {
            for iv in r.src.iter().chain(r.dst.iter()).flatten() {
                bounds.insert(iv.0 as u64);
                bounds.insert(iv.1 as u64 + 1);
            }
            for s in r.svc.iter().flatten() {
                match ports.get_mut(&s.proto) {
                    Some(b) => {
                        b.insert(s.ports.0 as u64);
                        b.insert(s.ports.1 as u64 + 1);
                    }
                    None => {
                        protos.insert(s.proto);
                    }
                }
            }
        }
        // One protocol no rule names, for what a rule on any protocol
        // matches and a rule on named ones does not.
        if let Some(p) = [47u8, 50, 132, 89, 112]
            .into_iter()
            .find(|p| !protos.contains(p))
        {
            protos.insert(p);
        }
        let mut svcs = Vec::new();
        for (proto, b) in &ports {
            for (lo, hi) in atoms_of(b, 65535) {
                svcs.push(SvcAtom {
                    proto: *proto,
                    lo: lo as u16,
                    hi: hi as u16,
                });
            }
        }
        for p in protos {
            svcs.push(SvcAtom {
                proto: p,
                lo: 0,
                hi: 65535,
            });
        }
        Atoms {
            addrs: atoms_of(&bounds, u32::MAX as u64),
            svcs,
        }
    }

    fn addrs_in(&self, ivs: &Option<Vec<Iv>>) -> Vec<u32> {
        self.addrs
            .iter()
            .filter(|(lo, _)| {
                ivs.as_ref()
                    .map(|v| v.iter().any(|(a, z)| *lo >= *a as u64 && *lo <= *z as u64))
                    .unwrap_or(true)
            })
            .map(|(lo, _)| *lo as u32)
            .collect()
    }

    fn svcs_in(&self, ivs: &Option<Vec<SvcIv>>) -> Vec<SvcAtom> {
        self.svcs
            .iter()
            .filter(|s| {
                ivs.as_ref()
                    .map(|v| {
                        v.iter()
                            .any(|x| x.proto == s.proto && s.lo >= x.ports.0 && s.lo <= x.ports.1)
                    })
                    .unwrap_or(true)
            })
            .copied()
            .collect()
    }
}

fn zone_in(list: &Option<Vec<String>>, z: &str) -> bool {
    list.as_ref()
        .map(|l| l.iter().any(|x| same(x, z)))
        .unwrap_or(true)
}

/// A region's classes, in the order they are taken: zone pairs vary
/// fastest, then the service, then the destination, then the source.
struct Classes {
    pairs: Vec<(String, String)>,
    src: Vec<u32>,
    dst: Vec<u32>,
    svc: Vec<SvcAtom>,
    next: usize,
}

/// A class as the zones, addresses and service atom it is built from.
type Raw = (String, String, u32, u32, SvcAtom);

impl Classes {
    fn new(
        r: &Region,
        zones: &[String],
        same_zone: bool,
        atoms: &Atoms,
        to_side: &dyn Fn(&str) -> String,
    ) -> Classes {
        let mut pairs = Vec::new();
        for a in zones {
            for b in zones {
                if (same_zone || !same(a, b))
                    && zone_in(&r.from, &to_side(a))
                    && zone_in(&r.to, &to_side(b))
                {
                    pairs.push((a.clone(), b.clone()));
                }
            }
        }
        Classes {
            pairs,
            src: atoms.addrs_in(&r.src),
            dst: atoms.addrs_in(&r.dst),
            svc: atoms.svcs_in(&r.svc),
            next: 0,
        }
    }

    fn size(&self) -> usize {
        self.pairs
            .len()
            .saturating_mul(self.src.len())
            .saturating_mul(self.dst.len())
            .saturating_mul(self.svc.len())
    }

    fn at(&self, i: usize) -> Raw {
        let mut i = i;
        let p = i % self.pairs.len();
        i /= self.pairs.len();
        let s = i % self.svc.len();
        i /= self.svc.len();
        let d = i % self.dst.len();
        i /= self.dst.len();
        let (a, b) = self.pairs[p].clone();
        (a, b, self.src[i % self.src.len()], self.dst[d], self.svc[s])
    }

    /// The next class `ok` keeps.
    fn take(&mut self, ok: &dyn Fn(&Raw) -> bool) -> Option<Raw> {
        while self.next < self.size() {
            self.next += 1;
            let c = self.at(self.next - 1);
            if ok(&c) {
                return Some(c);
            }
        }
        None
    }
}

/// Whether a region matches a class, its zones in the region's own names.
fn matches(r: &Region, from: &str, to: &str, src: u32, dst: u32, svc: &SvcAtom) -> bool {
    let addr = |ivs: &Option<Vec<Iv>>, ip: u32| {
        ivs.as_ref()
            .map(|v| v.iter().any(|(a, z)| ip >= *a && ip <= *z))
            .unwrap_or(true)
    };
    zone_in(&r.from, from)
        && zone_in(&r.to, to)
        && addr(&r.src, src)
        && addr(&r.dst, dst)
        && r.svc
            .as_ref()
            .map(|v| {
                v.iter()
                    .any(|x| x.proto == svc.proto && svc.lo >= x.ports.0 && svc.lo <= x.ports.1)
            })
            .unwrap_or(true)
}

/// A service atom's representative port: its first, past port 0.
fn port_of(s: &SvcAtom) -> Option<u16> {
    (s.proto == 6 || s.proto == 17).then_some(if s.lo == 0 && s.hi > 0 { 1 } else { s.lo })
}

// ------------------------------------------------------------ comparing

/// The names a destination stands for on a side: a FortiOS virtual IP
/// whose server it is, arriving where the VIP is published.
fn vip_names(set: &PolicySet, zone: &str, dst: u32) -> Vec<String> {
    let host = format!("{}/32", Ipv4Addr::from(dst));
    set.nat
        .iter()
        .filter(|n| n.kind == NatKind::Vip)
        .filter(|n| {
            n.mapped_if
                .as_deref()
                .map(|m| same(m, zone) || firewall::is_any(m))
                .unwrap_or(true)
        })
        .filter(|n| {
            n.trans_dst
                .as_ref()
                .map(|a| a.resolved.contains(&Addr::Net { net: host.clone() }))
                .unwrap_or(false)
        })
        .flat_map(|n| [Some(n.id.clone()), n.name.clone()].into_iter().flatten())
        .collect()
}

fn ask(
    b: &Box_,
    set: &PolicySet,
    from: &[String],
    to: &[String],
    src: u32,
    dst: u32,
    svc: &SvcAtom,
) -> FwVerdict {
    let names = vip_names(set, from.first().map(String::as_str).unwrap_or(""), dst);
    let k = firewall::kind(b).unwrap_or(firewall::Kind::Other);
    // A flow class is drawn from destination ports only; it names no source port.
    let flow = Flow {
        zones_in: from,
        zones_out: to,
        src: Ipv4Addr::from(src).into(),
        dst: Ipv4Addr::from(dst).into(),
        proto: Some(svc.proto),
        port: port_of(svc),
        src_port: None,
        dst_names: &names,
    };
    firewall::verdict(b, k, &flow)
}

/// A FortiOS virtual IP named as a policy's destination stands for its
/// server's real address, as the policy set reads it: classes are flows
/// to real addresses, and a flow to another address is not the VIP's.
fn with_vips(d: &DeviceIn, set: &PolicySet) -> DeviceIn {
    let mut d = d.clone();
    let defined: BTreeSet<String> = d
        .rows("fw_object")
        .iter()
        .filter_map(|r| r.get("name").map(|n| n.trim().to_string()))
        .collect();
    for n in set.nat.iter().filter(|n| n.kind == NatKind::Vip) {
        let Some(real) = host_of(&n.trans_dst) else {
            continue;
        };
        for name in [Some(n.id.clone()), n.name.clone()]
            .into_iter()
            .flatten()
            .filter(|x| !x.is_empty() && !defined.contains(x))
        {
            let columns = [
                ("name".to_string(), name),
                ("kind".to_string(), "address".to_string()),
                ("host".to_string(), real.clone()),
            ]
            .into();
            d.tables.entry("fw_object".into()).or_default().push(Row {
                command: "show_firewall_vip".into(),
                columns,
                extra: Default::default(),
                at: None,
            });
        }
    }
    d
}

/// One route of the source, IPv4: its prefix as a stretch, its length,
/// and the interfaces it leaves by.
struct Route {
    net: Iv,
    len: u8,
    ifaces: Vec<String>,
}

fn routes_of(b: &Box_) -> Vec<Route> {
    let mut out = Vec::new();
    for r in b.forwarding() {
        if r.net.v6 {
            continue;
        }
        let Some(lo) = v4(&r.net.ip().to_string()) else {
            continue;
        };
        let size = if r.net.len == 0 {
            u32::MAX
        } else {
            (1u64 << (32 - r.net.len as u64)).saturating_sub(1) as u32
        };
        let mut ifaces: Vec<String> = r.next_hops.iter().filter_map(|h| h.iface.clone()).collect();
        if ifaces.is_empty() {
            // A next hop with no interface: the connected route it is on.
            for h in r.next_hops.iter().filter_map(|h| h.ip) {
                if let Some(c) = b
                    .forwarding()
                    .iter()
                    .filter(|c| c.is_connected() && c.net.contains(h))
                    .max_by_key(|c| c.net.len)
                {
                    ifaces.extend(c.next_hops.iter().filter_map(|x| x.iface.clone()));
                }
            }
        }
        if !ifaces.is_empty() {
            out.push(Route {
                net: (lo, lo.saturating_add(size)),
                len: r.net.len,
                ifaces,
            });
        }
    }
    out
}

/// The map's zone the longest route to `ip` leaves by, if one does and
/// all its interfaces are in that one zone.
fn zone_by_route(set: &PolicySet, zones: &[String], routes: &[Route], ip: u32) -> Option<String> {
    let best = routes
        .iter()
        .filter(|r| ip >= r.net.0 && ip <= r.net.1)
        .map(|r| r.len)
        .max()?;
    let ifaces: Vec<&String> = routes
        .iter()
        .filter(|r| r.len == best && ip >= r.net.0 && ip <= r.net.1)
        .flat_map(|r| &r.ifaces)
        .collect();
    let zone_for = |i: &str| {
        zones
            .iter()
            .find(|z| same(z, i) || set.interfaces_of(z).iter().any(|x| same(x, i)))
            .cloned()
    };
    let found: Vec<Option<String>> = ifaces.iter().map(|i| zone_for(i)).collect();
    match found.first() {
        Some(Some(z)) if found.iter().all(|f| f.as_ref() == Some(z)) => Some(z.clone()),
        _ => None,
    }
}

/// The source's zones a class can come from and go to: the map's, in
/// its order.
fn zones_of(map: &Map) -> Vec<String> {
    map.interfaces.keys().cloned().collect()
}

/// `report.text` compared with its source, `set` read from `source`.
pub fn compare(
    source: &DeviceIn,
    set: &PolicySet,
    report: &Report,
    target: Target,
    map: &Map,
    reading: &Reading,
) -> Equivalence {
    let (text_dev, unread) = read_back(&report.text, target, reading);
    let text_set = PolicySet::read(&text_dev);
    let src_box = Box_::of_device(&with_vips(source, set));
    let mut tgt_box = Box_::of_device(&with_vips(&text_dev, &text_set));
    for t in map.targets() {
        tgt_box.ifaces.insert(key(&t));
    }
    let mapped = |z: &str| map.get(z).cloned().unwrap_or_else(|| z.to_string());

    // The source's rules and the text's, as regions.
    let mut not_sampled = Vec::new();
    let mut src_regions: Vec<Region> = Vec::new();
    for r in in_order(set).into_iter().filter(|r| applies(r)) {
        match region(r) {
            Ok(g) => src_regions.push(g),
            Err(why) => not_sampled.push(format!("{}: {why}", r.label())),
        }
    }
    let tgt_regions: Vec<Region> = in_order(&text_set)
        .into_iter()
        .filter(|r| applies(r))
        .filter_map(|r| region(r).ok())
        .collect();
    let all: Vec<&Region> = src_regions.iter().chain(&tgt_regions).collect();
    let zones = zones_of(map);
    let routes = routes_of(&src_box);
    let atoms = Atoms::of(&all, &routes);
    // Where the source's routes send each atom: a class comes in by the
    // zone its source address routes out of and leaves by its
    // destination's, where the routes say.
    let zone_of: BTreeMap<u32, Option<String>> = atoms
        .addrs
        .iter()
        .map(|(lo, _)| (*lo as u32, zone_by_route(set, &zones, &routes, *lo as u32)))
        .collect();
    let routed = |c: &Raw| {
        let (a, b, src, dst, _) = c;
        zone_of
            .get(src)
            .cloned()
            .flatten()
            .map(|z| same(&z, a))
            .unwrap_or(true)
            && zone_of
                .get(dst)
                .cloned()
                .flatten()
                .map(|z| same(&z, b))
                .unwrap_or(true)
    };

    // Classes, rule by rule in turn: the source's, the text's, then what
    // no rule matches.
    let default = Region {
        label: "what no rule matches".into(),
        cite: None,
        allow: false,
        from: None,
        to: None,
        src: Some(
            atoms
                .addrs
                .iter()
                .filter(|(lo, _)| {
                    !all.iter().any(|r| {
                        r.src
                            .as_ref()
                            .map(|v| v.iter().any(|(a, z)| *lo >= *a as u64 && *lo <= *z as u64))
                            .unwrap_or(false)
                    })
                })
                .map(|(lo, hi)| (*lo as u32, *hi as u32))
                .collect(),
        ),
        dst: Some(
            atoms
                .addrs
                .iter()
                .filter(|(lo, _)| {
                    !all.iter().any(|r| {
                        r.dst
                            .as_ref()
                            .map(|v| v.iter().any(|(a, z)| *lo >= *a as u64 && *lo <= *z as u64))
                            .unwrap_or(false)
                    })
                })
                .map(|(lo, hi)| (*lo as u32, *hi as u32))
                .collect(),
        ),
        svc: None,
    };
    let src_side = |z: &str| z.to_string();
    let tgt_side = |z: &str| mapped(z);
    // An ASA's zones are its interfaces, and traffic entering and leaving
    // by one is denied whatever its lists say, unless `same-security-traffic
    // permit intra-interface` is set: those classes are compared too.
    let uturn = set.vendor == Vendor::Asa;
    let mut iters: Vec<(String, Classes)> = Vec::new();
    for r in &src_regions {
        iters.push((
            r.label.clone(),
            Classes::new(r, &zones, uturn, &atoms, &src_side),
        ));
    }
    for r in &tgt_regions {
        iters.push((
            format!("the text's {}", r.label),
            Classes::new(r, &zones, uturn, &atoms, &tgt_side),
        ));
    }
    iters.push((
        default.label.clone(),
        Classes::new(&default, &zones, uturn, &atoms, &src_side),
    ));
    let mut seen: HashSet<Raw> = HashSet::new();
    let mut classes: Vec<Raw> = Vec::new();
    'fill: loop {
        let mut took = false;
        for (_, it) in iters.iter_mut() {
            if classes.len() >= CAP {
                break 'fill;
            }
            while let Some(c) = it.take(&routed) {
                took = true;
                if seen.insert(c.clone()) {
                    classes.push(c);
                    break;
                }
            }
        }
        if !took {
            break;
        }
    }
    let not_all: Vec<String> = iters
        .iter_mut()
        .filter_map(|(l, it)| it.take(&routed).map(|_| l.clone()))
        .collect();
    let capped = !not_all.is_empty();

    // Each class asked of both.
    let implicit_cites: Vec<Cite> = set.implicit.iter().flat_map(|i| i.cites.clone()).collect();
    let mut differences = Vec::new();
    let mut unjudged = Vec::new();
    let (mut equal, mut undetermined) = (0, 0);
    for (a, b, src, dst, svc) in &classes {
        let from: Vec<String> = std::iter::once(a.clone())
            .chain(set.interfaces_of(a).into_iter().filter(|i| i != a))
            .collect();
        let to: Vec<String> = std::iter::once(b.clone())
            .chain(set.interfaces_of(b).into_iter().filter(|i| i != b))
            .collect();
        let s = if uturn && same(a, b) {
            Decision { verdict: Verdict::Deny, rule: Some("same interface".into()), reason: format!("The flow enters and leaves by {a}; an ASA denies that unless `same-security-traffic permit intra-interface` is set, which was not collected and is taken as not set.") }
        } else {
            Decision::of(ask(&src_box, set, &from, &to, *src, *dst, svc))
        };
        let t = if target == Target::Asa && same(&mapped(a), &mapped(b)) {
            Decision { verdict: Verdict::Deny, rule: Some("same interface".into()), reason: format!("The flow enters and leaves by {}; an ASA denies that unless `same-security-traffic permit intra-interface` is set, which the text does not set.", mapped(a)) }
        } else {
            Decision::of(ask(
                &tgt_box,
                &text_set,
                &[mapped(a)],
                &[mapped(b)],
                *src,
                *dst,
                svc,
            ))
        };
        let flow = FlowClass {
            from: a.clone(),
            to: b.clone(),
            src: Ipv4Addr::from(*src).to_string(),
            dst: Ipv4Addr::from(*dst).to_string(),
            protocol: svc.proto,
            port: port_of(svc),
        };
        match (s.verdict, t.verdict) {
            (Verdict::Undetermined, _) | (_, Verdict::Undetermined) => {
                undetermined += 1;
                if unjudged.len() < 20 {
                    unjudged.push(Unjudged {
                        flow,
                        source: s,
                        target: t,
                    });
                }
            }
            (x, y) if x == y => equal += 1,
            _ => {
                let first = src_regions.iter().find(|r| {
                    matches(r, a, b, *src, *dst, svc)
                        || from
                            .iter()
                            .any(|f| to.iter().any(|g| matches(r, f, g, *src, *dst, svc)))
                });
                let (source_rule, cites) = match first {
                    Some(r) => (Some(r.label.clone()), r.cite.iter().cloned().collect()),
                    None => (None, implicit_cites.clone()),
                };
                differences.push(Difference {
                    flow,
                    source: s,
                    target: t,
                    source_rule,
                    cites,
                });
            }
        }
    }
    let mut by_rule: Vec<RuleDifferences> = Vec::new();
    for d in &differences {
        match by_rule.iter_mut().find(|x| x.rule == d.source_rule) {
            Some(x) => x.flows.push(d.flow.clone()),
            None => by_rule.push(RuleDifferences {
                rule: d.source_rule.clone(),
                flows: vec![d.flow.clone()],
                cites: d.cites.clone(),
            }),
        }
    }

    let mut limits = vec![
        format!("At most {CAP} flow classes are compared; each stands for every flow no rule of either side tells apart from it."),
        if uturn {
            "Traffic from a zone to itself is compared as the ASA denies it, entering and leaving by one interface, taking `same-security-traffic permit intra-interface` as not set, since it is not collected.".to_string()
        } else {
            "Traffic from a zone to itself is not compared.".to_string()
        },
        "Only IPv4 is compared; rules on IPv6 or on names DNS resolves are listed as not sampled.".to_string(),
        "Applications, users, schedules and security profiles are not compared: a rule that matches on them is listed as not translated.".to_string(),
        "A class comes in by the zone the source's collected routes send its source address out of, and leaves by its destination's; where no route says, it is tried between every two zones of the map.".to_string(),
        "NAT is compared on the policy sets only: an ASA's NAT is read from the running device's own output, not from configuration text.".to_string(),
    ];
    if target.by_zone() {
        limits.push(format!("The text's {} are read back by Corelens's own reading of the vendor's documented `set` syntax, since no collection command reads them; neither the text nor that reading has met a device.", if target == Target::Srx { "lines" } else { "rule lines" }));
    }
    if map.interfaces.len() < 2 {
        limits.push(
            "The map names fewer than two zones, so there is no traffic between zones to compare."
                .into(),
        );
    }

    Equivalence {
        statement: STATEMENT.into(),
        source: set.name.clone(),
        source_vendor: set.vendor.label().into(),
        target,
        cap: CAP,
        compared: classes.len(),
        capped,
        not_all_compared: not_all,
        not_sampled,
        equal,
        differences,
        by_rule,
        undetermined,
        unjudged,
        shadowed: shadowed(set),
        nat: nat_checks(set, report, &text_set, target, map),
        unread,
        limits,
    }
}

/// Whether a rule matches by application: it matches only the flows of its
/// applications, so its ports and addresses alone never cover a later rule.
fn by_app(rule: &Rule) -> bool {
    rule.concepts
        .iter()
        .any(|c| matches!(c, Concept::AppId { .. }))
}

/// The source's rules that never decide, with the rules that match their
/// flows first. A rule matching by application is never counted as matching
/// a flow first.
pub fn shadowed(set: &PolicySet) -> Vec<Shadow> {
    let rules: Vec<(&Rule, Region)> = in_order(set)
        .into_iter()
        .filter(|r| applies(r))
        .filter_map(|r| region(r).ok().map(|g| (r, g)))
        .collect();
    let regions: Vec<&Region> = rules.iter().map(|(_, g)| g).collect();
    let atoms = Atoms::of(&regions, &[]);
    let mut zones: Vec<String> = Vec::new();
    for z in rules
        .iter()
        .flat_map(|(_, g)| g.from.iter().chain(g.to.iter()).flatten())
        .chain(set.zones.iter().map(|z| &z.name))
    {
        if !zones.iter().any(|x| same(x, z)) {
            zones.push(z.clone());
        }
    }
    if zones.is_empty() {
        zones.push("any".into());
    }
    let mut budget = SHADOW_BUDGET;
    let mut out = Vec::new();
    for (i, (rule, g)) in rules.iter().enumerate() {
        let mut classes = Classes::new(g, &zones, true, &atoms, &|z: &str| z.to_string());
        if classes.size() == 0 {
            continue;
        }
        let mut by: Vec<usize> = Vec::new();
        let mut covered = true;
        while let Some((a, b, src, dst, svc)) = classes.take(&|_| true) {
            if budget == 0 {
                covered = false;
                break;
            }
            budget -= 1;
            match rules[..i]
                .iter()
                .position(|(r, e)| !by_app(r) && matches(e, &a, &b, src, dst, &svc))
            {
                Some(j) => {
                    if !by.contains(&j) {
                        by.push(j);
                    }
                }
                None => {
                    covered = false;
                    break;
                }
            }
        }
        if !covered || by.is_empty() {
            continue;
        }
        by.sort();
        let names: Vec<String> = by.iter().map(|j| rules[*j].1.label.clone()).collect();
        let otherwise = by.iter().any(|j| rules[*j].1.allow != g.allow);
        let (kind, reason) = if otherwise {
            ("shadowed", format!("Every flow {} matches is matched first by {}, and not all of them with the same action: it never decides, and what it says is not what happens.", rule.label(), names.join(", ")))
        } else {
            ("redundant", format!("Every flow {} matches is matched first by {}, with the same action: it never decides.", rule.label(), names.join(", ")))
        };
        let cites = std::iter::once(rule.cite.clone())
            .chain(by.iter().map(|j| rules[*j].0.cite.clone()))
            .collect();
        out.push(Shadow {
            rule: rule.label(),
            kind: kind.into(),
            by: names,
            reason,
            cites,
        });
    }
    out
}

fn host_of(a: &Option<AddrRef>) -> Option<String> {
    match a.as_ref()?.resolved.as_slice() {
        [Addr::Net { net }] if crate::model::is_host(net) => {
            Some(net.split('/').next().unwrap_or(net).to_string())
        }
        _ => None,
    }
}

/// Each source NAT rule, and each policy's own NAT, against the text, on
/// the policy sets.
fn nat_checks(
    set: &PolicySet,
    report: &Report,
    text: &PolicySet,
    target: Target,
    map: &Map,
) -> Vec<NatCheck> {
    let listed = |subject: &str| report.not_mapped.iter().find(|n| n.subject == subject);
    let mut out = Vec::new();
    for n in &set.nat {
        let (outcome, detail) = match nat_form(set, n, target) {
            Err(e) => ("not_carried", e.reason),
            Ok(_) if listed(&n.label()).is_some_and(|x| x.code == "zone") => ("not_carried", listed(&n.label()).map(|x| x.reason.clone()).unwrap_or_default()),
            Ok(NatForm::Publish { real, mapped, .. }) => match target {
                Target::Fortios | Target::Panos | Target::Srx => {
                    let what = if target == Target::Fortios { "virtual IP" } else { "static NAT rule" };
                    let back = text.nat.iter().any(|v| (target != Target::Fortios || v.kind == NatKind::Vip) && host_of(&v.orig_dst).as_deref() == Some(mapped.as_str()) && host_of(&v.trans_dst).as_deref() == Some(real.as_str()));
                    if back {
                        ("carried", format!("Publishes {real} as {mapped}; the text's {what}, read back, does the same."))
                    } else {
                        ("differs", format!("Publishes {real} as {mapped}; no {what} read back from the text does."))
                    }
                }
                Target::Asa => ("model_only", format!("Publishes {real} as {mapped}, written as an object static NAT; an ASA's NAT is read from `show nat` on the device, so this is compared in the model only.")),
            },
        };
        out.push(NatCheck {
            subject: n.label(),
            outcome: outcome.into(),
            detail,
            cites: n.cites.clone(),
        });
    }
    for r in set
        .rules
        .iter()
        .filter(|r| r.nat != crate::model::RuleNat::None)
    {
        let (outcome, detail) = match listed(&r.label()) {
            Some(x) => ("not_carried", x.reason.clone()),
            None if target == Target::Asa => ("model_only", format!("Its NAT to the leaving interface's address is written as a manual NAT rule{}; an ASA's NAT is read from `show nat` on the device, so this is compared in the model only.", if r.enabled { "" } else { ", inactive as its policy is disabled" })),
            None if target == Target::Fortios => ("carried", "The policy's NAT is set on the policy written for it.".to_string()),
            None => {
                let from_of = |r: &Rule| -> Vec<String> { r.from.zones.iter().filter_map(|z| map.get(z).cloned()).collect() };
                let from = from_of(r);
                let active = |zones: &[String]| text.nat.iter().any(|n| matches!(&n.kind, NatKind::Other(t) if t == "source-interface") && n.real_if.as_deref().is_some_and(|z| z.split(", ").any(|x| zones.iter().any(|f| f == x))));
                let back = active(&from);
                if !r.enabled {
                    // A disabled policy's NAT translates nothing: no active
                    // rule set may translate its zones but another enabled
                    // policy's.
                    let others = set.rules.iter().filter(|o| o.enabled && o.nat != crate::model::RuleNat::None && listed(&o.label()).is_none()).any(|o| from_of(o).iter().any(|z| from.contains(z)));
                    if back && !others {
                        ("differs", "Its policy is disabled, so its NAT translates nothing on the source, and an active source NAT rule set read back from the text translates its zones' traffic.".to_string())
                    } else {
                        ("carried", "Its policy is disabled, so its NAT translates nothing; its source NAT rule set is written deactivated, and none read back from the text translates its zones' traffic for it.".to_string())
                    }
                } else if back {
                    ("carried", "Its NAT to the leaving interface's address is a source NAT rule set from its zones, read back from the text.".to_string())
                } else {
                    ("differs", "Its NAT to the leaving interface's address was written, and no source NAT rule set read back from the text translates its zones.".to_string())
                }
            }
        };
        out.push(NatCheck {
            subject: r.label(),
            outcome: outcome.into(),
            detail,
            cites: vec![r.cite.clone()],
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atoms_split_at_every_boundary_and_cover_everything() {
        let bounds: BTreeSet<u64> = [10, 20, 21].into_iter().collect();
        assert_eq!(
            atoms_of(&bounds, 100),
            vec![(0, 9), (10, 19), (20, 20), (21, 100)]
        );
    }

    #[test]
    fn a_pan_os_rule_s_set_line_is_its_listing_row_and_its_objects_the_configuration() {
        assert_eq!(
            words("set x from [ a b ] to c"),
            vec!["set", "x", "from", "a, b", "to", "c"]
        );
        let text = "# x\nset address A ip-netmask 192.0.2.0/24\nset service-group G members [ S T ]\nset rulebase security rules R1 from [ trust dmz ] to untrust source A destination any application any service G action allow\nset rulebase security rules R1 disabled yes\nset rulebase security rules R2 from any to any source any destination any application any service any action deny\nset deviceconfig system hostname X\n";
        let (parts, unread, shaped) = panos_parts(text);
        assert_eq!(
            parts,
            vec![(
                "show config running".to_string(),
                "set address A ip-netmask 192.0.2.0/24\nset service-group G members [ S T ]\n"
                    .to_string()
            )]
        );
        assert_eq!(
            unread,
            vec!["set deviceconfig system hostname X".to_string()]
        );
        let rows: Vec<&Row> = shaped
            .iter()
            .map(|(t, r)| {
                assert_eq!(t, "fw_policy");
                r
            })
            .collect();
        assert_eq!(rows.len(), 2);
        let r = rows[0];
        let col = |k: &str| r.columns.get(k).map(String::as_str);
        assert_eq!(
            (
                col("name"),
                col("seq"),
                col("src_zones"),
                col("dst_zones"),
                col("src_addr"),
                col("services"),
                col("action"),
                col("enabled")
            ),
            (
                Some("R1"),
                Some("1"),
                Some("trust, dmz"),
                Some("untrust"),
                Some("A"),
                Some("G"),
                Some("allow"),
                Some("no")
            )
        );
        assert_eq!(col("_cmd"), Some("show running security-policy"));
        assert_eq!(rows[1].columns.get("enabled"), None);
    }

    #[test]
    fn an_srx_s_set_lines_are_its_zones_objects_policies_and_nat() {
        let text = "\
set security zones security-zone trust
set security address-book global address A 192.0.2.0/24
set security address-book global address H 192.0.2.9/32
set security address-book global address R range-address 192.0.2.1 to 192.0.2.5
set security address-book global address-set S address A
set security address-book global address-set S address H
set applications application T protocol tcp destination-port 8000-8080
set applications application I protocol icmp
set applications application-set AS application T
set security policies from-zone trust to-zone untrust policy P match source-address S
set security policies from-zone trust to-zone untrust policy P match destination-address any
set security policies from-zone trust to-zone untrust policy P match application AS
set security policies from-zone trust to-zone untrust policy P then permit
set security policies from-zone trust to-zone untrust policy P then log session-close
deactivate security policies from-zone trust to-zone untrust policy P
set security policies default-policy permit-all
set security nat static rule-set N from zone untrust
set security nat static rule-set N rule W match destination-address 198.51.100.1/32
set security nat static rule-set N rule W then static-nat prefix 192.0.2.9/32
set system host-name X
";
        let (parts, unread, rows) = srx_rows(text);
        assert!(parts.is_empty());
        assert_eq!(unread.len(), 2, "{unread:?}");
        assert!(
            unread[0] == "set system host-name X" && unread[1].contains("permit-all"),
            "{unread:?}"
        );
        let of = |table: &str| {
            rows.iter()
                .filter(|(t, _)| t == table)
                .map(|(_, r)| r)
                .collect::<Vec<_>>()
        };
        assert_eq!(of("fw_zone").len(), 1);
        let objects = of("fw_object");
        let get = |name: &str, c: &str| {
            objects
                .iter()
                .find(|r| r.columns.get("name").map(String::as_str) == Some(name))
                .and_then(|r| r.columns.get(c).cloned())
        };
        assert_eq!(
            (get("A", "network"), get("A", "mask"), get("H", "host")),
            (
                Some("192.0.2.0".into()),
                Some("24".into()),
                Some("192.0.2.9".into())
            )
        );
        assert_eq!(
            (get("R", "range_start"), get("R", "range_end")),
            (Some("192.0.2.1".into()), Some("192.0.2.5".into()))
        );
        assert_eq!(
            (get("S", "kind"), get("S", "member")),
            (Some("address-group".into()), Some("A, H".into()))
        );
        assert_eq!(
            (
                get("T", "protocol"),
                get("T", "port_op"),
                get("T", "port_start"),
                get("T", "port_end")
            ),
            (
                Some("tcp".into()),
                Some("range".into()),
                Some("8000".into()),
                Some("8080".into())
            )
        );
        assert_eq!(
            (get("I", "protocol"), get("I", "port_op")),
            (Some("icmp".into()), None)
        );
        assert_eq!(
            (get("AS", "kind"), get("AS", "member")),
            (Some("service-group".into()), Some("T".into()))
        );
        let p = of("fw_policy");
        assert_eq!(p.len(), 1);
        let col = |k: &str| p[0].columns.get(k).map(String::as_str);
        assert_eq!(
            (
                col("src_zones"),
                col("dst_zones"),
                col("src_addr"),
                col("dst_addr"),
                col("services"),
                col("action"),
                col("enabled")
            ),
            (
                Some("trust"),
                Some("untrust"),
                Some("S"),
                Some("any"),
                Some("AS"),
                Some("permit"),
                Some("no")
            )
        );
        let n = of("nat_rule");
        assert_eq!(n.len(), 1);
        let col = |k: &str| n[0].columns.get(k).map(String::as_str);
        assert_eq!(
            (
                col("seq"),
                col("orig_dst"),
                col("trans_dst"),
                col("in_zone_if")
            ),
            (
                Some("W"),
                Some("198.51.100.1"),
                Some("192.0.2.9"),
                Some("untrust")
            )
        );
    }

    #[test]
    fn the_text_is_split_by_the_command_that_shows_each_part() {
        let text = "! a comment\nobject network A\n host 192.0.2.1\n nat (any,outside) static 198.51.100.1\nobject-group service S\n service-object tcp destination eq 443\naccess-list in_access_in extended permit object-group S object A any\naccess-group in_access_in in interface inside\nnat (inside,outside) after-auto source dynamic any interface\n";
        let (parts, unread) = asa_parts(text);
        let cmds: Vec<&str> = parts.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(
            cmds,
            vec![
                "show running-config object network",
                "show running-config object-group service",
                "show running-config access-list",
                "show running-config access-group"
            ]
        );
        assert_eq!(parts[0].1, "object network A\n host 192.0.2.1\n");
        assert_eq!(unread.len(), 2, "{unread:?}");
        let (parts, unread) = fortios_parts("# x\nconfig firewall address\n    edit \"A\"\n    next\nend\nconfig firewall service custom\n    edit \"T\"\n        set tcp-portrange 80 8000-8080:1024-2000\n    next\nend\n");
        assert_eq!(
            parts.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(),
            vec!["show firewall address", FORTI_SERVICES]
        );
        assert!(unread.is_empty());
        let rows = forti_services(&parts[1].1, 2).unwrap();
        let got: Vec<(String, String, String)> = rows
            .iter()
            .map(|r| {
                (
                    r.columns["protocol"].clone(),
                    r.columns["port_start"].clone(),
                    r.columns["port_end"].clone(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ("tcp".into(), "80".into(), "80".into()),
                ("tcp".into(), "8000".into(), "8080".into())
            ]
        );
    }
}
