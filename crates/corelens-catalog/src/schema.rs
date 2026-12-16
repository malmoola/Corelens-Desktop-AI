//! The shape of one catalog, as `resources/catalog/schema.json` describes it.
//! Unknown keys on a command or probe are an error, so a typo in a YAML
//! fails `cargo test` rather than silently doing nothing.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub vendor: String,
    pub os: String,
    pub name: String,
    #[serde(default)]
    pub ntc_platform: Option<String>,
    pub phase: u8,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub structured_output: Option<String>,
    /// `rust` once this OS's TextFSM parsing has been flipped to the
    /// Rust engine (zero shadow mismatches); absent means the sidecar parses.
    #[serde(default)]
    pub parser_engine: Option<String>,
    /// Which session engine carries this OS's sessions: `sidecar` (the
    /// Python sidecar) or `rust` (the Rust session engine). Absent, or any
    /// other word, is the sidecar. A person may choose the other per OS in
    /// Settings; this is the default the app ships.
    #[serde(default)]
    pub session_engine: Option<String>,
    /// Whether the Rust session engine's session for this OS has met
    /// hardware: `unverified` until a support capture from a real device
    /// has been collected through it, then `lab`. Kept apart from the
    /// commands' `verified:`, which says whether a reply's parser has met a
    /// capture, not whether this engine has logged in to such a device.
    #[serde(default)]
    pub session_verified: Option<String>,
    #[serde(default)]
    pub fingerprint: Option<Fingerprint>,
    pub session: Session,
    #[serde(default)]
    pub role_hint: Vec<RoleHint>,
    #[serde(default)]
    pub role_defaults: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub caps_probe: Vec<Probe>,
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub live_path: Vec<Command>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fingerprint {
    pub probe: String,
    pub match_regex: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoleHint {
    #[serde(rename = "match")]
    pub match_regex: String,
    pub role: String,
}

/// Prompt, privilege and paging behaviour. Only the fields the plan needs
/// are typed; the rest (`paging`, `contexts`, `banner`, …) is kept as YAML
/// for the sidecar, which reads it whole.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Session {
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub prompt_pattern: Option<String>,
    #[serde(default)]
    pub privilege_levels: BTreeMap<String, Privilege>,
    #[serde(default)]
    pub default_privilege: Option<String>,
    #[serde(default)]
    pub failed_when_contains: Vec<String>,
    #[serde(default)]
    pub on_open: Vec<String>,
    #[serde(default)]
    pub contexts: Option<Contexts>,
    /// Another form of the OS whose command line differs from this one
    /// (an FTD under the ASA catalog): its own session, opened when the
    /// device's answer to the fingerprint probe says it is that form.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<SessionVariant>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_yaml_ng::Value>,
}

/// One of a session's [`Session::variants`].
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SessionVariant {
    /// A pattern the device's answer to the fingerprint probe matches.
    pub when: String,
    /// The OS the session engine is told it is opening.
    pub os: String,
    #[serde(default)]
    pub source: Option<String>,
    pub session: Box<Session>,
}

impl Catalog {
    /// The engine this OS's sessions go through by default: `rust` only
    /// when the catalog says exactly that, `sidecar` otherwise.
    pub fn session_engine(&self) -> &'static str {
        if self.session_engine.as_deref() == Some("rust") {
            "rust"
        } else {
            "sidecar"
        }
    }

    /// Whether the Rust session engine has met a real device of this OS:
    /// only `session_verified: lab` says so.
    pub fn rust_session_met_hardware(&self) -> bool {
        self.session_verified.as_deref() == Some("lab")
    }

    /// The OS and the session to open on a device that answered the
    /// fingerprint probe with `version_text`: the first variant whose
    /// `when` matches it, otherwise the catalog's own. An empty answer (a
    /// run that started from a known OS) is the catalog's own.
    pub fn session_for(&self, version_text: &str) -> (&str, &Session) {
        for v in &self.session.variants {
            if regex::Regex::new(&format!("(?m){}", v.when)).is_ok_and(|r| r.is_match(version_text))
            {
                return (v.os.as_str(), &v.session);
            }
        }
        (self.os.as_str(), &self.session)
    }

    /// Whether `os` is this catalog's OS or one of its session variants'.
    pub fn answers_to(&self, os: &str) -> bool {
        self.os == os || self.session.variants.iter().any(|v| v.os == os)
    }

    /// [`Catalog::session_for`] as the session engines are given it: the
    /// OS, and the session block as JSON without its variants.
    pub fn session_spec_for(&self, version_text: &str) -> (String, serde_json::Value) {
        let (os, session) = self.session_for(version_text);
        Self::spec_of(os, session)
    }

    /// The session named `os` (the catalog's own or a variant's) as the
    /// engines are given it; the catalog's own for an OS it does not hold.
    pub fn session_spec_as(&self, os: &str) -> (String, serde_json::Value) {
        match self.session.variants.iter().find(|v| v.os == os) {
            Some(v) => Self::spec_of(&v.os, &v.session),
            None => Self::spec_of(&self.os, &self.session),
        }
    }

    /// Every refusal marker of the catalog's session and of its variants'.
    pub fn refusal_markers(&self) -> impl Iterator<Item = &str> {
        self.session
            .failed_when_contains
            .iter()
            .chain(
                self.session
                    .variants
                    .iter()
                    .flat_map(|v| v.session.failed_when_contains.iter()),
            )
            .map(String::as_str)
            .filter(|m| !m.is_empty())
    }

    fn spec_of(os: &str, session: &Session) -> (String, serde_json::Value) {
        let mut spec = serde_json::to_value(session).unwrap_or(serde_json::Value::Null);
        if let Some(o) = spec.as_object_mut() {
            o.remove("variants");
        }
        (os.to_string(), spec)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Privilege {
    pub pattern: String,
    #[serde(default)]
    pub escalate: Option<String>,
    #[serde(default)]
    pub escalate_auth: bool,
    #[serde(default)]
    pub escalate_prompt: Option<String>,
    #[serde(default)]
    pub previous: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

/// VDOM / vsys / ASA context switching: how to see whether the device has
/// them, how to list them, and the literal steps in and out.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Contexts {
    pub kind: String,
    pub detect: ContextProbe,
    #[serde(default)]
    pub list: Option<ContextProbe>,
    #[serde(default)]
    pub enter_global: Vec<String>,
    pub enter: Vec<String>,
    pub leave: Vec<String>,
    #[serde(default)]
    pub abort: Vec<String>,
    #[serde(default)]
    pub reprompt: bool,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ContextProbe {
    pub cmd: String,
    #[serde(rename = "match")]
    pub match_regex: String,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub id: String,
    pub cmd: String,
    #[serde(default)]
    pub gate: Option<String>,
    /// flag → multiline regex over the probe's output
    #[serde(default)]
    pub flags: BTreeMap<String, String>,
    #[serde(default)]
    pub parser: Option<String>,
    pub timeout: u32,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    pub cmd: String,
    pub gate: String,
    #[serde(default)]
    pub foreach: Option<String>,
    /// For a `foreach` over things the device itself lists
    /// ([`LISTED_KINDS`]): the id of the command whose reply lists them.
    /// Each row of that reply names one in `name`, and the command is sent
    /// once for each, the name in its placeholder.
    #[serde(default)]
    pub names_from: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    pub parser: String,
    #[serde(default)]
    pub also: Vec<String>,
    #[serde(default)]
    pub shadow: Option<String>,
    /// The same question in another form, sent when the reply to
    /// `cmd` read to nothing — refused, or not the form its reader knows —
    /// and read by the same parser. NVUE's `-o json`, then its table.
    #[serde(default)]
    pub fallback: Option<String>,
    #[serde(default)]
    pub api: Option<String>,
    /// For a `parser: api` command, how the reply to the same `cmd` is
    /// read when it is sent over SSH instead: a run that does not read
    /// the device through its API asks it there. Only an `api` command
    /// carries one.
    #[serde(default)]
    pub cli_parser: Option<String>,
    pub feeds: Vec<String>,
    #[serde(default)]
    pub weight: Option<Weight>,
    #[serde(default)]
    pub timeout: Option<u32>,
    pub verified: Verified,
    #[serde(default)]
    pub evidence: Option<String>,
    #[serde(default)]
    pub corelens_reader: bool,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub phase: Option<u8>,
}

impl Command {
    pub fn parser(&self) -> Result<Parser, String> {
        self.parser.parse()
    }
    /// The parser of the command as it is sent over SSH: an `api`
    /// command's `cli_parser` where it has one, otherwise its parser.
    pub fn ssh_parser(&self) -> &str {
        match (&*self.parser, &self.cli_parser) {
            ("api", Some(cli)) => cli,
            _ => &self.parser,
        }
    }
    pub fn weight(&self) -> Weight {
        self.weight.unwrap_or(Weight::Light)
    }
    pub fn timeout(&self) -> u32 {
        self.timeout.unwrap_or(match self.weight() {
            Weight::Light => 30,
            Weight::Heavy => 120,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Weight {
    Light,
    Heavy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verified {
    Lab,
    Docs,
    Unverified,
}

/// How a command's answer is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parser {
    /// An ntc-templates template by basename, under `resources/templates/ntc/`.
    TextFsm(String),
    /// The platform's own JSON (`| json`, eAPI, REST, `ip -j`).
    Json,
    /// The platform's own XML (`| display xml`, the PAN-OS XML API).
    Xml,
    /// Capability flags from line prefixes; no rows.
    Regex,
    /// Kept scrubbed, never parsed into rows.
    Raw,
    /// Answered by the API collector in Rust, never sent over SSH.
    Api,
    /// Sent and kept; nothing reads it yet (`verified: unverified`).
    None,
    /// A pyATS/genie parser, if one is ever needed (only for a named gap).
    Genie(String),
    /// One of Corelens's own readers in Rust (`corelens-collect/src/readers`),
    /// for output no template reads. The sidecar is sent `none`.
    Reader(String),
}

impl FromStr for Parser {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "json" => Parser::Json,
            "xml" => Parser::Xml,
            "regex" => Parser::Regex,
            "raw" => Parser::Raw,
            "api" => Parser::Api,
            "none" => Parser::None,
            other => {
                if let Some(t) = other.strip_prefix("textfsm:") {
                    Parser::TextFsm(t.to_string())
                } else if let Some(g) = other.strip_prefix("genie:") {
                    Parser::Genie(g.to_string())
                } else if let Some(r) = other.strip_prefix("reader:") {
                    Parser::Reader(r.to_string())
                } else {
                    return Err(format!("{other:?} is not a parser (textfsm:<name> | json | xml | regex | raw | api | none | genie:<name> | reader:<name>)"));
                }
            }
        })
    }
}

impl fmt::Display for Parser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Parser::TextFsm(t) => write!(f, "textfsm:{t}"),
            Parser::Json => f.write_str("json"),
            Parser::Xml => f.write_str("xml"),
            Parser::Regex => f.write_str("regex"),
            Parser::Raw => f.write_str("raw"),
            Parser::Api => f.write_str("api"),
            Parser::None => f.write_str("none"),
            Parser::Genie(g) => write!(f, "genie:{g}"),
            Parser::Reader(r) => write!(f, "reader:{r}"),
        }
    }
}

/// The tables the spec defines that a command may feed. The spec's `link`
/// and `l3_adjacency` are written by the topology builder, never by a
/// command — a command feeding them had its rows dropped by the store
pub const TABLES: &[&str] = &[
    "device",
    "interface",
    "ip_address",
    "neighbor",
    "mac_table",
    "arp",
    "vlan",
    "lag",
    "stp",
    "vrf",
    "route",
    "routing_neighbor",
    "fhrp",
    "policy_route",
    "nat_rule",
    "fw_zone",
    "fw_policy",
    "fw_binding",
    "fw_object",
    "tunnel",
    "trunk",
    "acl",
    "aaa_server",
    "ha_pair",
    "ap",
    "endpoint",
    "raw_config",
    "path_probe",
    // The forwarding table (CEF, `show forwarding`, Junos's
    // forwarding-table, a kernel's routes), which the path builder walks
    // in preference to the RIB.
    "fib",
    // What is plugged into the ports: the power each port gives, how each
    // device authenticated (802.1X, MAB), and what a switch's device sensor
    // heard a device say about itself (DHCP host name and vendor class,
    // CDP/LLDP), read for the connected-devices list.
    "poe",
    "port_auth",
    "endpoint_profile",
];

/// The `foreach` kinds a device fills by listing the things itself in the
/// reply to another command (`names_from`): a firewall's NICs. Such a name
/// is a word put into the command, never a context the session enters.
pub const LISTED_KINDS: &[&str] = &["nic", "aggregate"];

/// Every word a command's `foreach` may be.
pub const FOREACH_KINDS: &[&str] = &[
    "vrf",
    "vdom",
    "vsys",
    "context",
    "instance",
    "radius_server",
    "tacacs_server",
    "nic",
    "aggregate",
];

/// The capability flags the spec defines, plus the few the catalogs needed.
pub const FLAGS: &[&str] = &[
    "switching",
    "routing",
    "vrf",
    "ospf",
    "eigrp",
    "bgp",
    "isis",
    "rip",
    "fhrp",
    "pbr",
    "nat",
    "ipsec",
    "gre",
    "dmvpn",
    "sdwan",
    "mpls",
    "vxlan_evpn",
    "stack",
    "vss_svl",
    "vpc_mlag_vsx",
    "vpc",
    "ha",
    "fex",
    "cdp",
    "lldp",
    "wlc",
    "vdom",
    "vsys",
    "multi_context",
    "structured_output",
    "fortilink",
    "advanced_routing",
    "l2vpn",
    "fw_zone",
    "proxmox",
    // A switch whose ports give power, and one with 802.1X or MAB
    // configured: only these have sessions or power to list.
    "poe",
    "dot1x",
];
