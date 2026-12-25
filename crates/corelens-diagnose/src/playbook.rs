//! The playbooks: what to ask each platform, how to read the answer, and
//! what in it is a problem. Data, under `resources/diagnose/`, one file per
//! platform, versioned; this module is their shape and the checks that a
//! file means what it says before anything runs it.

use std::collections::BTreeMap;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// The playbook format this build reads.
pub const FORMAT: u32 = 1;

/// How thorough a run is. A quick run asks the commands marked quick; a
/// full one asks them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Depth {
    Quick,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl Severity {
    pub fn word(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Critical => "critical",
        }
    }
}

/// The part of the network a check is about, as the report groups them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Health,
    L1,
    L2,
    L3,
    Services,
    Firewall,
    Drift,
    Path,
}

impl Layer {
    pub fn name(self) -> &'static str {
        match self {
            Layer::Health => "Management and health",
            Layer::L1 => "Layer 1",
            Layer::L2 => "Layer 2",
            Layer::L3 => "Layer 3",
            Layer::Services => "Services",
            Layer::Firewall => "Firewall",
            Layer::Drift => "Configuration drift",
            Layer::Path => "Path",
        }
    }
}

/// Where a playbook's knowledge comes from: met on a device, or read in
/// the vendor's documentation and not yet met.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verified {
    Lab,
    Docs,
}

/// How a command's output becomes rows: `ntc`, `text`, `{ lines: … }`,
/// `{ blocks: … }` or `{ reader: <name> }`, one of Corelens's own readers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Parser {
    Named(Named),
    Lines { lines: LinesSpec },
    Blocks { blocks: BlocksSpec },
    Reader { reader: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Named {
    /// The ntc template the index names for this platform and command.
    Ntc,
    /// No rows: the checks on it read the text.
    Text,
    /// One row per line, each line a JSON object: what an API query
    /// answers with once Corelens has shaped it.
    Json,
}

/// One row per line matching `pattern`; its named groups are the fields.
/// Lines before one matching `after`, when given, are skipped.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinesSpec {
    pub pattern: String,
    #[serde(default)]
    pub after: Option<String>,
}

/// One row per block, a block starting at each line matching `start`
/// (whose named groups are fields); each of `fields` is a pattern whose
/// first group, found anywhere in the block, is that field.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlocksSpec {
    pub start: String,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

/// Rows of one command, renamed into one of the tables the analyses
/// across devices read (`interfaces`, `trunks`, `neighbors`, …).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableMap {
    pub name: String,
    /// The table's field ← the row's field.
    pub fields: BTreeMap<String, String>,
    /// Per table field, values spelt the platform's way → the table's.
    #[serde(default)]
    pub values: BTreeMap<String, BTreeMap<String, String>>,
    /// Per table field, a pattern whose first group is what the field
    /// keeps of its value (`trunk (member of bundle Po13)` → `Po13`). A row
    /// whose value it does not match is not a row of this table.
    #[serde(default)]
    pub capture: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandSpec {
    pub id: String,
    pub command: String,
    pub parser: Parser,
    pub depth: Depth,
    /// Feeds tables the analyses read.
    #[serde(default)]
    pub tables: Vec<TableMap>,
    /// Some models or licences lack it: a refusal means "not checked",
    /// not a failure of the run.
    #[serde(default)]
    pub optional: bool,
    /// Asked only in path mode, with `{src}`, `{dst}`, `{port}` and
    /// `{proto}` filled from the path (each checked to be an address or a
    /// number first).
    #[serde(default)]
    pub path: bool,
    /// The device classes that have it (`switch`, `router`, `firewall`,
    /// `wireless_controller`); an investigation does not ask it of a
    /// device known to be another class. Empty: every class.
    #[serde(default)]
    pub on: Vec<String>,
    /// Read from a manager's REST API (an FMC, ISE) rather than typed on a
    /// device: the GET path it is read with. Corelens's own reader turns
    /// the answer into one line per row for `parser` to read; `command`
    /// then only describes it.
    #[serde(default)]
    pub api: Option<String>,
}

/// What path mode fills a path command with.
#[derive(Debug, Clone, Default)]
pub struct PathValues {
    pub src: String,
    pub dst: String,
    pub port: String,
    pub proto: String,
}

impl CommandSpec {
    /// The command as it is sent: a path command filled in, or `None` when
    /// a value is not one it can take.
    pub fn line(&self, path: Option<&PathValues>) -> Option<String> {
        if !self.path {
            return Some(self.command.clone());
        }
        let p = path?;
        let ip = |v: &str| v.parse::<std::net::Ipv4Addr>().is_ok();
        let num = |v: &str| !v.is_empty() && v.len() <= 5 && v.chars().all(|c| c.is_ascii_digit());
        let mut out = self.command.clone();
        for (name, v, ok) in [
            ("src", &p.src, ip(&p.src)),
            ("dst", &p.dst, ip(&p.dst)),
            ("port", &p.port, num(&p.port)),
            ("proto", &p.proto, num(&p.proto)),
        ] {
            let token = format!("{{{name}}}");
            if out.contains(&token) {
                if !ok {
                    return None;
                }
                out = out.replace(&token, v);
            }
        }
        Some(out)
    }
}

/// How a condition compares a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Eq,
    Ne,
    In,
    NotIn,
    Matches,
    NotMatches,
    Gt,
    Ge,
    Lt,
    Le,
    Empty,
    NotEmpty,
    /// The field as a percentage of `of` is above `value`.
    PctGt,
    /// … below `value`.
    PctLt,
    /// The field, a duration as a device writes one ("2 days, 3 hours"),
    /// is shorter than `value` minutes.
    MinutesLt,
    /// The field, a counter that only grows from boot, divided by `of`, a
    /// duration (the device's uptime), is more than `value` an hour. False
    /// when either cannot be read.
    PerHourGt,
    /// Not `per_hour_gt`: at most `value` an hour, or not known.
    PerHourNotGt,
    /// The field is greater than the row's field `of`.
    GtField,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub field: String,
    pub op: Op,
    #[serde(default)]
    pub value: Option<serde_json::Value>,
    /// The other field of a `pct_gt`.
    #[serde(default)]
    pub of: Option<String>,
}

/// What makes a check fire.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Rule {
    /// A finding for every row where all of `when` hold.
    Each { when: Vec<Condition> },
    /// One finding when no row has all of `when` (or there are no rows).
    None {
        #[serde(default)]
        when: Vec<Condition>,
    },
    /// A finding for every match of `pattern` in the output; its named
    /// groups are the fields. With `within_hours`, only lines whose
    /// `month`, `day` and `time` groups fall within that many hours of the
    /// device's own clock (the `clock` command) count.
    Text {
        pattern: String,
        #[serde(default)]
        within_hours: Option<u32>,
        /// Only matches whose groups meet these.
        #[serde(default)]
        when: Vec<Condition>,
        /// Fire only when the same key matched at least this many times;
        /// `{count}` says how many.
        #[serde(default)]
        min_count: Option<u32>,
        /// Two groups that name one pair of ports in whichever order the
        /// device wrote them: the lower port is taken for the first, so the
        /// pair is one key and one finding.
        #[serde(default)]
        either_way: Option<[String; 2]>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckSpec {
    pub id: String,
    pub title: String,
    pub layer: Layer,
    /// The command (by id) whose output it reads.
    pub command: String,
    /// Other commands (by id) whose fields each row of `command` also
    /// has: for each field, the first of their rows that has it. A row's
    /// own field wins. A command not answered adds nothing.
    #[serde(default)]
    pub with: Vec<String>,
    pub rule: Rule,
    pub severity: Severity,
    /// The finding as a sentence; `{field}` is the row's field, `{device}`
    /// the device.
    pub says: String,
    /// The fields that tell one finding of this check from another.
    #[serde(default)]
    pub key: Vec<String>,
    /// Fields under the names the causes and the analyses across devices
    /// use, whatever this platform's reader calls them: the shared name ←
    /// words with the row's own fields in them (`port: "{interface}"`). A
    /// row that has the shared field keeps its own; one missing any field
    /// of the words is given nothing.
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// The fields shown as evidence.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// The fix (by id, this playbook's) a root cause of this check uses.
    #[serde(default)]
    pub fix: Option<String>,
    /// What a pass means, said in the report's "what passed".
    #[serde(default)]
    pub passed: Option<String>,
}

/// What a fix template fills a placeholder with must look like; anything
/// else and no command is written (a value comes from the network and is
/// never trusted to be what it claims).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placeholder {
    Interface,
    Vlan,
    Ipv4,
    Priority,
    /// A Meraki identifier in a Dashboard path: a network id, a serial, an
    /// SSID number, a port.
    MerakiId,
    /// A trunk's allowed VLANs: `all`, or numbers and ranges by commas.
    VlanList,
    /// A Meraki DHCP lease time, one of the Dashboard's own values.
    LeaseTime,
    /// An identifier a manager gave: hexadecimal digits and hyphens.
    Uuid,
    /// A whole number of at most twenty digits.
    Number,
    /// An object's name: letters, digits, and `_ - . /` only.
    Name,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FixKind {
    /// Configuration lines, proposed through `propose_config_change`.
    Change,
    /// Saving the configuration, its own proposal.
    Save,
    /// A setting changed through a vendor's API (`api`), proposed for the
    /// change path that applies such settings; never typed on a device.
    Api,
}

/// The API call a fix would make: which API, the method, the path and the
/// body, with `{placeholders}` from the finding. It is a proposal: this
/// crate sends nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiFix {
    /// `meraki`, `fmc` (the run fills `cdfmc` for a cloud-delivered one)
    /// or `ise`.
    pub target: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub body: Option<serde_json::Value>,
    /// The body holds only the fields to change: the object is read with
    /// GET at the same path first, these fields laid over it, and the
    /// whole object PUT back.
    #[serde(default)]
    pub merge: bool,
    /// An FMC change takes effect only once deployed to the device.
    #[serde(default)]
    pub deploy: bool,
    /// Each setting the body changes, with the finding's field that holds
    /// its value now (`{lease}`), so the proposal can say before and after.
    /// Said, never sent: its fields are not checked as placeholders are.
    #[serde(default)]
    pub before: BTreeMap<String, String>,
}

/// The Meraki Dashboard queries a Meraki playbook's commands may name, by
/// command id; Corelens runs each and shapes its answer into rows.
pub const MERAKI_QUERIES: &[&str] = &[
    "failures",
    "ap_dhcp",
    "channel",
    "signal",
    "latency",
    "dhcp",
    "ssids",
    "auth_events",
    "ports",
    "uplinks",
    "vpn",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixSpec {
    pub id: String,
    pub title: String,
    #[serde(default = "change_kind")]
    pub kind: FixKind,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub verify: Vec<String>,
    pub impact: String,
    #[serde(default)]
    pub params: BTreeMap<String, Placeholder>,
    /// A fix made through a manager's REST API rather than typed: the
    /// request that would make it, filled from the finding.
    #[serde(default)]
    pub api: Option<ApiFix>,
    /// A fix the engineer makes by hand, in plain words, filled from the
    /// finding.
    #[serde(default)]
    pub by_hand: Option<String>,
    /// For a finding on a port-channel that names its member ports
    /// (`{members}`): how this platform carries the fix's lines to them,
    /// said with the impact. A playbook says it only where the device
    /// applies the bundle's lines to its members itself; without it, a fix
    /// on a bundle is left to the engineer, because Corelens does not know
    /// whether the members need lines of their own.
    #[serde(default)]
    pub bundle: Option<String>,
}

/// The paths an API fix may be written to.
pub const API_FIX_PREFIX: &str = "/api/fmc_config/v1/domain/{domain}/";

fn change_kind() -> FixKind {
    FixKind::Change
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Playbook {
    pub format: u32,
    /// This playbook's own version, raised with each change to it.
    pub version: u32,
    /// The ntc platform: `cisco_ios`, `cisco_nxos`, …
    pub platform: String,
    pub name: String,
    pub verified: Verified,
    /// Where the commands and the rules come from.
    pub source: String,
    pub commands: Vec<CommandSpec>,
    pub checks: Vec<CheckSpec>,
    #[serde(default)]
    pub fixes: Vec<FixSpec>,
    /// How this platform's configurations are compared.
    #[serde(default)]
    pub drift: Option<DriftSpec>,
    /// The API the commands are queries of (`meraki`), for a platform with
    /// no command line; none for a playbook of commands.
    #[serde(default)]
    pub api: Option<String>,
    /// What a device of this playbook is read through, where that is not
    /// its own command line: `fortigate` (the command line of the FortiGate
    /// that manages it, each answer cut down to the device by Corelens's
    /// reader), `cisco_wlc` (the command line of the Cisco wireless
    /// controller that manages a lightweight access point, `{ap}` standing
    /// for the access point's name on the controller, each answer cut down
    /// to that access point by Corelens's reader) or `snmp` (the standard
    /// MIBs, read with the project's SNMP credential and turned into one
    /// line per row by Corelens's reader).
    #[serde(default)]
    pub via: Option<String>,
}

/// What `{ap}` is in a `cisco_wlc` playbook's command when it is checked:
/// a name made of the characters an access point's name may have.
pub const AP_SAMPLE: &str = "AP-SAMPLE_1.lab";

/// The SNMP reads an SNMP playbook's commands may name, by command id;
/// Corelens reads each from the standard MIBs and shapes it into rows.
pub const SNMP_READS: &[&str] = &["system", "interfaces", "cpu", "memory"];

/// The running configuration against the saved one and against the last
/// backup. Lines matching `ignore` change by themselves and are not drift.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriftSpec {
    /// The command id whose output is the running configuration.
    pub running: String,
    /// The one whose output is the startup configuration, where the
    /// platform keeps one apart.
    #[serde(default)]
    pub startup: Option<String>,
    #[serde(default)]
    pub ignore: Vec<String>,
    /// The fix that saves (for unsaved changes).
    #[serde(default)]
    pub save_fix: Option<String>,
}

impl Playbook {
    pub fn command(&self, id: &str) -> Option<&CommandSpec> {
        self.commands.iter().find(|c| c.id == id)
    }
    pub fn fix(&self, id: &str) -> Option<&FixSpec> {
        self.fixes.iter().find(|f| f.id == id)
    }
    /// Whether this playbook is read over a vendor's API (Meraki's, or a
    /// manager's such as an FMC or ISE) rather than over a device's command
    /// line: no SSH session ever sends its commands.
    pub fn reads_over_api(&self) -> bool {
        self.api.is_some() || self.via.is_some() || self.commands.iter().any(|c| c.api.is_some())
    }
    /// The commands a run of this depth asks, in order; path commands
    /// only when it is a path.
    pub fn commands_for(&self, depth: Depth, path: bool) -> impl Iterator<Item = &CommandSpec> {
        self.commands
            .iter()
            .filter(move |c| c.depth <= depth && (path || !c.path))
    }

    /// Everything a file can get wrong that would make a run lie: an
    /// unknown command, an id twice, a pattern that does not compile, a
    /// placeholder the template never declared, a command that is not a
    /// read.
    pub fn validate(&self) -> Result<(), String> {
        let at = |what: &str| format!("{}: {what}", self.platform);
        if self.format != FORMAT {
            return Err(at(&format!(
                "format {} is not the {FORMAT} this build reads",
                self.format
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for c in &self.commands {
            if !seen.insert(&c.id) {
                return Err(at(&format!("command id {} twice", c.id)));
            }
            let sample = PathValues {
                src: "192.0.2.1".into(),
                dst: "198.51.100.1".into(),
                port: "443".into(),
                proto: "6".into(),
            };
            let line = c.line(Some(&sample)).unwrap_or_default();
            if let Some(via) = &self.via {
                let ok = match via.as_str() {
                    // Typed on the managing FortiGate: a read the allowlist passes.
                    "fortigate" => {
                        c.api.is_none() && corelens_catalog::allowlist::verdict(&line).is_ok()
                    }
                    // Typed on the controller, the access point's name the
                    // only value filled in: a read the allowlist passes.
                    "cisco_wlc" => {
                        c.api.is_none()
                            && !c.path
                            && placeholders(&c.command).iter().all(|p| p == "ap")
                            && corelens_catalog::allowlist::verdict(
                                &c.command.replace("{ap}", AP_SAMPLE),
                            )
                            .is_ok()
                    }
                    "snmp" => {
                        c.api.is_none()
                            && SNMP_READS.contains(&c.id.as_str())
                            && c.command.starts_with("SNMP ")
                    }
                    _ => {
                        return Err(at(&format!(
                            "via {via} is not one this build reads through"
                        )))
                    }
                };
                if !ok || self.api.is_some() {
                    return Err(at(&format!(
                        "{}: `{}` is not a read this build makes through {via}",
                        c.id, c.command
                    )));
                }
            } else if let Some(api) = &self.api {
                if api != "meraki" {
                    return Err(at(&format!("api {api} is not one this build queries")));
                }
                if !MERAKI_QUERIES.contains(&c.id.as_str()) || !c.command.starts_with("GET /") {
                    return Err(at(&format!(
                        "{} is not a Meraki query this build runs (a GET it knows by id)",
                        c.id
                    )));
                }
            } else if let Some(api) = &c.api {
                if !api.starts_with("/api/")
                    && !api.starts_with("/admin/API/mnt/")
                    && !api.starts_with("/ers/config/")
                    || api.chars().any(|ch| ch.is_whitespace() || ch.is_control())
                {
                    return Err(at(&format!(
                        "{}: `{api}` is not a manager's read path",
                        c.id
                    )));
                }
            } else if !corelens_catalog::allowlist::verdict(&line).is_ok() {
                return Err(at(&format!("`{}` is not a read-only command", c.command)));
            }
            crate::investigate::valid_classes(&c.on).map_err(|e| at(&format!("{}: {e}", c.id)))?;
            for t in &c.tables {
                for (field, pattern) in &t.capture {
                    let re = Regex::new(pattern)
                        .map_err(|e| at(&format!("{}: table {}: {e}", c.id, t.name)))?;
                    if !t.fields.contains_key(field) || re.captures_len() < 2 {
                        return Err(at(&format!(
                            "{}: table {} captures {field}, which must be one of its fields, with a pattern that has a group",
                            c.id, t.name
                        )));
                    }
                }
            }
            match &c.parser {
                Parser::Lines {
                    lines: LinesSpec { pattern, after },
                } => {
                    Regex::new(pattern).map_err(|e| at(&format!("{}: {e}", c.id)))?;
                    if let Some(a) = after {
                        Regex::new(a).map_err(|e| at(&format!("{}: {e}", c.id)))?;
                    }
                }
                Parser::Blocks {
                    blocks: BlocksSpec { start, fields },
                } => {
                    Regex::new(start).map_err(|e| at(&format!("{}: {e}", c.id)))?;
                    for p in fields.values() {
                        Regex::new(p).map_err(|e| at(&format!("{}: {e}", c.id)))?;
                    }
                }
                Parser::Reader { reader } => {
                    if crate::readers::read(reader, "").is_none() {
                        return Err(at(&format!("{}: no reader `{reader}`", c.id)));
                    }
                }
                Parser::Named(_) => {}
            }
        }
        let mut checks = std::collections::BTreeSet::new();
        for k in &self.checks {
            if !checks.insert(&k.id) {
                return Err(at(&format!("check id {} twice", k.id)));
            }
            if self.command(&k.command).is_none() {
                return Err(at(&format!(
                    "check {} reads command {}, which is not defined",
                    k.id, k.command
                )));
            }
            if let Some(w) = k.with.iter().find(|w| self.command(w).is_none()) {
                return Err(at(&format!(
                    "check {} reads command {w} with its own, which is not defined",
                    k.id
                )));
            }
            if let Rule::Text {
                pattern,
                either_way,
                ..
            } = &k.rule
            {
                let re = Regex::new(pattern).map_err(|e| at(&format!("{}: {e}", k.id)))?;
                for group in either_way.iter().flatten() {
                    if !re.capture_names().flatten().any(|n| n == group) {
                        return Err(at(&format!("{}: its pattern has no group {group}", k.id)));
                    }
                }
            }
            if let Some(f) = &k.fix {
                if self.fix(f).is_none() {
                    return Err(at(&format!(
                        "check {} names fix {f}, which is not defined",
                        k.id
                    )));
                }
            }
            for cond in rule_conditions(&k.rule) {
                if matches!(cond.op, Op::Matches | Op::NotMatches) {
                    let p = cond
                        .value
                        .as_ref()
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| at(&format!("{}: {:?} needs a pattern", k.id, cond.op)))?;
                    Regex::new(p).map_err(|e| at(&format!("{}: {e}", k.id)))?;
                }
                if matches!(
                    cond.op,
                    Op::PctGt | Op::PctLt | Op::PerHourGt | Op::PerHourNotGt | Op::GtField
                ) && cond.of.is_none()
                {
                    return Err(at(&format!("{}: {:?} needs `of`", k.id, cond.op)));
                }
            }
        }
        if let Some(d) = &self.drift {
            for id in std::iter::once(&d.running).chain(d.startup.iter()) {
                if self.command(id).is_none() {
                    return Err(at(&format!(
                        "drift reads command {id}, which is not defined"
                    )));
                }
            }
            for p in &d.ignore {
                Regex::new(p).map_err(|e| at(&format!("drift: {e}")))?;
            }
            if let Some(f) = &d.save_fix {
                if self.fix(f).is_none() {
                    return Err(at(&format!("drift names fix {f}, which is not defined")));
                }
            }
        }
        for f in &self.fixes {
            for line in f.commands.iter().chain(&f.verify) {
                for name in placeholders(line) {
                    if !f.params.contains_key(&name) {
                        return Err(at(&format!(
                            "fix {} uses {{{name}}} without declaring it",
                            f.id
                        )));
                    }
                }
            }
            for v in &f.verify {
                if !corelens_catalog::allowlist::verdict(&v.replace(['{', '}'], "")).is_ok() {
                    return Err(at(&format!("fix {}: verify `{v}` is not read-only", f.id)));
                }
            }
            if let Some(api) = f.api.as_ref().filter(|a| a.target != "meraki") {
                if !matches!(api.target.as_str(), "fmc" | "ise")
                    || !matches!(api.method.as_str(), "POST" | "PUT")
                    || !api.path.starts_with(API_FIX_PREFIX)
                    || !f.commands.is_empty()
                {
                    return Err(at(&format!("fix {}: an API fix is a POST or PUT under {API_FIX_PREFIX} to fmc or ise, and has no commands", f.id)));
                }
                // Only the playbook of a manager read over its own API has
                // such a fix: not a Meraki one, and not one typed on a device.
                if self.api.is_some() || !self.reads_over_api() {
                    return Err(at(&format!(
                        "fix {}: an fmc or ise fix belongs to that manager's own playbook",
                        f.id
                    )));
                }
                let mut strings = vec![api.path.clone()];
                if let Some(b) = &api.body {
                    json_strings_into(b, &mut strings);
                }
                for line in &strings {
                    for name in placeholders(line) {
                        if !f.params.contains_key(&name) {
                            return Err(at(&format!(
                                "fix {} uses {{{name}}} without declaring it",
                                f.id
                            )));
                        }
                    }
                }
                if api.deploy
                    && !(f.params.contains_key("device_id") && f.params.contains_key("domain"))
                {
                    return Err(at(&format!(
                        "fix {}: a deployment needs device_id and domain",
                        f.id
                    )));
                }
                continue;
            }
            if f.by_hand.is_some() {
                if !f.commands.is_empty() {
                    return Err(at(&format!("fix {} is by hand and has commands", f.id)));
                }
                continue;
            }
            if f.kind == FixKind::Change && f.commands.is_empty() {
                return Err(at(&format!("fix {} has no commands", f.id)));
            }
            if f.kind == FixKind::Api {
                if self.api.is_none() || !f.commands.is_empty() {
                    return Err(at(&format!(
                        "fix {} is an API fix, which only an API playbook has, with no commands",
                        f.id
                    )));
                }
                if let Some(a) = &f.api {
                    let path_ok =
                        a.path.starts_with("/networks/{") || a.path.starts_with("/devices/{");
                    if a.target != "meraki" || a.method != "PUT" || !path_ok {
                        return Err(at(&format!(
                            "fix {}: an API fix is a PUT to a Meraki network or device path",
                            f.id
                        )));
                    }
                    let mut used = placeholders(&a.path);
                    if let Some(b) = &a.body {
                        json_strings(b, &mut |s| used.extend(placeholders(s)));
                    }
                    for name in used {
                        if !f.params.contains_key(&name) {
                            return Err(at(&format!(
                                "fix {} uses {{{name}}} without declaring it",
                                f.id
                            )));
                        }
                    }
                }
            } else if f.api.is_some() {
                return Err(at(&format!(
                    "fix {} has an API call but is not an API fix",
                    f.id
                )));
            }
        }
        Ok(())
    }
}

pub fn rule_conditions(rule: &Rule) -> &[Condition] {
    match rule {
        Rule::Each { when } | Rule::None { when } | Rule::Text { when, .. } => when,
    }
}

/// Calls `f` with every string inside a JSON value.
pub fn json_strings(v: &serde_json::Value, f: &mut dyn FnMut(&str)) {
    match v {
        serde_json::Value::String(s) => f(s),
        serde_json::Value::Array(a) => a.iter().for_each(|x| json_strings(x, f)),
        serde_json::Value::Object(m) => m.values().for_each(|x| json_strings(x, f)),
        _ => {}
    }
}

/// The `{names}` a line uses.
pub fn placeholders(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}') else {
            break;
        };
        out.push(rest[start + 1..start + end].to_string());
        rest = &rest[start + end + 1..];
    }
    out
}

/// Every string inside a JSON value.
pub fn json_strings_into(v: &serde_json::Value, out: &mut Vec<String>) {
    json_strings(v, &mut |s| out.push(s.to_string()));
}
