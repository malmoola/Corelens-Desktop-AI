//! A firewall's policy in one model whatever the vendor.
//!
//! Read from one device's rows of a collection run: `fw_policy`,
//! `fw_object`, `fw_zone`, `fw_binding` and `nat_rule`. Each rule keeps the
//! row it was read from ([`Cite`]), its zones and the interfaces in them,
//! every address and service it names, both as written and as what the
//! objects resolve to, and what could not be resolved. What a vendor does
//! that no rule says (ASA security levels, PAN-OS's default rules,
//! FortiOS's policy 0) is a [`Concept`] with the rows that show it.
//!
//! Nothing is guessed. A name the tables do not define stays a name and is
//! listed as unresolved; an attribute of a rule the model has no place for
//! is kept as an [`Attribute`], so a translation can say it did not carry
//! it rather than drop it.

use std::collections::{BTreeMap, BTreeSet};

use corelens_path::firewall::{self, Kind};
use corelens_path::model::{items, object_class, Box_, ObjectClass, Prefix};
use corelens_topology::ifname::key;
use corelens_topology::{DeviceIn, Row};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The vendors whose policy is read. A PAN-OS run that did not read the
/// running configuration has no address or service objects, and a rule
/// naming one then lists it as unresolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Vendor {
    Asa,
    Fortios,
    Panos,
    Other,
}

impl Vendor {
    pub fn of(os: Option<&str>) -> Vendor {
        match os {
            Some("cisco_asa") | Some("cisco_ftd") => Vendor::Asa,
            Some("fortios") => Vendor::Fortios,
            Some("panos") => Vendor::Panos,
            _ => Vendor::Other,
        }
    }

    /// How the vendor is named to a person.
    pub fn label(self) -> &'static str {
        match self {
            Vendor::Asa => "Cisco ASA",
            Vendor::Fortios => "FortiOS",
            Vendor::Panos => "PAN-OS",
            Vendor::Other => "this platform",
        }
    }

    /// The kind the path builder reads a vendor's predefined service names under.
    pub fn kind(self) -> Kind {
        match self {
            Vendor::Asa => Kind::Asa,
            Vendor::Fortios => Kind::Forti,
            Vendor::Panos => Kind::Pan,
            Vendor::Other => Kind::Other,
        }
    }
}

/// Where a fact came from: the device, the table and the row's step, the
/// command as sent and its line in the command log, when its reply
/// arrived, and the row's hash. With the run's id these make the row's
/// evidence handle ([`Cite::handle`]).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cite {
    /// The device's id in the run.
    pub device: String,
    pub table: String,
    /// The catalog step that read the row.
    pub step: String,
    /// The command as it was sent, where the run's log has it.
    pub command: Option<String>,
    /// The row's line in the command log.
    pub seq: Option<i64>,
    /// When the reply arrived, in ms since the epoch, by Corelens's clock.
    pub at: Option<i64>,
    /// The first 12 hex digits of the SHA-256 of the row's columns and
    /// extra as canonical JSON, as the run's evidence handles hash a row.
    pub h12: String,
}

/// What a run's row carries beside its own columns: the command as sent,
/// its log line, and the hash its evidence handle names it by, which a run
/// read from the database keeps beside the row. Not part of the fact, so
/// not hashed and not a setting of the rule.
const CMD: &str = "_cmd";
const SEQ: &str = "_seq";
const HASH: &str = "_h";

impl Cite {
    pub fn of(device: &str, table: &str, r: &Row) -> Cite {
        let columns: serde_json::Map<String, Value> = r
            .columns
            .iter()
            .filter(|(k, _)| !k.starts_with('_'))
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        let extra: serde_json::Map<String, Value> = r
            .extra
            .iter()
            .filter(|(k, _)| k.as_str() != SEQ && k.as_str() != HASH)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut text = String::new();
        canonical(
            &serde_json::json!({ "columns": columns, "extra": extra }),
            &mut text,
        );
        let h12 = Sha256::digest(text.as_bytes())
            .iter()
            .take(6)
            .map(|b| format!("{b:02x}"))
            .collect();
        Cite {
            device: device.to_string(),
            table: table.to_string(),
            step: r.command.clone(),
            command: r.columns.get(CMD).cloned(),
            seq: r.extra.get(SEQ).and_then(Value::as_i64),
            at: r.at,
            h12,
        }
    }

    /// The row's evidence handle in run `run`: `ev:<run>/<device>/<seq>/<table>/<h12>`.
    pub fn handle(&self, run: &str) -> String {
        format!(
            "ev:{run}/{}/{}/{}/{}",
            self.device,
            self.seq.unwrap_or(0),
            self.table,
            self.h12
        )
    }
}

/// JSON with every object's keys in order and nulls left out: the form
/// the run's evidence handles hash.
fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, _)| k)
                .collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String((*k).clone()).to_string());
                out.push(':');
                canonical(&m[k.as_str()], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// One address a rule matches, as the objects resolve it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Addr {
    Any,
    /// A prefix, a host being a /32 or /128: `192.0.2.0/24`.
    Net {
        net: String,
    },
    Range {
        from: String,
        to: String,
    },
    Fqdn {
        name: String,
    },
    /// Something an address list holds that is no address: a MAC, a
    /// FortiGuard internet-service entry.
    Other {
        item: String,
        why: String,
    },
}

/// One service a rule matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Svc {
    Any,
    /// A protocol by number, and for TCP and UDP the destination ports.
    Proto {
        proto: u8,
        ports: Option<(u16, u16)>,
    },
    Other {
        item: String,
        why: String,
    },
}

/// An address as a rule writes it, and what it resolves to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddrRef {
    pub written: String,
    /// Whether `written` is an object's name rather than a literal.
    pub named: bool,
    pub resolved: Vec<Addr>,
    /// Names, `written` itself or a group's members, the tables do not define.
    pub unresolved: Vec<String>,
}

/// A service as a rule writes it, and what it resolves to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SvcRef {
    pub written: String,
    pub named: bool,
    pub resolved: Vec<Svc>,
    pub unresolved: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Allow,
    Deny,
    /// Any other word (`reset-both`, `ipsec`), as the device wrote it.
    Other(String),
}

impl Action {
    fn of(word: &str) -> Action {
        match word.trim().to_ascii_lowercase().as_str() {
            "permit" | "accept" | "allow" | "pass" => Action::Allow,
            "deny" | "drop" | "block" | "reject" => Action::Deny,
            w => Action::Other(w.to_string()),
        }
    }
}

/// Where a rule applies: the zones (or interfaces, where the vendor names
/// interfaces) as written, empty for any, and the interfaces in them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub zones: Vec<String>,
    pub interfaces: Vec<String>,
}

impl Side {
    pub fn any(&self) -> bool {
        self.zones.is_empty()
    }
}

/// The NAT a rule carries itself (FortiOS `set nat enable`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RuleNat {
    None,
    /// The source leaves as the egress interface's address.
    Interface,
    /// The source leaves as an address of the named pool.
    Pool {
        pool: String,
    },
}

/// What a vendor does that has no single rule, or a rule's feature that
/// some vendors lack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "concept")]
pub enum Concept {
    /// The rule matches applications (PAN-OS App-ID).
    AppId { applications: Vec<String> },
    /// The rule's destination is a FortiOS virtual IP: it allows the
    /// translated traffic.
    VipBound { vip: String },
    /// NAT of source and destination together (ASA manual NAT with a
    /// destination); `identity` when both translate to themselves.
    TwiceNat { identity: bool },
    /// The rule came from the FTD's FMC.
    FtdFromFmc,
    /// An ASA access list bound globally.
    GlobalPolicy { list: String },
    /// An ASA access list no `access-group` binds: something else uses it
    /// (a crypto map, NAT, a capture), which the tables do not say.
    NotApplied { list: String },
    /// An ASA access list bound outbound on an interface.
    Outbound { list: String, interface: String },
    /// ASA security levels: where no list is bound inbound, traffic goes to
    /// lower levels and not to higher ones.
    SecurityLevels {
        levels: Vec<(String, u8)>,
        unfiltered: Vec<String>,
    },
    /// ASA interfaces at one level, between which traffic is denied unless
    /// `same-security-traffic permit` is set, which the tables do not show.
    SameSecurity { level: u8, interfaces: Vec<String> },
    /// PAN-OS allows traffic within one zone that no rule matches.
    PanIntrazoneAllow,
    /// PAN-OS denies traffic between zones that no rule matches.
    PanInterzoneDeny,
    /// FortiOS denies what no policy allows (policy 0).
    FortiPolicyZero,
}

impl Concept {
    /// A short stable code for a report.
    pub fn code(&self) -> &'static str {
        match self {
            Concept::AppId { .. } => "app_id",
            Concept::VipBound { .. } => "vip_bound",
            Concept::TwiceNat { .. } => "twice_nat",
            Concept::FtdFromFmc => "ftd_from_fmc",
            Concept::GlobalPolicy { .. } => "global_policy",
            Concept::NotApplied { .. } => "not_applied",
            Concept::Outbound { .. } => "outbound_list",
            Concept::SecurityLevels { .. } => "security_levels",
            Concept::SameSecurity { .. } => "same_security",
            Concept::PanIntrazoneAllow => "pan_intrazone_allow",
            Concept::PanInterzoneDeny => "pan_interzone_deny",
            Concept::FortiPolicyZero => "fortios_policy_0",
        }
    }
}

/// A setting of a rule the model has no place for, as the device wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribute {
    pub key: String,
    pub value: String,
}

/// One rule, in the order the device evaluates it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// The rule's number: an access list's line, a FortiOS policy id, a
    /// PAN-OS rule's position.
    pub id: String,
    pub name: Option<String>,
    /// The ASA access list the line is in.
    pub list: Option<String>,
    pub cite: Cite,
    pub from: Side,
    pub to: Side,
    pub src: Vec<AddrRef>,
    pub dst: Vec<AddrRef>,
    pub services: Vec<SvcRef>,
    pub applications: Vec<String>,
    pub action: Action,
    pub enabled: bool,
    /// What the rule logs, as the vendor says it: ASA `log`, FortiOS
    /// `logtraffic`. `None` where the row does not say.
    pub log: Option<String>,
    pub nat: RuleNat,
    pub concepts: Vec<Concept>,
    pub attributes: Vec<Attribute>,
}

impl Rule {
    /// How the rule is named to a person.
    pub fn label(&self) -> String {
        match (&self.list, &self.name) {
            (Some(l), _) => format!("{l} line {}", self.id),
            (None, Some(n)) if n != &self.id => format!("{n} ({})", self.id),
            (None, Some(n)) => n.clone(),
            (None, None) => format!("rule {}", self.id),
        }
    }

    /// Every name the rule uses that the tables do not define.
    pub fn unresolved(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for u in self
            .src
            .iter()
            .chain(&self.dst)
            .flat_map(|a| &a.unresolved)
            .chain(self.services.iter().flat_map(|s| &s.unresolved))
        {
            if !out.contains(u) {
                out.push(u.clone());
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NatKind {
    /// Source translated one to one.
    Static,
    /// Source translated many to one or to a pool.
    Dynamic,
    /// Source translated to the egress interface's address.
    Interface,
    /// Destination translated (PAN-OS destination NAT).
    Destination,
    /// Source and destination together.
    Twice,
    /// A FortiOS virtual IP.
    Vip,
    /// A FortiOS IP pool, the addresses a policy's NAT uses.
    Pool,
    Other(String),
}

/// One NAT rule: in order, where the vendor orders them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Nat {
    pub id: String,
    pub name: Option<String>,
    pub kind: NatKind,
    /// ASA's NAT section: 1 manual, 2 object, 3 manual after-auto.
    pub section: Option<String>,
    /// Where the real (untranslated) side is, and where the mapped side is.
    pub real_if: Option<String>,
    pub mapped_if: Option<String>,
    pub orig_src: Option<AddrRef>,
    pub orig_dst: Option<AddrRef>,
    pub trans_src: Option<AddrRef>,
    pub trans_dst: Option<AddrRef>,
    pub service: Option<String>,
    pub concepts: Vec<Concept>,
    /// The rows it was read from: one per command that showed it.
    pub cites: Vec<Cite>,
}

impl Nat {
    pub fn label(&self) -> String {
        match (&self.name, &self.section) {
            (Some(n), _) if n != &self.id => format!("NAT {n} ({})", self.id),
            (_, Some(s)) => format!("NAT section {s} rule {}", self.id),
            _ => format!("NAT {}", self.id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    Address,
    Service,
}

impl ObjectKind {
    /// The kind of object a path-model class stands for.
    pub fn of(class: ObjectClass) -> ObjectKind {
        if class == ObjectClass::Service {
            ObjectKind::Service
        } else {
            ObjectKind::Address
        }
    }
}

/// An address or service object, or a group, as defined on the device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Object {
    pub name: String,
    pub kind: ObjectKind,
    /// Its members as written: literals and other objects' names.
    pub members: Vec<String>,
    /// A FortiOS FQDN address's name, or an ASA `fqdn` object's.
    pub fqdn: Option<String>,
    pub cites: Vec<Cite>,
}

/// A zone (an ASA `nameif`, a FortiOS zone or interface, a PAN-OS zone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Zone {
    pub name: String,
    pub interfaces: Vec<String>,
    /// The ASA security level.
    pub security: Option<u8>,
    pub cite: Cite,
}

/// Where an ASA access list is applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub list: String,
    pub interface: Option<String>,
    /// `in`, `out` or `global`.
    pub direction: String,
    pub cite: Cite,
}

/// What the vendor does beyond its rules, with the rows that show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Implicit {
    pub concept: Concept,
    pub detail: String,
    pub cites: Vec<Cite>,
}

/// A row read that is not part of the policy, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub cite: Cite,
    pub why: String,
}

/// One name the tables do not define, and the rules that use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unresolved {
    pub name: String,
    pub rules: Vec<String>,
    pub cites: Vec<Cite>,
}

/// One firewall's policy.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicySet {
    /// The device's id in the run.
    pub device: String,
    /// Its name, as its own rows give it.
    pub name: String,
    pub vendor: Vendor,
    pub os: Option<String>,
    pub rules: Vec<Rule>,
    pub nat: Vec<Nat>,
    /// By kind and name: an address and a service may share a name.
    #[serde(serialize_with = "objects_as_list")]
    pub objects: BTreeMap<(ObjectKind, String), Object>,
    pub zones: Vec<Zone>,
    pub bindings: Vec<Binding>,
    pub implicit: Vec<Implicit>,
    /// `fw_policy` rows not read as rules: an FTD's compiled list beside
    /// the FMC's rules.
    pub skipped: Vec<Skipped>,
}

/// The objects as a list: each carries its own name and kind.
fn objects_as_list<S: serde::Serializer>(
    objects: &BTreeMap<(ObjectKind, String), Object>,
    s: S,
) -> Result<S::Ok, S::Error> {
    s.collect_seq(objects.values())
}

/// Every device of a run that holds a firewall policy, or is a firewall
/// platform, read into a policy set.
pub fn read_run(devices: &[DeviceIn]) -> Vec<PolicySet> {
    devices
        .iter()
        .filter(|d| !d.rows("fw_policy").is_empty() || Vendor::of(d.os.as_deref()) != Vendor::Other)
        .map(PolicySet::read)
        .collect()
}

fn col(r: &Row, c: &str) -> Option<String> {
    r.get(c)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            r.extra
                .get(c)
                .and_then(Value::as_str)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        })
}

fn extra_word(r: &Row, k: &str) -> Option<String> {
    match r.extra.get(k)? {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Null => None,
        v => Some(v.to_string()),
    }
}

fn push_unique(v: &mut Vec<String>, s: String) {
    if !v.contains(&s) {
        v.push(s);
    }
}

/// Whether an enabled-column value says the rule is on (absent is on).
fn enabled(v: Option<&str>) -> bool {
    match v.map(|s| s.trim().to_ascii_lowercase()) {
        None => true,
        Some(s) => {
            !(s.starts_with("disable")
                || s == "no"
                || s == "false"
                || s == "inactive"
                || s == "off")
        }
    }
}

impl PolicySet {
    /// One device's policy from its rows.
    pub fn read(d: &DeviceIn) -> PolicySet {
        let vendor = Vendor::of(d.os.as_deref());
        let b = Box_::of_device(d);
        let name = d
            .rows("device")
            .iter()
            .find_map(|r| col(r, "hostname").filter(|h| !h.eq_ignore_ascii_case("chassis")))
            .unwrap_or_else(|| d.prompt.trim_end_matches(['#', '>', '$', ' ']).to_string());
        let name = if name.is_empty() {
            d.device_id.clone()
        } else {
            name
        };
        let mut set = PolicySet {
            device: d.device_id.clone(),
            name,
            vendor,
            os: d.os.clone(),
            rules: Vec::new(),
            nat: Vec::new(),
            objects: BTreeMap::new(),
            zones: Vec::new(),
            bindings: Vec::new(),
            implicit: Vec::new(),
            skipped: Vec::new(),
        };
        set.read_objects(d, &b);
        set.read_zones(d);
        for r in d.rows("fw_binding") {
            let (Some(list), Some(direction)) = (col(r, "policy"), col(r, "direction")) else {
                continue;
            };
            set.bindings.push(Binding {
                list,
                interface: col(r, "interface"),
                direction: direction.to_ascii_lowercase(),
                cite: Cite::of(&d.device_id, "fw_binding", r),
            });
        }
        set.read_nat(d, &b);
        set.read_rules(d, &b);
        set.read_implicit();
        set
    }

    fn read_objects(&mut self, d: &DeviceIn, b: &Box_) {
        for r in d.rows("fw_object") {
            let Some(name) = col(r, "name") else { continue };
            let class = object_class(r);
            let kind = ObjectKind::of(class);
            let o = self
                .objects
                .entry((kind, name.clone()))
                .or_insert_with(|| Object {
                    name: name.clone(),
                    kind,
                    members: b.object(class, &name).cloned().unwrap_or_default(),
                    fqdn: None,
                    cites: Vec::new(),
                });
            if let Some(f) = col(r, "fqdn") {
                o.fqdn = Some(f);
            }
            o.cites.push(Cite::of(&d.device_id, "fw_object", r));
        }
    }

    fn read_zones(&mut self, d: &DeviceIn) {
        for r in d.rows("fw_zone") {
            let Some(name) = col(r, "name") else { continue };
            // An ASA lists the nameif beside its interface.
            let interfaces: Vec<String> = r
                .list("interfaces")
                .into_iter()
                .filter(|i| !i.eq_ignore_ascii_case(&name))
                .collect();
            let security = extra_word(r, "security").and_then(|v| v.parse::<u8>().ok());
            self.zones.push(Zone {
                name,
                interfaces,
                security,
                cite: Cite::of(&d.device_id, "fw_zone", r),
            });
        }
    }

    /// The object of this kind and name, as defined on the device.
    pub fn object(&self, kind: ObjectKind, name: &str) -> Option<&Object> {
        self.objects.get(&(kind, name.to_string()))
    }

    /// The interfaces a zone (or an interface named as one) holds.
    pub fn interfaces_of(&self, zone: &str) -> Vec<String> {
        match self
            .zones
            .iter()
            .find(|z| z.name == zone || key(&z.name) == key(zone))
        {
            Some(z) if !z.interfaces.is_empty() => z.interfaces.clone(),
            _ => vec![zone.to_string()],
        }
    }

    fn side(&self, zones: Vec<String>) -> Side {
        let zones: Vec<String> = zones.into_iter().filter(|z| !firewall::is_any(z)).collect();
        let mut interfaces = Vec::new();
        for z in &zones {
            for i in self.interfaces_of(z) {
                push_unique(&mut interfaces, i);
            }
        }
        Side { zones, interfaces }
    }

    fn read_rules(&mut self, d: &DeviceIn, b: &Box_) {
        let fmc = d
            .rows("fw_policy")
            .iter()
            .any(|r| r.command.starts_with("fmc_"));
        for r in d.rows("fw_policy") {
            let cite = Cite::of(&d.device_id, "fw_policy", r);
            if fmc && !r.command.starts_with("fmc_") {
                self.skipped.push(Skipped { cite, why: "the FTD's own access list is the FMC's rules compiled; the FMC's rules are read instead".into() });
                continue;
            }
            let id = col(r, "seq").unwrap_or_default();
            let mut concepts = Vec::new();
            let (list, from, to) = if self.vendor == Vendor::Asa && !fmc {
                let list = col(r, "name");
                let (from, to) = self.asa_sides(list.as_deref().unwrap_or(""), &mut concepts);
                (list, from, to)
            } else {
                (
                    None,
                    self.side(items(r, "src_zones")),
                    self.side(items(r, "dst_zones")),
                )
            };
            let name = if list.is_some() { None } else { col(r, "name") };
            let src_items =
                internet_service(r, "internet_service_src").unwrap_or_else(|| items(r, "src_addr"));
            let dst_items =
                internet_service(r, "internet_service").unwrap_or_else(|| items(r, "dst_addr"));
            let src = src_items.iter().map(|i| self.addr_ref(i, b)).collect();
            let dst: Vec<AddrRef> = dst_items
                .iter()
                .map(|i| self.vip_ref(i).unwrap_or_else(|| self.addr_ref(i, b)))
                .collect();
            let services = items(r, "services")
                .iter()
                .map(|i| self.svc_ref(i, b))
                .collect();
            let applications: Vec<String> = col(r, "applications")
                .map(|a| {
                    a.split(',')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty() && x != "any")
                        .collect()
                })
                .unwrap_or_default();
            if !applications.is_empty() {
                concepts.push(Concept::AppId {
                    applications: applications.clone(),
                });
            }
            if fmc {
                concepts.push(Concept::FtdFromFmc);
            }
            for a in &dst {
                if self.vip(&a.written).is_some() {
                    concepts.push(Concept::VipBound {
                        vip: a.written.clone(),
                    });
                }
            }
            let nat = match col(r, "nat").map(|v| enabled(Some(&v)) && !v.trim().is_empty()) {
                Some(true) => match col(r, "pool").filter(|p| p != "-") {
                    Some(pool) => RuleNat::Pool { pool },
                    None => RuleNat::Interface,
                },
                _ => RuleNat::None,
            };
            let (log, attributes) = self.settings(r);
            self.rules.push(Rule {
                id,
                name,
                list,
                cite,
                from,
                to,
                src,
                dst,
                services,
                applications,
                action: Action::of(&col(r, "action").unwrap_or_default()),
                enabled: enabled(r.get("enabled")),
                log,
                nat,
                concepts,
                attributes,
            });
        }
    }

    /// An ASA list's line: inbound on the interfaces `access-group` binds
    /// it to, outbound, global, or bound nowhere.
    fn asa_sides(&self, list: &str, concepts: &mut Vec<Concept>) -> (Side, Side) {
        let bound: Vec<&Binding> = self.bindings.iter().filter(|x| x.list == list).collect();
        if bound.is_empty() {
            concepts.push(Concept::NotApplied {
                list: list.to_string(),
            });
            return (Side::default(), Side::default());
        }
        let mut inbound = Vec::new();
        for x in &bound {
            match (x.direction.as_str(), &x.interface) {
                ("in", Some(i)) => push_unique(&mut inbound, i.clone()),
                ("out", Some(i)) => concepts.push(Concept::Outbound {
                    list: list.to_string(),
                    interface: i.clone(),
                }),
                ("global", _) => concepts.push(Concept::GlobalPolicy {
                    list: list.to_string(),
                }),
                _ => {}
            }
        }
        (self.side(inbound), Side::default())
    }

    /// The rule's log setting, and every other setting the model does not
    /// carry and whose value is not the vendor's neutral one.
    fn settings(&self, r: &Row) -> (Option<String>, Vec<Attribute>) {
        let mut log = None;
        let mut attrs = Vec::new();
        for (k, v) in &r.extra {
            let v = match v {
                Value::String(s) => s.trim().to_string(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let lower = v.to_ascii_lowercase();
            let neutral = match (self.vendor, k.as_str()) {
                (_, SEQ)
                | (_, HASH)
                | (_, "q_origin_key")
                | (_, "uuid")
                | (_, "policyid")
                | (_, "name") => true,
                (Vendor::Asa, "text") => {
                    if v.split_whitespace().any(|t| t == "log") {
                        log = Some("log".into());
                    } else {
                        log = Some("none".into());
                    }
                    true
                }
                (Vendor::Fortios, "logtraffic") => {
                    log = Some(lower.clone());
                    true
                }
                (Vendor::Fortios, "schedule") => lower == "always",
                (Vendor::Fortios, "status") => true,
                (Vendor::Fortios, "comments") | (Vendor::Fortios, "comment") => true,
                // Read into the rule's services and applications.
                (Vendor::Panos, "application_service") | (Vendor::Panos, "applications") => true,
                (Vendor::Panos, "terminal") => lower.is_empty() || lower == "yes",
                (Vendor::Panos, "type") => lower.is_empty() || lower == "universal",
                (Vendor::Panos, "icmp_unreachable") => lower.is_empty() || lower == "no",
                _ => {
                    lower.is_empty() || matches!(lower.as_str(), "any" | "none" | "[]" | "disable")
                }
            };
            if !neutral {
                attrs.push(Attribute {
                    key: k.clone(),
                    value: v,
                });
            }
        }
        (log, attrs)
    }

    /// The FortiOS virtual IP named `name`.
    pub fn vip(&self, name: &str) -> Option<&Nat> {
        self.nat
            .iter()
            .find(|n| n.kind == NatKind::Vip && (n.id == name || n.name.as_deref() == Some(name)))
    }

    /// A policy's destination that is a virtual IP: the policy allows the
    /// traffic the VIP translates, so it is the server's real address it
    /// lets through, as an ASA's list, which sees real addresses, would.
    fn vip_ref(&self, item: &str) -> Option<AddrRef> {
        let v = self.vip(item.trim())?;
        let real = v.trans_dst.as_ref()?;
        Some(AddrRef {
            written: item.trim().to_string(),
            named: true,
            resolved: real.resolved.clone(),
            unresolved: real.unresolved.clone(),
        })
    }

    /// An address item: literals as they are, names through the objects.
    fn addr_ref(&self, item: &str, b: &Box_) -> AddrRef {
        let item = item.trim();
        let named = b.object(ObjectClass::Address, item).is_some()
            || (literal_addr(item).is_none()
                && !item.starts_with("isdb:")
                && !item.starts_with("mac:"));
        let mut resolved = Vec::new();
        let mut unresolved = Vec::new();
        self.walk(item, ObjectClass::Address, b, 0, &mut |leaf, defined| {
            if let Some(f) = self
                .object(ObjectKind::Address, leaf)
                .and_then(|o| o.fqdn.clone())
            {
                resolved.push(Addr::Fqdn { name: f });
                return;
            }
            if defined {
                // An object with nothing in it that the tables could read.
                push_unique(&mut unresolved, leaf.to_string());
                return;
            }
            match literal_addr(leaf) {
                Some(a) => {
                    if !resolved.contains(&a) {
                        resolved.push(a)
                    }
                }
                None if leaf.starts_with("isdb:") => resolved.push(Addr::Other {
                    item: leaf.to_string(),
                    why: "a FortiGuard internet-service entry, whose addresses FortiGuard keeps"
                        .into(),
                }),
                None if leaf.starts_with("mac:") => resolved.push(Addr::Other {
                    item: leaf.to_string(),
                    why: "a MAC address".into(),
                }),
                None => push_unique(&mut unresolved, leaf.to_string()),
            }
        });
        AddrRef {
            written: item.to_string(),
            named,
            resolved,
            unresolved,
        }
    }

    fn svc_ref(&self, item: &str, b: &Box_) -> SvcRef {
        let item = item.trim();
        let kind = self.vendor.kind();
        let named = b.object(ObjectClass::Service, item).is_some()
            || firewall::predefined(kind, item).is_some()
            || (literal_svc(item).is_none() && !firewall::is_any(item));
        let mut resolved = Vec::new();
        let mut unresolved = Vec::new();
        self.walk(item, ObjectClass::Service, b, 0, &mut |leaf, defined| {
            if defined {
                push_unique(&mut unresolved, leaf.to_string());
                return;
            }
            if firewall::is_any(leaf)
                || leaf.eq_ignore_ascii_case("ip")
                || leaf.eq_ignore_ascii_case("all")
            {
                resolved.push(Svc::Any);
                return;
            }
            if let Some(list) = firewall::predefined(kind, leaf) {
                for (p, a, z) in list {
                    let ports = if *p == 1 { None } else { Some((*a, *z)) };
                    let s = Svc::Proto { proto: *p, ports };
                    if !resolved.contains(&s) {
                        resolved.push(s);
                    }
                }
                return;
            }
            match literal_svc(leaf) {
                Some(s) => {
                    if !resolved.contains(&s) {
                        resolved.push(s)
                    }
                }
                None => push_unique(&mut unresolved, leaf.to_string()),
            }
        });
        SvcRef {
            written: item.to_string(),
            named,
            resolved,
            unresolved,
        }
    }

    /// Each leaf an item stands for, through the objects: `defined` is
    /// true for an object the tables define with nothing in it.
    fn walk(
        &self,
        item: &str,
        class: ObjectClass,
        b: &Box_,
        depth: usize,
        f: &mut dyn FnMut(&str, bool),
    ) {
        match b.object(class, item) {
            Some(members) if depth < 8 && !members.is_empty() => {
                for m in members {
                    self.walk(m.trim(), class, b, depth + 1, f);
                }
            }
            Some(_) => f(
                item,
                self.object(ObjectKind::of(class), item)
                    .map(|o| o.fqdn.is_none())
                    .unwrap_or(true),
            ),
            None => f(item, false),
        }
    }

    fn read_nat(&mut self, d: &DeviceIn, b: &Box_) {
        let rows: Vec<&Row> = d
            .rows("nat_rule")
            .iter()
            .filter(|r| extra_word(r, "inactive").is_none())
            .collect();
        if self.vendor == Vendor::Asa {
            // `show nat` names the objects, `show nat detail` adds what
            // they are; one rule, both rows cited.
            let key_of = |r: &Row| {
                (
                    extra_word(r, "nat_section_number"),
                    col(r, "seq"),
                    col(r, "in_zone_if"),
                    col(r, "out_zone_if"),
                )
            };
            let mut order: Vec<AsaNatKey> = Vec::new();
            let mut by: BTreeMap<_, Vec<&Row>> = BTreeMap::new();
            for r in &rows {
                let k = key_of(r);
                if !order.contains(&k) {
                    order.push(k.clone());
                }
                by.entry(k).or_default().push(r);
            }
            for k in order {
                let group = &by[&k];
                let named = group
                    .iter()
                    .find(|r| r.command == "show_nat")
                    .or_else(|| group.first())
                    .copied()
                    .expect("a group has a row");
                let detail = group.iter().find(|r| r.command != named.command).copied();
                let word = |c: &str, real: &str| -> Option<String> {
                    // A detail row keeps the names it resolved in extra.
                    if named.command == "show_nat" {
                        col(named, c)
                    } else {
                        extra_word(named, real).or_else(|| col(named, c))
                    }
                };
                let orig_src = word("orig_src", "source_real");
                let trans_src = word("trans_src", "source_mapped");
                let orig_dst = word("orig_dst", "destination_real");
                let trans_dst = word("trans_dst", "destination_mapped");
                let section = k.0.clone();
                let ty = col(named, "type").unwrap_or_default().to_ascii_lowercase();
                let mut concepts = Vec::new();
                let kind = if orig_dst.is_some() {
                    concepts.push(Concept::TwiceNat {
                        identity: orig_src == trans_src && orig_dst == trans_dst,
                    });
                    NatKind::Twice
                } else if trans_src.as_deref() == Some("interface") {
                    NatKind::Interface
                } else if ty == "static" {
                    NatKind::Static
                } else if ty == "dynamic" {
                    NatKind::Dynamic
                } else {
                    NatKind::Other(ty)
                };
                let mut cites = vec![Cite::of(&d.device_id, "nat_rule", named)];
                if let Some(x) = detail {
                    cites.push(Cite::of(&d.device_id, "nat_rule", x));
                }
                let addr = |v: Option<String>| {
                    v.filter(|v| v != "interface").map(|v| self.addr_ref(&v, b))
                };
                self.nat.push(Nat {
                    id: k.1.clone().unwrap_or_default(),
                    name: None,
                    kind,
                    section,
                    real_if: k.2.clone(),
                    mapped_if: k.3.clone(),
                    orig_src: addr(orig_src),
                    orig_dst: addr(orig_dst),
                    trans_src: addr(trans_src),
                    trans_dst: addr(trans_dst),
                    service: col(named, "service"),
                    concepts,
                    cites,
                });
            }
            return;
        }
        for r in rows {
            let ty = col(r, "type").unwrap_or_default().to_ascii_lowercase();
            let translate = extra_word(r, "translate_to")
                .unwrap_or_default()
                .to_ascii_lowercase();
            let (orig_src, orig_dst, trans_src, trans_dst) = (
                col(r, "orig_src"),
                col(r, "orig_dst"),
                col(r, "trans_src"),
                col(r, "trans_dst"),
            );
            let kind = if ty.starts_with("vip") {
                NatKind::Vip
            } else if r.command.contains("ippool") {
                NatKind::Pool
            } else if trans_src.is_some() && trans_dst.is_some() {
                NatKind::Twice
            } else if trans_dst.is_some() {
                NatKind::Destination
            } else if translate.contains("static-ip") {
                NatKind::Static
            } else if trans_src
                .as_deref()
                .map(|t| b.ifaces.contains(&key(t)))
                .unwrap_or(false)
            {
                NatKind::Interface
            } else if trans_src.is_some() {
                NatKind::Dynamic
            } else {
                NatKind::Other(ty.clone())
            };
            let addr = |v: Option<String>| v.map(|v| self.addr_ref(&v, b));
            // Translated to the egress interface's address: the interface's
            // name, which no address object defines.
            let trans_src = if kind == NatKind::Interface {
                None
            } else {
                trans_src
            };
            let name = extra_word(r, "name").or_else(|| col(r, "seq"));
            let (real_if, mapped_if) = match kind {
                // A VIP's interface is where the mapped address arrives.
                NatKind::Vip => (None, col(r, "in_zone_if")),
                _ => (col(r, "in_zone_if"), col(r, "out_zone_if")),
            };
            self.nat.push(Nat {
                id: col(r, "seq").unwrap_or_default(),
                name,
                kind,
                section: None,
                real_if,
                mapped_if,
                orig_src: addr(orig_src),
                orig_dst: addr(orig_dst),
                trans_src: addr(trans_src),
                trans_dst: addr(trans_dst),
                service: col(r, "service"),
                concepts: Vec::new(),
                cites: vec![Cite::of(&d.device_id, "nat_rule", r)],
            });
        }
    }

    /// What the vendor does that no rule says.
    fn read_implicit(&mut self) {
        match self.vendor {
            Vendor::Asa
                if !self
                    .rules
                    .iter()
                    .any(|r| r.concepts.contains(&Concept::FtdFromFmc)) =>
            {
                let levels: Vec<(String, u8)> = self
                    .zones
                    .iter()
                    .filter_map(|z| z.security.map(|s| (z.name.clone(), s)))
                    .collect();
                if levels.is_empty() {
                    return;
                }
                let inbound: BTreeSet<String> = self
                    .bindings
                    .iter()
                    .filter(|x| x.direction == "in")
                    .filter_map(|x| x.interface.clone())
                    .collect();
                let global = self.bindings.iter().any(|x| x.direction == "global");
                let unfiltered: Vec<String> = if global {
                    Vec::new()
                } else {
                    levels
                        .iter()
                        .filter(|(n, _)| !inbound.contains(n))
                        .map(|(n, _)| n.clone())
                        .collect()
                };
                let cites: Vec<Cite> = self
                    .zones
                    .iter()
                    .filter(|z| z.security.is_some())
                    .map(|z| z.cite.clone())
                    .chain(self.bindings.iter().map(|x| x.cite.clone()))
                    .collect();
                let detail = if unfiltered.is_empty() {
                    "Every interface has a list bound inbound, so the lists decide; the levels decide where a list is removed.".to_string()
                } else {
                    let pairs: Vec<String> = unfiltered
                        .iter()
                        .map(|n| {
                            let me = levels.iter().find(|(x, _)| x == n).map(|(_, l)| *l).unwrap_or(0);
                            let lower: Vec<&str> = levels.iter().filter(|(_, l)| *l < me).map(|(x, _)| x.as_str()).collect();
                            if lower.is_empty() {
                                format!("{n} (level {me}) has no list inbound and no interface below it, so nothing arriving on it is allowed by level")
                            } else {
                                format!("{n} (level {me}) has no list inbound, so traffic arriving on it is allowed to {}", lower.join(", "))
                            }
                        })
                        .collect();
                    format!("{}.", pairs.join("; "))
                };
                self.implicit.push(Implicit {
                    concept: Concept::SecurityLevels {
                        levels: levels.clone(),
                        unfiltered,
                    },
                    detail,
                    cites,
                });
                let mut by_level: BTreeMap<u8, Vec<String>> = BTreeMap::new();
                for (n, l) in &levels {
                    by_level.entry(*l).or_default().push(n.clone());
                }
                for (level, names) in by_level.into_iter().filter(|(_, n)| n.len() > 1) {
                    let cites = self
                        .zones
                        .iter()
                        .filter(|z| names.contains(&z.name))
                        .map(|z| z.cite.clone())
                        .collect();
                    let detail = format!("{} are at security level {level}; traffic between them is denied unless `same-security-traffic permit inter-interface` is set, and whether it is was not collected.", names.join(" and "));
                    self.implicit.push(Implicit {
                        concept: Concept::SameSecurity {
                            level,
                            interfaces: names,
                        },
                        detail,
                        cites,
                    });
                }
            }
            Vendor::Fortios => {
                let cites = self
                    .rules
                    .last()
                    .map(|r| vec![r.cite.clone()])
                    .unwrap_or_default();
                self.implicit.push(Implicit {
                    concept: Concept::FortiPolicyZero,
                    detail: "What no policy allows is denied (policy 0).".into(),
                    cites,
                });
            }
            Vendor::Panos => {
                let cites = self
                    .rules
                    .last()
                    .map(|r| vec![r.cite.clone()])
                    .unwrap_or_default();
                self.implicit.push(Implicit { concept: Concept::PanIntrazoneAllow, detail: "Traffic within one zone that no rule matches is allowed (intrazone-default).".into(), cites: cites.clone() });
                self.implicit.push(Implicit {
                    concept: Concept::PanInterzoneDeny,
                    detail:
                        "Traffic between zones that no rule matches is denied (interzone-default)."
                            .into(),
                    cites,
                });
            }
            _ => {}
        }
    }

    /// Every name a rule or NAT rule uses that the tables do not define.
    pub fn unresolved(&self) -> Vec<Unresolved> {
        let mut out: Vec<Unresolved> = Vec::new();
        let mut note =
            |name: &str, who: String, cite: &Cite| match out.iter_mut().find(|u| u.name == name) {
                Some(u) => {
                    push_unique(&mut u.rules, who);
                    if !u.cites.contains(cite) {
                        u.cites.push(cite.clone());
                    }
                }
                None => out.push(Unresolved {
                    name: name.to_string(),
                    rules: vec![who],
                    cites: vec![cite.clone()],
                }),
            };
        for r in &self.rules {
            for u in r.unresolved() {
                note(&u, r.label(), &r.cite);
            }
        }
        for n in &self.nat {
            for a in [&n.orig_src, &n.orig_dst, &n.trans_src, &n.trans_dst]
                .into_iter()
                .flatten()
            {
                for u in &a.unresolved {
                    for c in &n.cites {
                        note(u, n.label(), c);
                    }
                }
            }
        }
        out
    }
}

/// An ASA NAT rule's section, number, and real and mapped interfaces.
type AsaNatKey = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Whether an object row defines a service or an address: by its `kind`
/// (`service` or `service-group`, against `address` or `address-group`)
/// where the reader gave one, as the PAN-OS reader does for every object
/// of its one `show config running`; otherwise by the command that listed
/// it, as the ASA's and FortiOS's object commands name what they list.
/// The path model decides it, so both read an object as the same kind.
#[cfg(test)]
fn object_kind(r: &Row) -> ObjectKind {
    ObjectKind::of(object_class(r))
}

/// FortiOS internet-service entries used in place of addresses.
fn internet_service(r: &Row, field: &str) -> Option<Vec<String>> {
    let on = r
        .extra
        .get(field)
        .and_then(Value::as_str)
        .map(|v| v.trim().eq_ignore_ascii_case("enable"))
        .unwrap_or(false);
    if !on {
        return None;
    }
    let names = items(r, &format!("{field}_name"));
    Some(names.into_iter().map(|n| format!("isdb:{n}")).collect())
}

/// An address literal: `any`, a host, a prefix in any spelling, a range.
pub fn literal_addr(item: &str) -> Option<Addr> {
    let t = item.trim();
    if firewall::is_any(t) {
        return Some(Addr::Any);
    }
    let t = t.strip_prefix("host ").unwrap_or(t).trim();
    if let Some((a, z)) = t.split_once('-') {
        if let (Ok(a), Ok(z)) = (
            a.trim().parse::<std::net::IpAddr>(),
            z.trim().parse::<std::net::IpAddr>(),
        ) {
            return Some(Addr::Range {
                from: a.to_string(),
                to: z.to_string(),
            });
        }
    }
    let p = Prefix::parse(t)?;
    if p.is_default() && !p.v6 {
        return Some(Addr::Any);
    }
    Some(Addr::Net { net: p.to_string() })
}

/// A service literal: `tcp/443`, `udp/1000-2000`, a bare protocol.
pub fn literal_svc(item: &str) -> Option<Svc> {
    let t = item.trim();
    if firewall::is_any(t) || t.eq_ignore_ascii_case("ip") {
        return Some(Svc::Any);
    }
    if !t.is_empty()
        && (t.chars().all(|c| c.is_ascii_alphabetic()) || t.chars().all(|c| c.is_ascii_digit()))
    {
        if let Some(p) = firewall::proto_number(t) {
            return Some(Svc::Proto {
                proto: p,
                ports: None,
            });
        }
    }
    match firewall::port_form(t)? {
        (Some(p), a, z) => Some(Svc::Proto {
            proto: p,
            ports: Some((a, z)),
        }),
        (None, _, _) => Some(Svc::Other {
            item: t.to_string(),
            why: "a port with no protocol".into(),
        }),
    }
}

/// Whether a prefix string names one address.
pub fn is_host(net: &str) -> bool {
    Prefix::parse(net).map(|p| p.is_host()).unwrap_or(false)
}

/// A prefix as an address and a dotted mask (IPv4) or `/len` (IPv6).
pub fn dotted(net: &str) -> Option<(String, String)> {
    let p = Prefix::parse(net)?;
    if p.v6 {
        return Some((p.ip().to_string(), format!("/{}", p.len)));
    }
    let m = corelens_path::model::mask(p.len, false) as u32;
    Some((p.ip().to_string(), std::net::Ipv4Addr::from(m).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(command: &str, cols: &[(&str, &str)], extra: Value) -> Row {
        Row {
            command: command.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: extra.as_object().cloned().unwrap_or_default(),
            at: Some(1),
        }
    }

    #[test]
    fn a_cite_hashes_the_row_as_the_run_s_evidence_handle_does() {
        // The run's handle hashes `{"columns":…,"extra":…}` with sorted keys,
        // leaving out what the run adds beside the fact.
        let r = row(
            "show_x",
            &[("name", "A"), ("_cmd", "show x")],
            serde_json::json!({"_seq": 7, "k": "v"}),
        );
        let c = Cite::of("fw-1", "fw_policy", &r);
        let text = r#"{"columns":{"name":"A"},"extra":{"k":"v"}}"#;
        let want: String = Sha256::digest(text.as_bytes())
            .iter()
            .take(6)
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(c.h12, want);
        assert_eq!((c.command.as_deref(), c.seq), (Some("show x"), Some(7)));
        assert_eq!(
            c.handle("run-1"),
            format!("ev:run-1/fw-1/7/fw_policy/{want}")
        );
    }

    #[test]
    fn the_hash_a_run_keeps_beside_a_row_is_neither_hashed_nor_a_setting() {
        let plain = row(
            "show_firewall_policy",
            &[
                ("seq", "1"),
                ("src_zones", "lan"),
                ("dst_zones", "wan1"),
                ("src_addr", "all"),
                ("dst_addr", "all"),
                ("services", "ALL"),
                ("action", "accept"),
            ],
            serde_json::json!({"_seq": 3}),
        );
        let mut kept = plain.clone();
        let h = Cite::of("fgt", "fw_policy", &plain).h12;
        kept.extra.insert(HASH.into(), Value::String(h.clone()));
        assert_eq!(Cite::of("fgt", "fw_policy", &kept).h12, h);
        let d = DeviceIn {
            device_id: "fgt".into(),
            os: Some("fortios".into()),
            tables: [("fw_policy".to_string(), vec![kept])].into(),
            ..Default::default()
        };
        let set = PolicySet::read(&d);
        assert!(
            set.rules[0].attributes.is_empty(),
            "{:?}",
            set.rules[0].attributes
        );
        assert_eq!(set.rules[0].cite.h12, h);
    }

    #[test]
    fn literals_in_every_spelling() {
        assert_eq!(literal_addr("any4"), Some(Addr::Any));
        assert_eq!(literal_addr("0.0.0.0 0.0.0.0"), Some(Addr::Any));
        assert_eq!(
            literal_addr("host 192.0.2.1"),
            Some(Addr::Net {
                net: "192.0.2.1/32".into()
            })
        );
        assert_eq!(
            literal_addr("192.0.2.0 255.255.255.0"),
            Some(Addr::Net {
                net: "192.0.2.0/24".into()
            })
        );
        assert_eq!(
            literal_addr("192.0.2.1-192.0.2.9"),
            Some(Addr::Range {
                from: "192.0.2.1".into(),
                to: "192.0.2.9".into()
            })
        );
        assert_eq!(literal_addr("SITE-NET"), None);
        assert_eq!(
            literal_svc("tcp/443"),
            Some(Svc::Proto {
                proto: 6,
                ports: Some((443, 443))
            })
        );
        assert_eq!(
            literal_svc("udp/1812-1813"),
            Some(Svc::Proto {
                proto: 17,
                ports: Some((1812, 1813))
            })
        );
        assert_eq!(
            literal_svc("icmp"),
            Some(Svc::Proto {
                proto: 1,
                ports: None
            })
        );
        assert_eq!(literal_svc("ip"), Some(Svc::Any));
        assert!(matches!(literal_svc("443"), Some(Svc::Other { .. })));
        assert_eq!(
            dotted("10.50.0.0/16"),
            Some(("10.50.0.0".into(), "255.255.0.0".into()))
        );
    }

    /// A PAN-OS object row comes from `show config running`, whose name
    /// says nothing of services: its `kind` says which it is.
    #[test]
    fn an_object_s_kind_decides_before_its_command() {
        let pan = |kind: &str| {
            row(
                "show_config_running",
                &[("name", "X"), ("kind", kind)],
                Value::Null,
            )
        };
        assert_eq!(object_kind(&pan("service")), ObjectKind::Service);
        assert_eq!(object_kind(&pan("service-group")), ObjectKind::Service);
        assert_eq!(object_kind(&pan("address")), ObjectKind::Address);
        assert_eq!(object_kind(&pan("address-group")), ObjectKind::Address);
        // A row with no kind: the command that listed it.
        assert_eq!(
            object_kind(&row(
                "show_running_config_object_service",
                &[("name", "X")],
                Value::Null
            )),
            ObjectKind::Service
        );
        assert_eq!(
            object_kind(&row(
                "show_running_config_object_network",
                &[("name", "X")],
                Value::Null
            )),
            ObjectKind::Address
        );
        // A kind wins over a command that happens to say service.
        assert_eq!(
            object_kind(&row(
                "show_service_objects",
                &[("name", "X"), ("kind", "address")],
                Value::Null
            )),
            ObjectKind::Address
        );
    }

    /// A group whose member the tables do not define: the rest resolves,
    /// the member is listed, and the rule's name for it is kept.
    #[test]
    fn an_unresolved_member_is_listed_and_the_rest_resolves() {
        let d = DeviceIn {
            device_id: "fw".into(),
            os: Some("cisco_asa".into()),
            tables: [
                (
                    "fw_object".to_string(),
                    vec![
                        row(
                            "show_running_config_object_group_network",
                            &[("name", "G"), ("member", "A")],
                            Value::Null,
                        ),
                        row(
                            "show_running_config_object_group_network",
                            &[("name", "G"), ("member", "MISSING")],
                            Value::Null,
                        ),
                        row(
                            "show_running_config_object_network",
                            &[("name", "A"), ("host", "192.0.2.1")],
                            Value::Null,
                        ),
                    ],
                ),
                (
                    "fw_policy".to_string(),
                    vec![row(
                        "show_running_config_access_list",
                        &[
                            ("name", "L"),
                            ("seq", "1"),
                            ("action", "permit"),
                            ("src_addr", "G"),
                            ("dst_addr", "any"),
                            ("services", "NOPE"),
                        ],
                        Value::Null,
                    )],
                ),
                (
                    "fw_binding".to_string(),
                    vec![row(
                        "show_running_config_access_group",
                        &[
                            ("policy", "L"),
                            ("interface", "inside"),
                            ("direction", "in"),
                        ],
                        Value::Null,
                    )],
                ),
            ]
            .into(),
            ..Default::default()
        };
        let set = PolicySet::read(&d);
        let r = &set.rules[0];
        assert_eq!(
            r.src[0].resolved,
            vec![Addr::Net {
                net: "192.0.2.1/32".into()
            }]
        );
        assert_eq!(r.src[0].unresolved, vec!["MISSING".to_string()]);
        assert!(r.src[0].named);
        assert_eq!(r.services[0].unresolved, vec!["NOPE".to_string()]);
        assert_eq!(r.from.zones, vec!["inside".to_string()]);
        let u = set.unresolved();
        assert_eq!(
            u.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(),
            vec!["MISSING", "NOPE"]
        );
        assert_eq!(u[0].rules, vec!["L line 1".to_string()]);
    }
}
