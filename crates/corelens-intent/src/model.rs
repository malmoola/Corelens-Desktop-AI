//! What an assertion says, what a run is, and what a verdict carries.

use std::collections::BTreeMap;

use corelens_topology::{DeviceIn, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::expand::Representative;
use crate::expand::Endpoint;
use crate::path::Via;

/// The version of the assertions document this build writes and reads.
pub const VERSION: u32 = 1;

/// The project document's `assertions`: a version and the assertions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub version: u32,
    #[serde(default)]
    pub assertions: Vec<Assertion>,
}

impl Default for Document {
    fn default() -> Self {
        Document { version: VERSION, assertions: Vec::new() }
    }
}

impl Document {
    /// The document from its JSON. A document written by a newer build is
    /// refused rather than read wrongly. An assertion of a kind this build
    /// does not know is kept as [`Check::Unknown`] and judged unjudged, so
    /// one unknown kind leaves the rest readable.
    pub fn from_value(v: &Value) -> Result<Document, String> {
        let version = v.get("version").and_then(Value::as_u64).ok_or("The assertions carry no version.")?;
        if version > u64::from(VERSION) {
            return Err(format!("These assertions were written by a newer Corelens (version {version}); this one reads version {VERSION}."));
        }
        let mut assertions = Vec::new();
        for (i, a) in v.get("assertions").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
            assertions.push(Assertion::from_value(a).map_err(|e| format!("Assertion {}: {e}", i + 1))?);
        }
        Ok(Document { version: VERSION, assertions })
    }

    pub fn parse(text: &str) -> Result<Document, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("The assertions are not JSON: {e}"))?;
        Document::from_value(&v)
    }
}

/// One assertion: what is asserted, under an id the page gives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assertion {
    pub id: String,
    /// The engineer's own words for it, when they gave some.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub check: Check,
}

impl Assertion {
    /// One assertion from its JSON; an unknown kind is kept as such.
    pub fn from_value(v: &Value) -> Result<Assertion, String> {
        match serde_json::from_value::<Assertion>(v.clone()) {
            Ok(a) => Ok(a),
            Err(e) => {
                let kind = v.get("kind").and_then(Value::as_str).unwrap_or("");
                if !kind.is_empty() && !KINDS.contains(&kind) {
                    let id = v.get("id").and_then(Value::as_str).ok_or("it has no id")?.to_string();
                    let name = v.get("name").and_then(Value::as_str).map(str::to_string);
                    return Ok(Assertion { id, name, check: Check::Unknown { kind: kind.to_string() } });
                }
                Err(e.to_string())
            }
        }
    }
}

/// Every kind this build judges.
pub const KINDS: &[&str] = &["vlan_defined_where_carried", "trunk_ends_agree", "native_vlan_agrees", "no_half_duplex", "link_ends_agree", "fact", "reachable", "isolated", "only_through"];

/// What is asserted. A list of devices narrows a consistency kind to
/// those devices (and the links they are an end of); empty is the whole run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Check {
    /// Every VLAN a trunk names in its allowed list is defined on the
    /// switch the trunk is on.
    VlanDefinedWhereCarried {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        devices: Vec<String>,
    },
    /// Both ends of every trunk allow the same VLANs (of those both
    /// switches have): Diagnose's `x.trunk_vlan_mismatch`.
    TrunkEndsAgree {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        devices: Vec<String>,
    },
    /// Both ends of every trunk have the same native VLAN: Diagnose's
    /// `x.native_vlan_mismatch`.
    NativeVlanAgrees {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        devices: Vec<String>,
    },
    /// No port that is up runs half duplex.
    NoHalfDuplex {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        devices: Vec<String>,
    },
    /// Both ends of every link that is up agree on speed and duplex:
    /// Diagnose's `x.duplex_mismatch`.
    LinkEndsAgree {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        devices: Vec<String>,
    },
    /// How many rows of a run table match: `count` compares the number of
    /// rows of `table` (on `devices`, or every device) that meet every
    /// condition in `where`.
    Fact {
        table: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        devices: Vec<String>,
        #[serde(default, rename = "where", skip_serializing_if = "Vec::is_empty")]
        conditions: Vec<Condition>,
        count: Count,
    },
    /// Every representative of `from` reaches every representative of
    /// `to`: each branch of each trace is delivered.
    Reachable {
        from: Endpoint,
        to: Endpoint,
        /// The table to start in, when not the global one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vrf: Option<String>,
        /// `tcp`, `udp`, `icmp` or a number.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        protocol: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
    },
    /// No representative of `from` reaches any of `to`: each branch is
    /// denied by a firewall or dropped at a collected device.
    Isolated {
        from: Endpoint,
        to: Endpoint,
        /// The table to start in, when not the global one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vrf: Option<String>,
        /// `tcp`, `udp`, `icmp` or a number.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        protocol: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
    },
    /// Every delivered branch from `from` to `to`, equal-cost branches
    /// included, crosses `via`.
    OnlyThrough {
        from: Endpoint,
        to: Endpoint,
        /// The table to start in, when not the global one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vrf: Option<String>,
        /// `tcp`, `udp`, `icmp` or a number.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        protocol: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        via: Via,
    },
    /// A kind this build does not know: judged unjudged, so one unknown
    /// kind leaves the rest of a document readable. Never read from JSON
    /// as such, and never written.
    #[serde(skip)]
    Unknown { kind: String },
}

impl Check {
    /// The kind as the document writes it.
    pub fn kind(&self) -> &str {
        match self {
            Check::VlanDefinedWhereCarried { .. } => "vlan_defined_where_carried",
            Check::TrunkEndsAgree { .. } => "trunk_ends_agree",
            Check::NativeVlanAgrees { .. } => "native_vlan_agrees",
            Check::NoHalfDuplex { .. } => "no_half_duplex",
            Check::LinkEndsAgree { .. } => "link_ends_agree",
            Check::Fact { .. } => "fact",
            Check::Reachable { .. } => "reachable",
            Check::Isolated { .. } => "isolated",
            Check::OnlyThrough { .. } => "only_through",
            Check::Unknown { kind } => kind,
        }
    }

    /// The devices it is narrowed to; empty for the whole run.
    pub fn devices(&self) -> &[String] {
        match self {
            Check::VlanDefinedWhereCarried { devices }
            | Check::TrunkEndsAgree { devices }
            | Check::NativeVlanAgrees { devices }
            | Check::NoHalfDuplex { devices }
            | Check::LinkEndsAgree { devices }
            | Check::Fact { devices, .. } => devices,
            Check::Reachable { .. } | Check::Isolated { .. } | Check::OnlyThrough { .. } | Check::Unknown { .. } => &[],
        }
    }
}

/// One condition on a row: a column (or a value the row kept beside its
/// columns) compared with a value, case aside.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Condition {
    pub column: String,
    pub op: Match,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    Eq,
    Ne,
    Contains,
    /// The row gives the column a value.
    Present,
    /// The row gives the column no value.
    Absent,
}

/// A number of rows compared with `n`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Count {
    pub op: Compare,
    pub n: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Compare {
    pub fn holds(self, have: u64, n: u64) -> bool {
        match self {
            Compare::Eq => have == n,
            Compare::Ne => have != n,
            Compare::Lt => have < n,
            Compare::Le => have <= n,
            Compare::Gt => have > n,
            Compare::Ge => have >= n,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Compare::Eq => "exactly",
            Compare::Ne => "other than",
            Compare::Lt => "fewer than",
            Compare::Le => "at most",
            Compare::Gt => "more than",
            Compare::Ge => "at least",
        }
    }
}

// ------------------------------------------------------------ the run

/// How a run was opened: by a collection that asked the devices, or from
/// files imported later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunSource {
    #[default]
    Live,
    Import,
}

/// What a time on a cite means: this computer's clock when the reply
/// arrived, or, for a run read from files, when they were imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AtKind {
    Reply,
    Import,
}

/// Why a table holds what it does for one device of one run. The same
/// five states, and the same JSON, as the application's own coverage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "state")]
pub enum Coverage {
    Collected { rows: i64 },
    /// Asked, answered, and nothing in the answer.
    RanEmpty { command: String, at: Option<i64>, at_kind: AtKind },
    /// Asked and not answered: an error or a timeout.
    Failed { command: String, status: String, error: Option<String> },
    /// Not asked, and why.
    NotRun { command: Option<String>, status: String, reason: Option<String> },
    /// No command feeds this table on this device's platform.
    NotPlanned,
}

impl Coverage {
    /// The state in a sentence, for a reason a verdict gives.
    pub fn words(&self) -> String {
        match self {
            Coverage::Collected { rows } => format!("{rows} rows collected"),
            Coverage::RanEmpty { command, .. } => format!("none found by `{command}`"),
            Coverage::Failed { command, status, error } => match error {
                Some(e) if !e.is_empty() => format!("`{command}` failed ({status}: {e})"),
                _ => format!("`{command}` failed ({status})"),
            },
            Coverage::NotRun { command, status, reason } => {
                let what = command.as_deref().map(|c| format!("`{c}` was not run")).unwrap_or_else(|| "not run".into());
                match reason {
                    Some(r) if !r.is_empty() => format!("{what} ({status}: {r})"),
                    _ => format!("{what} ({status})"),
                }
            }
            Coverage::NotPlanned => "no command collects it on this platform".into(),
        }
    }
}

/// A collection run as the checks read it: its devices with their rows
/// (as the topology builder takes them, each row's command in its `_cmd`
/// column, its command log line in `_seq` and its row hash in `_h` among
/// the values kept beside the columns, where the caller has them), and why
/// each table a device holds no row of is empty.
#[derive(Debug, Clone, Default)]
pub struct Run {
    pub id: String,
    pub source: RunSource,
    /// When the run started, in ms since the epoch: for an import, the time
    /// every cite of it carries.
    pub started_ms: i64,
    pub devices: Vec<DeviceIn>,
    /// (device id, table) → why that device holds no row of that table.
    /// A pair left out reads as [`Coverage::NotPlanned`].
    pub coverage: BTreeMap<(String, String), Coverage>,
}

impl Run {
    pub fn at_kind(&self) -> AtKind {
        match self.source {
            RunSource::Live => AtKind::Reply,
            RunSource::Import => AtKind::Import,
        }
    }

    /// Why `table` holds what it does for the device `device_id`.
    pub fn coverage_of(&self, device_id: &str, table: &str) -> Coverage {
        let rows = self.devices.iter().find(|d| d.device_id == device_id).map(|d| d.rows(table).len()).unwrap_or(0);
        if rows > 0 {
            return Coverage::Collected { rows: rows as i64 };
        }
        self.coverage.get(&(device_id.to_string(), table.to_string())).cloned().unwrap_or(Coverage::NotPlanned)
    }

    /// Where one row of `device` came from.
    pub fn cite(&self, device: &DeviceIn, name: &str, table: &str, row: &Row) -> Cite {
        let seq = row.extra.get("_seq").and_then(Value::as_i64).filter(|s| *s > 0);
        let command = row.columns.get("_cmd").filter(|c| !c.trim().is_empty()).cloned().or_else(|| (!row.command.is_empty()).then(|| row.command.clone()));
        let at = match self.source {
            RunSource::Live => row.at,
            RunSource::Import => Some(self.started_ms),
        };
        let handle = row.extra.get("_h").and_then(Value::as_str).map(|h| format!("ev:{}/{}/{}/{}/{}", self.id, device.device_id, seq.unwrap_or(0), table, h));
        Cite {
            run: self.id.clone(),
            run_source: self.source,
            device: device.device_id.clone(),
            name: name.to_string(),
            table: table.to_string(),
            command,
            seq,
            at,
            at_kind: self.at_kind(),
            handle,
        }
    }
}

/// Where one fact came from: the run, the device, its table and row, the
/// command as sent, and when the reply arrived.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cite {
    pub run: String,
    pub run_source: RunSource,
    /// The device's id in the run.
    pub device: String,
    /// Its name, as the run knows it.
    pub name: String,
    pub table: String,
    pub command: Option<String>,
    /// The row's line in the device's command log.
    pub seq: Option<i64>,
    /// When the reply arrived (`reply`) or the files were imported
    /// (`import`), in ms since the epoch by this computer's clock.
    pub at: Option<i64>,
    pub at_kind: AtKind,
    /// The row's evidence handle, where the row carried its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
}

/// A device and table a verdict could not read, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    /// The device's id in the run.
    pub device: String,
    pub name: String,
    pub table: String,
    pub coverage: Coverage,
}

impl Gap {
    pub fn words(&self) -> String {
        format!("{} {}: {}", self.name, self.table, self.coverage.words())
    }
}

/// One thing found wrong, with the rows that show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    /// The device it is on, by name.
    pub device: String,
    pub says: String,
    pub cites: Vec<Cite>,
}

/// What an assertion came to over a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Verdict {
    /// It holds; `evidence` is what was read to say so.
    Pass { says: String, evidence: Vec<Cite> },
    /// It does not hold; each failure names where and cites what shows it.
    Fail { failures: Vec<Failure> },
    /// The run cannot say: `reason` in a sentence, and each table that was
    /// not there with its coverage state.
    Unjudged { reason: String, gaps: Vec<Gap> },
}

impl Verdict {
    pub fn is_pass(&self) -> bool {
        matches!(self, Verdict::Pass { .. })
    }
    pub fn is_fail(&self) -> bool {
        matches!(self, Verdict::Fail { .. })
    }
    pub fn is_unjudged(&self) -> bool {
        matches!(self, Verdict::Unjudged { .. })
    }

    /// Every cite the verdict rests on.
    pub fn cites(&self) -> Vec<&Cite> {
        match self {
            Verdict::Pass { evidence, .. } => evidence.iter().collect(),
            Verdict::Fail { failures } => failures.iter().flat_map(|f| &f.cites).collect(),
            Verdict::Unjudged { .. } => Vec::new(),
        }
    }
}

/// One assertion judged over one run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evaluated {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub kind: String,
    pub run: String,
    #[serde(flatten)]
    pub verdict: Verdict,
    /// Devices in scope whose tables this verdict could not read, and why:
    /// the verdict was reached over the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_judged: Vec<Gap>,
    /// For a path kind, what each endpoint was traced as.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub representatives: Vec<Representative>,
    /// What the verdict cannot see: the traces' warnings, and how many
    /// hosts stand for a prefix.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}
