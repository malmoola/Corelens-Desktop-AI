//! Diagnose network: a read-only sweep, judged by playbooks that are data.
//!
//! What to ask each platform and what in the answer is a problem lives in
//! `resources/diagnose/` — one playbook per platform, the analyses across
//! devices, the root causes — each versioned and each check proved on a
//! healthy and a broken recorded output (`resources/diagnose/fixtures/`).
//! This crate reads them and turns a run's captured outputs into a report:
//! findings, ranked causes with their evidence, what passed, what could not
//! be checked, the change since the last run, a path's first broken hop,
//! and a fix plan. It changes nothing and reaches nothing: Corelens asks
//! the devices (read-only, through the same allowlist as every other
//! command) and turns plan steps into proposals the engineer approves.

pub mod advisories;
pub mod analyses;
pub mod correlate;
pub mod host;
pub mod investigate;
pub mod model;
mod neighbour;
pub mod parse;
pub mod path;
pub mod plan;
pub mod playbook;
pub mod readers;
pub mod report;
mod rings;
pub mod rules;
pub mod specialists;
pub mod symptoms;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use model::{DeviceInput, DeviceResult, NotChecked, Passed, PathResult, Report, Scope, TopoLink};
use playbook::{Depth, Playbook};

/// The playbooks shipped with this build, read from `resources/diagnose`.
const PLAYBOOKS: &[(&str, &str)] = &[
    (
        "cisco_ios",
        include_str!("../../../resources/diagnose/cisco_ios.yaml"),
    ),
    (
        "cisco_nxos",
        include_str!("../../../resources/diagnose/cisco_nxos.yaml"),
    ),
    (
        "aruba_aoscx",
        include_str!("../../../resources/diagnose/aruba_aoscx.yaml"),
    ),
    (
        "juniper_junos",
        include_str!("../../../resources/diagnose/juniper_junos.yaml"),
    ),
    (
        "fortinet",
        include_str!("../../../resources/diagnose/fortinet.yaml"),
    ),
    (
        "paloalto_panos",
        include_str!("../../../resources/diagnose/paloalto_panos.yaml"),
    ),
    (
        "cisco_asa",
        include_str!("../../../resources/diagnose/cisco_asa.yaml"),
    ),
    (
        "meraki",
        include_str!("../../../resources/diagnose/meraki.yaml"),
    ),
    (
        "cisco_fmc",
        include_str!("../../../resources/diagnose/cisco_fmc.yaml"),
    ),
    (
        "cisco_ise",
        include_str!("../../../resources/diagnose/cisco_ise.yaml"),
    ),
    (
        "fortinet_fortiap",
        include_str!("../../../resources/diagnose/fortinet_fortiap.yaml"),
    ),
    (
        "fortinet_fortiswitch",
        include_str!("../../../resources/diagnose/fortinet_fortiswitch.yaml"),
    ),
    (
        "cisco_9800_ap",
        include_str!("../../../resources/diagnose/cisco_9800_ap.yaml"),
    ),
    (
        "cisco_aireos_ap",
        include_str!("../../../resources/diagnose/cisco_aireos_ap.yaml"),
    ),
    (
        "snmp",
        include_str!("../../../resources/diagnose/snmp.yaml"),
    ),
];
const ANALYSES: &str = include_str!("../../../resources/diagnose/analyses.yaml");
const CAUSES: &str = include_str!("../../../resources/diagnose/causes.yaml");

/// The vendors' security advisories the known-issue check matches.
const ADVISORIES: &str = include_str!("../../../resources/diagnose/advisories.yaml");

/// The domain specialists and the checks each owns.
const SPECIALISTS: &str = include_str!("../../../resources/diagnose/specialists.yaml");

/// How a complaint is read before it is matched to a symptom playbook.
const VOCABULARY: &str = include_str!("../../../resources/diagnose/vocabulary.yaml");

/// The symptom playbooks, read from `resources/diagnose/symptoms`.
const SYMPTOMS: &[(&str, &str)] = &[
    (
        "after-a-change",
        include_str!("../../../resources/diagnose/symptoms/after-a-change.yaml"),
    ),
    (
        "cannot-reach-server",
        include_str!("../../../resources/diagnose/symptoms/cannot-reach-server.yaml"),
    ),
    (
        "device-rebooted",
        include_str!("../../../resources/diagnose/symptoms/device-rebooted.yaml"),
    ),
    (
        "device-slow-to-manage",
        include_str!("../../../resources/diagnose/symptoms/device-slow-to-manage.yaml"),
    ),
    (
        "device-unmanageable",
        include_str!("../../../resources/diagnose/symptoms/device-unmanageable.yaml"),
    ),
    (
        "fabric-tenant-down",
        include_str!("../../../resources/diagnose/symptoms/fabric-tenant-down.yaml"),
    ),
    (
        "firewall-failover",
        include_str!("../../../resources/diagnose/symptoms/firewall-failover.yaml"),
    ),
    (
        "gateway-unstable",
        include_str!("../../../resources/diagnose/symptoms/gateway-unstable.yaml"),
    ),
    (
        "half-bandwidth",
        include_str!("../../../resources/diagnose/symptoms/half-bandwidth.yaml"),
    ),
    (
        "intermittent-drops",
        include_str!("../../../resources/diagnose/symptoms/intermittent-drops.yaml"),
    ),
    (
        "internet-down",
        include_str!("../../../resources/diagnose/symptoms/internet-down.yaml"),
    ),
    (
        "ip-conflict",
        include_str!("../../../resources/diagnose/symptoms/ip-conflict.yaml"),
    ),
    (
        "large-transfers-stall",
        include_str!("../../../resources/diagnose/symptoms/large-transfers-stall.yaml"),
    ),
    (
        "login-fails",
        include_str!("../../../resources/diagnose/symptoms/login-fails.yaml"),
    ),
    (
        "loop-storm",
        include_str!("../../../resources/diagnose/symptoms/loop-storm.yaml"),
    ),
    (
        "monitoring-alarms",
        include_str!("../../../resources/diagnose/symptoms/monitoring-alarms.yaml"),
    ),
    (
        "new-connections-fail",
        include_str!("../../../resources/diagnose/symptoms/new-connections-fail.yaml"),
    ),
    (
        "no-ip-address",
        include_str!("../../../resources/diagnose/symptoms/no-ip-address.yaml"),
    ),
    (
        "one-app-blocked",
        include_str!("../../../resources/diagnose/symptoms/one-app-blocked.yaml"),
    ),
    (
        "one-user-no-network",
        include_str!("../../../resources/diagnose/symptoms/one-user-no-network.yaml"),
    ),
    (
        "one-vlan-down",
        include_str!("../../../resources/diagnose/symptoms/one-vlan-down.yaml"),
    ),
    (
        "phones-no-power",
        include_str!("../../../resources/diagnose/symptoms/phones-no-power.yaml"),
    ),
    (
        "ping-works-tcp-fails",
        include_str!("../../../resources/diagnose/symptoms/ping-works-tcp-fails.yaml"),
    ),
    (
        "published-service-down",
        include_str!("../../../resources/diagnose/symptoms/published-service-down.yaml"),
    ),
    (
        "routing-neighbour-down",
        include_str!("../../../resources/diagnose/symptoms/routing-neighbour-down.yaml"),
    ),
    (
        "site-vpn-down",
        include_str!("../../../resources/diagnose/symptoms/site-vpn-down.yaml"),
    ),
    (
        "slow-network",
        include_str!("../../../resources/diagnose/symptoms/slow-network.yaml"),
    ),
    (
        "time-wrong",
        include_str!("../../../resources/diagnose/symptoms/time-wrong.yaml"),
    ),
    (
        "traffic-asymmetric",
        include_str!("../../../resources/diagnose/symptoms/traffic-asymmetric.yaml"),
    ),
    (
        "wifi-cannot-connect",
        include_str!("../../../resources/diagnose/symptoms/wifi-cannot-connect.yaml"),
    ),
];

pub struct Library {
    pub playbooks: Vec<Playbook>,
    pub analyses: analyses::Analyses,
    pub causes: correlate::Causes,
    pub symptoms: Vec<symptoms::SymptomPlaybook>,
    /// The symptom playbooks' words and the vocabulary, read once.
    pub symptom_matcher: symptoms::Matcher,
    pub advisories: advisories::Dataset,
    pub specialists: specialists::Specialists,
}

impl Library {
    /// Every check this playbook and the analyses have, by id: the ones a
    /// specialist can own.
    pub fn check_ids(&self, pb: &Playbook) -> Vec<String> {
        let mut ids: Vec<String> = pb.checks.iter().map(|c| c.id.clone()).collect();
        ids.extend(self.analyses.analyses.iter().map(|a| a.id.clone()));
        ids
    }

    /// The commands of one playbook that these specialists' checks read.
    pub fn commands_for_specialists(&self, pb: &Playbook, ids: &[String]) -> BTreeSet<String> {
        let mine: Vec<String> = self
            .check_ids(pb)
            .into_iter()
            .filter(|c| {
                self.specialists
                    .owner(c)
                    .is_some_and(|s| ids.contains(&s.id))
            })
            .collect();
        self.commands_for_checks(pb, mine.iter().map(String::as_str))
    }

    /// The commands of one playbook that these checks read, with the
    /// device's clock and version, which time rules and the known-issue
    /// check read.
    pub fn commands_for_checks<'c>(
        &self,
        pb: &Playbook,
        checks: impl IntoIterator<Item = &'c str>,
    ) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = ["clock", "version", "status", "system"]
            .iter()
            .filter(|id| pb.commands.iter().any(|c| c.id == **id))
            .map(|s| s.to_string())
            .collect();
        for check in checks {
            if let Some(c) = pb.checks.iter().find(|c| c.id == check) {
                out.insert(c.command.clone());
                out.extend(c.with.iter().cloned());
            } else if let Some(a) = self.analyses.get(check) {
                for cmd in &pb.commands {
                    if cmd
                        .tables
                        .iter()
                        .any(|t| a.needs.contains(&t.name) || a.with.contains(&t.name))
                    {
                        out.insert(cmd.id.clone());
                    }
                }
            }
            if check.starts_with("drift.") {
                if let Some(d) = &pb.drift {
                    out.insert(d.running.clone());
                    out.extend(d.startup.clone());
                }
            }
        }
        out
    }

    /// Reads and checks every file; the first error names the file.
    pub fn load() -> Result<Library, String> {
        let mut playbooks = Vec::new();
        for (name, text) in PLAYBOOKS {
            let pb: Playbook =
                serde_yaml_ng::from_str(text).map_err(|e| format!("{name}.yaml: {e}"))?;
            if pb.platform != *name {
                return Err(format!("{name}.yaml says it is {}", pb.platform));
            }
            pb.validate()?;
            playbooks.push(pb);
        }
        let analyses: analyses::Analyses =
            serde_yaml_ng::from_str(ANALYSES).map_err(|e| format!("analyses.yaml: {e}"))?;
        let causes: correlate::Causes =
            serde_yaml_ng::from_str(CAUSES).map_err(|e| format!("causes.yaml: {e}"))?;
        let mut symptom_books = Vec::new();
        for (name, text) in SYMPTOMS {
            let sp: symptoms::SymptomPlaybook =
                serde_yaml_ng::from_str(text).map_err(|e| format!("symptoms/{name}.yaml: {e}"))?;
            if sp.id != *name {
                return Err(format!("symptoms/{name}.yaml says it is {}", sp.id));
            }
            check_symptoms(&sp, &causes)?;
            symptom_books.push(sp);
        }
        let vocabulary: symptoms::Vocabulary =
            serde_yaml_ng::from_str(VOCABULARY).map_err(|e| format!("vocabulary.yaml: {e}"))?;
        let symptom_matcher = symptoms::Matcher::new(&vocabulary, &symptom_books)?;
        let advisories: advisories::Dataset =
            serde_yaml_ng::from_str(ADVISORIES).map_err(|e| format!("advisories.yaml: {e}"))?;
        for a in &advisories.advisories {
            if !a.url.starts_with("https://")
                || a.sources.is_empty()
                || a.affected.is_empty()
                || a.id.trim().is_empty()
            {
                return Err(format!("advisories.yaml: {} needs an id, an https link, its source records and at least one affected train", a.id));
            }
        }
        let specialists: specialists::Specialists =
            serde_yaml_ng::from_str(SPECIALISTS).map_err(|e| format!("specialists.yaml: {e}"))?;
        specialists.validate()?;
        let lib = Library {
            playbooks,
            analyses,
            causes,
            symptoms: symptom_books,
            symptom_matcher,
            advisories,
            specialists,
        };
        lib.check_references()?;
        Ok(lib)
    }

    /// This build's library. Its files are compiled in, and a test loads
    /// them, so this cannot fail in a build that passed its tests.
    pub fn embedded() -> &'static Library {
        static L: OnceLock<Library> = OnceLock::new();
        L.get_or_init(|| {
            Library::load().expect("the diagnose playbooks are checked by the crate's tests")
        })
    }

    /// The symptom playbook a complaint is best described by; none when no
    /// playbook matches it with confidence.
    pub fn symptom_for(&self, complaint: &str) -> Option<&symptoms::SymptomPlaybook> {
        let best = self.symptom_matcher.best(complaint)?;
        self.symptoms.iter().find(|s| s.id == best.playbook)
    }

    pub fn playbook(&self, platform: &str) -> Option<&Playbook> {
        self.playbooks.iter().find(|p| p.platform == platform)
    }

    fn known_check(&self, id: &str) -> bool {
        self.analyses.get(id).is_some()
            || self
                .playbooks
                .iter()
                .any(|p| p.checks.iter().any(|c| c.id == id))
    }

    fn check_references(&self) -> Result<(), String> {
        for a in &self.analyses.analyses {
            if let Some(fix) = &a.fix {
                if !self.playbooks.iter().any(|p| p.fix(fix).is_some()) {
                    return Err(format!(
                        "analyses.yaml: {} names fix {fix}, which no playbook has",
                        a.id
                    ));
                }
            }
        }
        for c in &self.causes.causes {
            if !self.known_check(&c.anchor) {
                return Err(format!(
                    "causes.yaml: {} is anchored on {}, which no playbook or analysis defines",
                    c.id, c.anchor
                ));
            }
            for e in c
                .explains
                .iter()
                .map(|e| &e.check)
                .chain(c.contradicted_by.iter().map(|x| &x.check))
                .chain(c.rules_out.iter().map(|r| &r.passed))
            {
                if !self.known_check(e) {
                    return Err(format!(
                        "causes.yaml: {} refers to {e}, which no playbook or analysis defines",
                        c.id
                    ));
                }
            }
            if let Some(f) = c.fix.as_deref().filter(|f| *f != "none") {
                if !self.playbooks.iter().any(|p| p.fix(f).is_some()) {
                    return Err(format!(
                        "causes.yaml: {} names fix {f}, which no playbook has",
                        c.id
                    ));
                }
            }
        }
        Ok(())
    }

    /// `platform@version` for each playbook.
    pub fn versions(&self) -> Vec<String> {
        self.playbooks
            .iter()
            .map(|p| format!("{}@{}", p.platform, p.version))
            .collect()
    }
}

/// A symptom playbook means what it says: every cause it considers exists,
/// every class it limits one to is a class, its words are lower case.
fn check_symptoms(
    sp: &symptoms::SymptomPlaybook,
    causes: &correlate::Causes,
) -> Result<(), String> {
    let name = &sp.id;
    for h in &sp.hypotheses {
        if !causes.causes.iter().any(|c| c.id == h.cause) {
            return Err(format!(
                "symptoms/{name}.yaml considers {}, which causes.yaml does not have",
                h.cause
            ));
        }
        investigate::valid_classes(&h.on)
            .map_err(|e| format!("symptoms/{name}.yaml: {}: {e}", h.cause))?;
    }
    if sp.words.iter().any(|w| w.chars().any(|c| c.is_uppercase())) {
        return Err(format!(
            "symptoms/{name}.yaml: its words are matched in lower case"
        ));
    }
    Ok(())
}

/// A path run's endpoints and the devices between them.
#[derive(Clone, Default)]
pub struct PathPlan {
    pub src: String,
    pub dst: String,
    pub chain: Vec<path::Step>,
    /// The other equal-cost paths between them, each as `chain` is.
    pub others: Vec<Vec<path::Step>>,
    /// The VLAN the source sits in, for a path that follows the drawn
    /// links: a modeled one names each step's own.
    pub vlan: path::StartVlan,
    /// The path is modeled over a collection run, which says where it stops.
    pub modeled: bool,
    /// Where each path stops short of the far end, `chain`'s first and then
    /// each of `others`; `None` for one that arrives.
    pub ends: Vec<Option<model::PathEnd>>,
    /// The endpoints the path never comes to, which the run did not ask,
    /// each with why.
    pub unasked: Vec<(String, String)>,
    /// What is not known of how an end is plugged in, as sentences.
    pub open_ends: Vec<String>,
    /// The ends that are hosts: what the run reads places them, or places
    /// them again where an earlier diagnosis has.
    pub hosts: Vec<host::HostEnd>,
}

impl PathPlan {
    /// The devices of the paths and the endpoints, each once, that are none
    /// of the devices the run asked, with why.
    fn left_out(&self, asked: &[DeviceInput]) -> BTreeMap<String, String> {
        let mut out: BTreeMap<String, String> = self.unasked.iter().cloned().collect();
        for step in self.chain.iter().chain(self.others.iter().flatten()) {
            if !asked.iter().any(|a| a.name == step.device) {
                out.entry(step.device.clone()).or_insert_with(|| {
                    "the diagram does not have it, or has no address for it".into()
                });
            }
        }
        out
    }
}

/// Where the modeled paths stop short, as findings, one for each device a
/// path stops at, and each path's end as this run leaves it. A device that
/// itself said just now that it drops the packet has said it already, and
/// better. A path lost on the way is a fault; one that could only not be
/// followed further is none, and is said as what is not known.
fn path_ends(
    lib: &Library,
    plan: &PathPlan,
    findings: &[model::Finding],
    passed_on: &BTreeMap<String, BTreeSet<String>>,
) -> (Vec<model::Finding>, Vec<Option<model::PathEnd>>) {
    let mut out: Vec<model::Finding> = Vec::new();
    let mut ends = plan.ends.clone();
    for end in ends.iter_mut().flatten() {
        // Asked now, the device does have a way on: what was collected is
        // older than what it does. Only of a route that was not there: a
        // device that denies the packet or sends it round in a loop has a
        // route all the same.
        let goes_on = end.kind == model::EndKind::NoRoute
            && passed_on
                .get(&end.device)
                .is_some_and(|p| p.contains("path.no_route") && p.contains("path.null_route"));
        if goes_on {
            end.kind = model::EndKind::Unknown;
            end.why.push_str(" when the network was collected, and asked now it does have a route there: collect the network again so that the path can be followed on");
        }
        let said = findings.iter().any(|f| {
            f.device == end.device
                && f.layer == playbook::Layer::Path
                && f.severity >= playbook::Severity::Critical
        });
        if said || out.iter().any(|f| f.device == end.device) {
            continue;
        }
        let fields: BTreeMap<String, String> = [
            ("src", plan.src.clone()),
            ("dst", plan.dst.clone()),
            ("why", end.why.clone()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let check = if end.kind == model::EndKind::Unknown {
            path::NOT_FOLLOWED
        } else {
            path::ENDS
        };
        let Some(mut f) = analyses::make(
            &lib.analyses,
            check,
            &end.device,
            fields,
            end.evidence.clone(),
        ) else {
            continue;
        };
        f.cited(end.cites.clone());
        if goes_on {
            f.severity = playbook::Severity::Warning;
        }
        out.push(f);
    }
    (out, ends)
}

/// Which reached devices are the two members of one HA pair: each names
/// the other among its cluster's members (the `ha_members` table), by host
/// name, a domain aside. Either naming the other makes them a pair.
fn ha_pairs(tables: &BTreeMap<String, analyses::DeviceTables>) -> correlate::Pairs {
    let short = |n: &str| {
        n.trim()
            .to_ascii_lowercase()
            .split('.')
            .next()
            .unwrap_or_default()
            .to_string()
    };
    let mut out = correlate::Pairs::new();
    for (device, t) in tables {
        for row in t.get("ha_members").map(Vec::as_slice).unwrap_or(&[]) {
            let member = short(row.get("member").map(String::as_str).unwrap_or(""));
            if member.is_empty() || member == short(device) {
                continue;
            }
            if let Some(peer) = tables.keys().find(|d| short(d) == member) {
                out.entry(device.clone()).or_default().insert(peer.clone());
                out.entry(peer.clone()).or_default().insert(device.clone());
            }
        }
    }
    out
}

/// How the devices of a run are joined, from what they and the diagram
/// say: what tells one fault seen from two places from two faults.
fn known(
    tables: &BTreeMap<String, analyses::DeviceTables>,
    input: &analyses::Input<'_>,
    devices: &[DeviceInput],
    read: BTreeMap<(String, String), usize>,
    open_rings: &BTreeMap<String, BTreeSet<correlate::Port>>,
) -> correlate::Known {
    // Every address a device says is its own: on its interfaces, and the
    // router ID its BGP summary heads with.
    static ROUTER_ID: OnceLock<regex::Regex> = OnceLock::new();
    let router_id = ROUTER_ID.get_or_init(|| {
        regex::Regex::new(r"(?mi)^BGP router identifier (\d+\.\d+\.\d+\.\d+)").expect("fixed")
    });
    let mut holds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut add = |address: &str, device: &str| {
        let address = address.split('/').next().unwrap_or("").trim();
        if address
            .parse::<std::net::IpAddr>()
            .is_ok_and(|a| !a.is_unspecified())
        {
            holds
                .entry(address.to_string())
                .or_default()
                .insert(device.to_string());
        }
    };
    let mut roots = BTreeMap::new();
    for (device, t) in tables {
        for table in ["ip_interfaces", "interfaces"] {
            for row in t.get(table).map(Vec::as_slice).unwrap_or(&[]) {
                if let Some(ip) = row.get("ip") {
                    add(ip, device);
                }
            }
        }
        for row in t.get("stp_root").map(Vec::as_slice).unwrap_or(&[]) {
            if let (Some(vlan), Some(root)) = (row.get("vlan"), row.get("root_id")) {
                roots.insert(
                    (device.to_lowercase(), analyses::vlan_key(vlan)),
                    root.to_ascii_lowercase(),
                );
            }
        }
    }
    for d in devices.iter().filter(|d| tables.contains_key(&d.name)) {
        for text in d.outputs.iter().filter_map(|o| o.text.as_deref()) {
            for c in router_id.captures_iter(text) {
                add(&c[1], &d.name);
            }
        }
    }
    let pairs = ha_pairs(tables);
    // One device's, or a pair's together.
    let one_owner = |on: &BTreeSet<String>| {
        on.iter().all(|a| {
            on.iter()
                .all(|b| a == b || pairs.get(a).is_some_and(|p| p.contains(b)))
        })
    };
    let links = correlate::Known::links_of(analyses::port_pairs(input));
    let rings = open_rings
        .iter()
        .map(|(id, ring)| (id.clone(), rings::reach(tables, &links, ring)))
        .collect();
    correlate::Known {
        links,
        rings,
        holders: holds.into_iter().filter(|(_, on)| one_owner(on)).collect(),
        read,
        roots,
        pairs,
    }
}

/// Everything one run was given.
pub struct Run<'a> {
    pub id: String,
    pub scope: Scope,
    pub depth: Depth,
    pub symptom: Option<String>,
    pub started_ms: i64,
    pub finished_ms: i64,
    pub cancelled: bool,
    pub devices: &'a [DeviceInput],
    pub links: &'a [TopoLink],
    pub previous: Option<&'a Report>,
    pub templates: Option<&'a parse::Templates>,
    pub redact: rules::Redact<'a>,
    pub path: Option<PathPlan>,
    /// Said in the path result: why there is none, what the probe saw.
    pub path_note: String,
    pub probe: Vec<String>,
    /// The engineer's saved patterns, as this project may see them.
    pub patterns: &'a [model::PatternIn],
    /// The specialists the run was focused on, when it was.
    pub specialists: Option<&'a [String]>,
    /// The run asked only what its hypotheses needed: a command never
    /// asked is not listed as missing.
    pub targeted: bool,
    /// The most commands any one device is asked over the run.
    pub budget: Option<usize>,
    /// What the online advisory sources said about each device's version,
    /// by device name, where the person approved asking them for this run.
    pub online_advisories: Option<&'a BTreeMap<String, advisories::Online>>,
    /// The newer release a device's own list named when it was last asked,
    /// by device name.
    pub newer_releases: Option<&'a BTreeMap<String, advisories::NewerRelease>>,
    /// What an earlier diagnosis or a collection run read of devices
    /// joined to this run's, by name. One this run read is not looked up.
    pub beside: Option<&'a BTreeMap<String, model::Beside>>,
}

/// The faults between a device this run read and one it did not, by what
/// was read of the second before: a trunk's two ends are compared only
/// where both are known. What the run's own devices show among themselves
/// is not repeated.
fn known_before(
    lib: &Library,
    run: &Run<'_>,
    tables: &BTreeMap<String, analyses::DeviceTables>,
    roles: &BTreeMap<String, String>,
) -> Vec<model::KnownBefore> {
    let Some(beside) = run.beside else {
        return Vec::new();
    };
    let beside: BTreeMap<&String, &model::Beside> = beside
        .iter()
        .filter(|(name, _)| !tables.contains_key(*name))
        .collect();
    if beside.is_empty() || tables.is_empty() {
        return Vec::new();
    }
    let mut now = tables.clone();
    let mut roles = roles.clone();
    for (name, b) in &beside {
        now.insert((*name).clone(), b.tables.clone());
        roles.insert((*name).clone(), b.role.clone());
    }
    analyses::settle_neighbour_ports(&mut now);
    let sources = BTreeMap::new();
    let judged = analyses::judge(
        &lib.analyses,
        &analyses::Input {
            now: &now,
            before: None,
            links: run.links,
            roles: &roles,
            sources: &sources,
            before_sources: None,
        },
    );
    let mut out: Vec<model::KnownBefore> = Vec::new();
    for f in judged.findings.iter().filter(|f| plan::configured(f)) {
        let Some(peer) = f.fields.get("peer") else {
            continue;
        };
        let (device, other) = if tables.contains_key(&f.device) {
            (&f.device, peer)
        } else {
            (peer, &f.device)
        };
        let Some((_, b)) = beside
            .get_key_value(other)
            .filter(|_| tables.contains_key(device))
        else {
            continue;
        };
        out.push(model::KnownBefore {
            device: device.clone(),
            beside: other.clone(),
            at_ms: b.at_ms,
            collected: b.collected,
            check: f.check.clone(),
            says: (run.redact)(&f.says),
        });
    }
    out
}

/// The running configuration against the startup one and the last
/// backup. Returns the findings and the drift checks that found nothing.
fn drift(
    lib: &Library,
    pb: &Playbook,
    d: &playbook::DriftSpec,
    dev: &DeviceInput,
    redact: rules::Redact<'_>,
) -> (Vec<model::Finding>, Vec<String>) {
    let ignore: Vec<regex::Regex> = d
        .ignore
        .iter()
        .filter_map(|p| regex::Regex::new(p).ok())
        .collect();
    let answer = |id: &str| {
        dev.outputs
            .iter()
            .find(|o| o.command_id == id)
            .filter(|o| o.text.as_deref().is_some_and(|t| !parse::refused(t)))
    };
    let cite = |o: &model::Output| model::Cite {
        device: dev.name.clone(),
        table: String::new(),
        command: o.command.clone(),
        at_ms: o.at_ms,
        ..Default::default()
    };
    let mut found = Vec::new();
    let mut ran = Vec::new();
    let Some(running) = answer(&d.running) else {
        return (found, ran);
    };
    let running_text = running.text.clone().unwrap_or_default();
    // Each line is redacted as the configuration line it is, before it is
    // marked: a redactor that knows `snmp-server community …` does not
    // know `+ snmp-server community …`.
    let add = |id: &str,
               fields: BTreeMap<String, String>,
               diff: Vec<(char, String)>,
               cites: Vec<model::Cite>,
               found: &mut Vec<model::Finding>| {
        let evidence = diff
            .iter()
            .take(12)
            .map(|(sign, l)| format!("{sign} {}", redact(l)))
            .collect();
        if let Some(mut f) = analyses::make(&lib.analyses, id, &dev.name, fields, evidence) {
            if id == "drift.unsaved" {
                f.fix = d.save_fix.clone();
            }
            f.cited(cites);
            found.push(f);
        }
    };
    if let Some(startup) = d.startup.as_deref().and_then(answer) {
        let diff = analyses::config_diff(
            startup.text.as_deref().unwrap_or_default(),
            &running_text,
            &ignore,
        );
        if diff.is_empty() {
            ran.push("drift.unsaved".to_string());
        } else {
            add(
                "drift.unsaved",
                [("lines".to_string(), diff.len().to_string())].into(),
                diff,
                vec![cite(running), cite(startup)],
                &mut found,
            );
        }
    }
    if let Some(stored) = &dev.stored {
        let diff = analyses::config_diff(&stored.text, &running_text, &ignore);
        if diff.is_empty() {
            ran.push("drift.since_backup".to_string());
        } else {
            // The backup is a file Corelens kept, not an answer: the
            // running configuration is what was asked.
            add(
                "drift.since_backup",
                [
                    ("lines".to_string(), diff.len().to_string()),
                    ("backup".to_string(), stored.name.clone()),
                ]
                .into(),
                diff,
                vec![cite(running)],
                &mut found,
            );
        }
    }
    let _ = pb;
    (found, ran)
}

/// The report for one run.
pub fn diagnose(lib: &Library, run: &Run<'_>) -> Report {
    let mut findings = Vec::new();
    let mut not_checked = Vec::new();
    let mut passed_by_check: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut passed_on: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut tables: BTreeMap<String, analyses::DeviceTables> = BTreeMap::new();
    let mut sources: BTreeMap<String, rules::Sources> = BTreeMap::new();
    let mut read = BTreeMap::new();
    let mut results = Vec::new();
    let mut roles = BTreeMap::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    // (Device, command as sent) → why its answer said nothing.
    let mut unread: BTreeMap<(String, String), String> = BTreeMap::new();
    for dev in run.devices {
        roles.insert(dev.name.clone(), dev.role.clone());
        let mut res = DeviceResult {
            name: dev.name.clone(),
            address: dev.address.clone(),
            platform: dev.platform.clone(),
            via: dev.via.clone(),
            ..Default::default()
        };
        if let Some(why) = &dev.unreachable {
            res.error = Some((run.redact)(why));
            not_checked.push(NotChecked {
                device: dev.name.clone(),
                check: "*".into(),
                why: (run.redact)(why),
                ..Default::default()
            });
            results.push(res);
            continue;
        }
        res.reached = true;
        res.commands_run = dev.outputs.iter().filter(|o| o.text.is_some()).count();
        res.commands_failed = dev.outputs.iter().filter(|o| o.text.is_none()).count();
        // Read under another device of the run (its manager's): judged
        // there, by that device's playbook.
        if dev.via.is_some() && dev.outputs.is_empty() {
            results.push(res);
            continue;
        }
        let Some(pb) = lib.playbook(&dev.platform) else {
            not_checked.push(NotChecked {
                device: dev.name.clone(),
                check: "*".into(),
                why: format!(
                    "Corelens has no diagnose playbook for its platform ({})",
                    if dev.platform.is_empty() {
                        "not identified"
                    } else {
                        &dev.platform
                    }
                ),
                ..Default::default()
            });
            results.push(res);
            continue;
        };
        used.insert(format!("{}@{}", pb.platform, pb.version));
        let eval = rules::evaluate(
            pb,
            dev,
            run.templates,
            run.depth,
            run.path.is_some(),
            run.targeted,
            run.redact,
        );
        findings.extend(eval.findings);
        for check in &pb.checks {
            if let (playbook::Rule::Each { .. }, Some(rows)) =
                (&check.rule, eval.rows.get(&check.command))
            {
                read.insert((check.id.clone(), dev.name.clone()), rows.len());
            }
        }
        // Known issues: the version the device itself reports, against the
        // published vulnerabilities this build carries, and nothing else.
        if let Some((command, field)) = advisories::version_source(&dev.platform) {
            let version = eval
                .rows
                .get(command)
                .and_then(|r| r.first())
                .map(|r| parse::text(r, field))
                .and_then(|t| advisories::version_in(&t));
            match version {
                Some(v) => {
                    // A newer release the device itself named, while it still
                    // runs the one it was compared with.
                    if let Some(n) = run
                        .newer_releases
                        .and_then(|m| m.get(&dev.name))
                        .filter(|n| advisories::compare(&n.running, &v) == std::cmp::Ordering::Equal)
                    {
                        let fields: BTreeMap<String, String> = [
                            ("version", v.clone()),
                            ("newest", n.newest.clone()),
                            ("means", n.means.clone()),
                            ("asked", n.asked.clone()),
                        ]
                        .into_iter()
                        .map(|(k, v)| (k.to_string(), v))
                        .collect();
                        let evidence = vec![format!("{} reports software {v}", dev.name), format!("its own list of releases, asked {}, names {}", n.asked, n.newest)];
                        findings.extend(analyses::make(&lib.analyses, "x.newer_release", &dev.name, fields, evidence));
                    }
                    let hits = advisories::affecting(&lib.advisories, &dev.platform, &v);
                    // What the online sources said, where the person approved
                    // them for this run: only for the version they were asked
                    // about, and only what the built-in list does not already say.
                    let online: Vec<&advisories::OnlineHit> = match run.online_advisories.and_then(|m| m.get(&dev.name)) {
                        Some(o) if advisories::compare(&o.version, &v) == std::cmp::Ordering::Equal => {
                            for why in &o.unchecked {
                                not_checked.push(NotChecked { device: dev.name.clone(), check: "x.known_advisory".into(), why: why.clone(), ..Default::default() });
                            }
                            o.hits
                                .iter()
                                .filter(|h| !hits.iter().any(|(a, _)| a.id == h.id || (!h.cves.is_empty() && h.cves.iter().all(|c| a.cves.contains(c)))))
                                .collect()
                        }
                        Some(o) => {
                            not_checked.push(NotChecked { device: dev.name.clone(), check: "x.known_advisory".into(), why: format!("the online sources were asked about version {}, but it reports {v}, so only the built-in list was used", o.version), ..Default::default() });
                            Vec::new()
                        }
                        None => Vec::new(),
                    };
                    if hits.is_empty() && online.is_empty() {
                        passed_on.entry(dev.name.clone()).or_default().insert("x.known_advisory".into());
                        passed_by_check.entry("x.known_advisory".into()).or_default().insert(dev.name.clone());
                    }
                    for h in online {
                        let fixed = if h.fixed.is_empty() { "no fixed release named".to_string() } else { h.fixed.join(", ") };
                        let mut condition = format!(" Source: {}.", h.source);
                        if h.exploited {
                            condition.push_str(" CISA lists it as exploited.");
                        }
                        if let Some(c) = &h.condition {
                            condition.push_str(&format!(" It applies only with: {}.", c.trim_end_matches('.')));
                        }
                        let fields: BTreeMap<String, String> = [
                            ("version", v.clone()),
                            ("advisory", if h.cves.is_empty() || (h.cves.len() == 1 && h.cves[0] == h.id) { h.id.clone() } else { format!("{} ({})", h.id, h.cves.join(", ")) }),
                            ("title", h.title.clone()),
                            ("severity_vendor", h.severity.clone()),
                            ("fixed", fixed.clone()),
                            ("condition", condition),
                            ("url", h.url.clone()),
                        ]
                        .into_iter()
                        .map(|(k, v)| (k.to_string(), v))
                        .collect();
                        let evidence = vec![format!("{} reports software {v}", dev.name), format!("{}: {} says {v} is affected, fixed in {fixed}", h.id, h.source), h.url.clone()];
                        if let Some(mut f) = analyses::make(&lib.analyses, "x.known_advisory", &dev.name, fields, evidence) {
                            f.cited(dev.outputs.iter().find(|o| o.command_id == command).map(|o| model::Cite { device: dev.name.clone(), table: String::new(), command: o.command.clone(), at_ms: o.at_ms, ..Default::default() }).into_iter().collect());
                            findings.push(f);
                        }
                    }
                    for (a, r) in hits {
                        let fields: BTreeMap<String, String> = [
                            ("version", v.clone()),
                            ("advisory", if a.cves.is_empty() || (a.cves.len() == 1 && a.cves[0] == a.id) { a.id.clone() } else { format!("{} ({})", a.id, a.cves.join(", ")) }),
                            ("title", a.title.clone()),
                            ("severity_vendor", a.severity.clone()),
                            ("fixed", r.fixed.clone().unwrap_or_else(|| "no fixed release named".into())),
                            ("condition", a.condition.clone().map(|c| format!(" It applies only with: {}.", c.trim_end_matches('.'))).unwrap_or_default()),
                            ("url", a.url.clone()),
                        ]
                        .into_iter()
                        .map(|(k, v)| (k.to_string(), v))
                        .collect();
                        let range = match (&r.from, &r.to) {
                            (Some(f), Some(t)) => format!("{f} to {t}"),
                            (Some(f), None) => format!("from {f}"),
                            _ => format!("train {}", r.train),
                        };
                        let evidence = vec![format!("{} reports software {v}", dev.name), format!("{}: {range} affected, fixed in {}", a.id, r.fixed.as_deref().unwrap_or("no release of this train")), a.url.clone()];
                        if let Some(mut f) = analyses::make(&lib.analyses, "x.known_advisory", &dev.name, fields, evidence) {
                            // The version is the device's own answer to the command that reports it.
                            f.cited(dev.outputs.iter().find(|o| o.command_id == command).map(|o| model::Cite { device: dev.name.clone(), table: String::new(), command: o.command.clone(), at_ms: o.at_ms, ..Default::default() }).into_iter().collect());
                            findings.push(f);
                        }
                    }
                }
                None => not_checked.push(NotChecked { device: dev.name.clone(), check: "x.known_advisory".into(), why: "its software version could not be read, so it was not matched against the advisories".into(), ..Default::default() }),
            }
        }
        if let Some(d) = &pb.drift {
            let (found, ran) = drift(lib, pb, d, dev, run.redact);
            findings.extend(found);
            for id in ran {
                passed_on
                    .entry(dev.name.clone())
                    .or_default()
                    .insert(id.clone());
                passed_by_check
                    .entry(id)
                    .or_default()
                    .insert(dev.name.clone());
            }
        }
        not_checked.extend(eval.not_checked);
        unread.extend(
            eval.unread
                .into_iter()
                .map(|(command, why)| ((dev.name.clone(), command), (run.redact)(&why))),
        );
        for p in eval.passed {
            passed_by_check
                .entry(p.clone())
                .or_default()
                .insert(dev.name.clone());
            passed_on.entry(dev.name.clone()).or_default().insert(p);
        }
        tables.insert(dev.name.clone(), eval.tables);
        sources.insert(dev.name.clone(), eval.sources);
        results.push(res);
    }
    analyses::settle_neighbour_ports(&mut tables);
    // Only the previous run's tables for devices also reached now are
    // compared: a device not reached this time has no "now".
    let before: Option<BTreeMap<String, analyses::DeviceTables>> =
        run.previous.map(|p| p.tables.clone());
    let input = analyses::Input {
        now: &tables,
        before: before.as_ref(),
        links: run.links,
        roles: &roles,
        sources: &sources,
        before_sources: run.previous.map(|p| (p.id.as_str(), &p.sources)),
    };
    let analyses::Judged {
        findings: cross,
        passed: ran,
        gaps,
        open_rings,
    } = analyses::judge(&lib.analyses, &input);
    findings.extend(cross);
    let ends = match &run.path {
        Some(p) => {
            let (found, ends) = path_ends(lib, p, &findings, &passed_on);
            findings.extend(found);
            ends
        }
        None => Vec::new(),
    };
    let known_before = known_before(lib, run, &tables, &roles);
    // Nothing was compared where nothing was read.
    for id in ran.into_iter().filter(|_| !tables.is_empty()) {
        passed_by_check
            .entry(id)
            .or_insert_with(|| tables.keys().cloned().collect());
    }
    findings.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then(a.device.cmp(&b.device))
            .then(a.check.cmp(&b.check))
    });
    let symptom_book = run.symptom.as_deref().and_then(|s| lib.symptom_for(s));
    // A run that asked only what its complaint needed says what an analysis
    // could not settle only where the complaint is about it.
    not_checked.extend(gaps.into_iter().filter(|g| {
        !run.targeted
            || symptom_book.is_some_and(|b| {
                b.hypotheses.iter().any(|h| {
                    lib.causes
                        .causes
                        .iter()
                        .any(|c| c.id == h.cause && c.anchor == g.check)
                })
            })
    }));
    // A saved pattern for this kind of complaint favours its cause too.
    let remembered: Vec<&model::PatternIn> = symptom_book
        .map(|b| run.patterns.iter().filter(|p| p.playbook == b.id).collect())
        .unwrap_or_default();
    let favoured: BTreeSet<String> = symptom_book
        .map(|b| {
            b.hypotheses
                .iter()
                .map(|h| h.cause.clone())
                .collect::<BTreeSet<String>>()
        })
        .unwrap_or_default()
        .into_iter()
        .chain(remembered.iter().map(|p| p.cause.clone()))
        .collect();
    let ranked = correlate::correlate(
        &lib.causes,
        &findings,
        &passed_on,
        run.symptom.as_deref(),
        &favoured,
        &known(&tables, &input, run.devices, read, &open_rings),
    );
    // What a cause reads as the network's design is information, whatever
    // the check alone would have called it.
    let by_design: BTreeSet<String> = ranked
        .iter()
        .filter(|r| {
            r.cause.severity == playbook::Severity::Info
                && r.anchor.severity > playbook::Severity::Info
        })
        .flat_map(|r| r.cause.findings.iter().cloned())
        .collect();
    for f in findings.iter_mut().filter(|f| by_design.contains(&f.id)) {
        f.severity = playbook::Severity::Info;
    }
    let platform_of: BTreeMap<String, String> = run
        .devices
        .iter()
        .map(|d| (d.name.clone(), d.platform.clone()))
        .collect();
    let mut plan = plan::build(&ranked, &|dev: &str| {
        platform_of.get(dev).and_then(|p| lib.playbook(p))
    });
    plan::hold_saves(&mut plan, &findings, &known_before);
    let mut passed = Vec::new();
    for (check, devices) in passed_by_check {
        let (title, layer, says) = if let Some(a) = lib.analyses.get(&check) {
            (a.title.clone(), a.layer, a.passed.clone())
        } else if let Some(c) = lib
            .playbooks
            .iter()
            .flat_map(|p| &p.checks)
            .find(|c| c.id == check)
        {
            (
                c.title.clone(),
                c.layer,
                c.passed.clone().unwrap_or_else(|| "nothing found".into()),
            )
        } else {
            continue;
        };
        passed.push(Passed {
            check,
            title,
            layer,
            devices: devices.into_iter().collect(),
            says,
        });
    }
    passed.sort_by(|a, b| a.layer.cmp(&b.layer).then(a.title.cmp(&b.title)));
    let left_out = run
        .path
        .as_ref()
        .map(|p| p.left_out(run.devices))
        .unwrap_or_default();
    not_checked.extend(left_out.iter().map(|(d, why)| NotChecked {
        device: d.clone(),
        check: "*".into(),
        why: format!("not asked: {why}"),
        ..Default::default()
    }));
    let mut plan_now = run.path.clone();
    let placed = plan_now
        .as_mut()
        .map(|p| {
            let read = host::Read {
                tables: &tables,
                sources: &sources,
                links: run.links,
            };
            host::settle(p, &read)
        })
        .unwrap_or_default();
    let path = plan_now.as_ref().map(|p| {
        let read = path::Read {
            tables: &tables,
            sources: &sources,
            findings: &findings,
            passed: &passed_on,
            unread: &left_out,
        };
        let mut r = path::walk(&p.chain, &read, p.vlan, &p.src, &p.dst);
        r.legs
            .extend(p.others.iter().map(|c| path::leg(c, &read, p.vlan)));
        for (leg, end) in r.legs.iter_mut().zip(&ends) {
            let Some(end) = end else { continue };
            let by_layer =
                |f: &&model::Finding| f.device == end.device && f.layer == playbook::Layer::Path;
            let id = findings
                .iter()
                .filter(by_layer)
                .find(|f| path::is_end(&f.check))
                .or_else(|| findings.iter().find(by_layer))
                .map(|f| f.id.clone())
                .unwrap_or_default();
            path::stop(leg, end, &id);
        }
        r.hops.clone_from(&r.legs[0].hops);
        r.first_break = r.legs[0].first_break;
        r.modeled = p.modeled;
        r.open_ends.clone_from(&p.open_ends);
        r.probe.clone_from(&run.probe);
        r.note = std::iter::once(run.path_note.as_str())
            .chain(placed.iter().map(String::as_str))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        r
    });
    let path = path.or_else(|| match &run.scope {
        Scope::Path { src, dst } => Some(PathResult {
            src: src.clone(),
            dst: dst.clone(),
            probe: run.probe.clone(),
            note: run.path_note.clone(),
            ..Default::default()
        }),
        _ => None,
    });
    for n in &mut not_checked {
        let id = n.check.split(" (").next().unwrap_or(&n.check);
        n.title = investigate::check_title(lib, id).unwrap_or_default();
    }
    let mut report = Report {
        id: run.id.clone(),
        scope: run.scope.clone(),
        depth: run.depth,
        symptom: run.symptom.clone(),
        started_ms: run.started_ms,
        finished_ms: run.finished_ms,
        cancelled: run.cancelled,
        summary: Vec::new(),
        devices: results,
        causes: ranked.into_iter().map(|r| r.cause).collect(),
        findings,
        passed,
        not_checked,
        plan,
        diff: None,
        path,
        playbooks: used.into_iter().collect(),
        tables: tables
            .into_iter()
            .map(|(d, t)| (d, t.into_iter().collect()))
            .collect(),
        sources,
        symptom_playbook: symptom_book.map(|b| format!("{}@{}", b.id, b.version)),
        hypotheses: Vec::new(),
        timeline: Vec::new(),
        seen_before: Vec::new(),
        specialists: Vec::new(),
        investigation: None,
        asked: {
            let mut asked = model::Asked::of(run.devices);
            for a in asked.iter_mut().filter(|a| a.error.is_none()) {
                a.error = unread.get(&(a.device.clone(), a.command.clone())).cloned();
            }
            asked
        },
        inside: None,
        known_before,
    };
    // What the symptom's playbook considered, and what became of each: ruled
    // out only where its check passed on every device reached that could
    // answer it.
    if symptom_book.is_some() {
        let chain: Vec<String> = run
            .path
            .as_ref()
            .map(|p| p.chain.iter().map(|s| s.device.clone()).collect())
            .unwrap_or_default();
        let lost = BTreeSet::new();
        report.hypotheses = investigate::hypotheses(&investigate::Ctx {
            lib,
            report: &report,
            devices: run.devices,
            links: run.links,
            symptom: run.symptom.as_deref().unwrap_or(""),
            chain: &chain,
            path: run.path.is_some(),
            specialists: run.specialists,
            budget: run.budget,
            lost: &lost,
        });
    }
    report.specialists = summarise_specialists(lib, &report, run.specialists);
    report.seen_before = remembered
        .iter()
        .map(|p| {
            let anchor = lib
                .causes
                .causes
                .iter()
                .find(|c| c.id == p.cause)
                .map(|c| c.anchor.as_str())
                .unwrap_or("");
            let title = lib
                .analyses
                .get(anchor)
                .map(|a| a.title.clone())
                .or_else(|| {
                    lib.playbooks
                        .iter()
                        .flat_map(|pb| &pb.checks)
                        .find(|c| c.id == anchor)
                        .map(|c| c.title.clone())
                })
                .unwrap_or_else(|| p.cause.replace('_', " "));
            model::SeenBefore {
                pattern: p.id,
                saved_ms: p.saved_ms,
                cause: p.cause.clone(),
                title,
                platform: p.platform.clone(),
                found_now: report
                    .causes
                    .iter()
                    .any(|c| c.id.split('|').next() == Some(p.cause.as_str())),
                same_project: p.same_project,
                symptom: if p.same_project {
                    p.symptom.clone()
                } else {
                    String::new()
                },
                commands: if p.same_project {
                    p.commands.clone()
                } else {
                    Vec::new()
                },
                run_id: if p.same_project {
                    p.run_id.clone()
                } else {
                    String::new()
                },
            }
        })
        .collect();
    let online = |device: &str| {
        run.online_advisories
            .is_some_and(|m| m.contains_key(device))
    };
    report.diff = run.previous.map(|p| report::diff(&report, p, &online));
    report.summary = report::summary(&report);
    report
}

/// What each specialist looked at and found in a report: the ones that
/// checked anything or were called on, in the file's order.
fn summarise_specialists(
    lib: &Library,
    report: &Report,
    focus: Option<&[String]>,
) -> Vec<model::SpecialistSummary> {
    let owner = |check: &str| lib.specialists.owner(check).map(|s| s.id.clone());
    let anchor_of = |cause: &str| {
        lib.causes
            .causes
            .iter()
            .find(|c| c.id == cause)
            .map(|c| c.anchor.clone())
    };
    let called: BTreeSet<String> = match focus {
        Some(ids) => ids.iter().cloned().collect(),
        None => report
            .hypotheses
            .iter()
            .filter_map(|h| anchor_of(&h.cause))
            .filter_map(|a| owner(&a))
            .collect(),
    };
    lib.specialists
        .specialists
        .iter()
        .map(|s| {
            let mine = |check: &str| owner(check).as_deref() == Some(s.id.as_str());
            let found: Vec<&model::Finding> =
                report.findings.iter().filter(|f| mine(&f.check)).collect();
            model::SpecialistSummary {
                id: s.id.clone(),
                title: s.title.clone(),
                called: called.contains(&s.id),
                passed: report.passed.iter().filter(|p| mine(&p.check)).count(),
                findings: found.len(),
                worst: found.iter().map(|f| f.severity).max(),
                not_checked: report.not_checked.iter().filter(|n| mine(&n.check)).count(),
                causes: report
                    .causes
                    .iter()
                    .filter(|c| {
                        c.id.split('|')
                            .next()
                            .and_then(anchor_of)
                            .is_some_and(|a| mine(&a))
                    })
                    .map(|c| c.title.clone())
                    .collect(),
            }
        })
        .filter(|s| s.called || s.passed + s.findings + s.not_checked > 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The address both members of an HA pair list is theirs together; one
    /// that two devices which are no pair list is nobody's.
    #[test]
    fn an_address_an_ha_pair_shares_is_held_by_both_members() {
        let row = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let lists = |address: &str, member: Option<&str>| -> analyses::DeviceTables {
            let mut t: analyses::DeviceTables = [(
                "ip_interfaces".to_string(),
                vec![row(&[("interface", "wan1"), ("ip", address)])],
            )]
            .into();
            if let Some(m) = member {
                t.insert("ha_members".into(), vec![row(&[("member", m)])]);
            }
            t
        };
        let now: BTreeMap<String, analyses::DeviceTables> = [
            ("FGT-1".to_string(), lists("203.0.113.1/24", Some("FGT-2"))),
            ("FGT-2".to_string(), lists("203.0.113.1/24", None)),
            ("R-A".to_string(), lists("192.0.2.9/24", None)),
            ("R-B".to_string(), lists("192.0.2.9/24", None)),
        ]
        .into();
        let input = analyses::Input {
            now: &now,
            before: None,
            links: &[],
            roles: &BTreeMap::new(),
            sources: &BTreeMap::new(),
            before_sources: None,
        };
        let k = known(&now, &input, &[], BTreeMap::new(), &BTreeMap::new());
        let held: Vec<(&str, Vec<&str>)> = k
            .holders
            .iter()
            .map(|(a, on)| (a.as_str(), on.iter().map(String::as_str).collect()))
            .collect();
        assert_eq!(held, [("203.0.113.1", vec!["FGT-1", "FGT-2"])]);
    }

    /// Every file in `resources/diagnose/symptoms` is compiled in, and
    /// there are at least 25.
    /// Every table an analysis says it reads is one some playbook fills,
    /// and every analysis but the per-device ones says what it reads.
    #[test]
    fn every_analysis_names_tables_a_playbook_fills() {
        let lib = super::Library::load().unwrap();
        let filled: std::collections::BTreeSet<&str> = lib
            .playbooks
            .iter()
            .flat_map(|p| &p.commands)
            .flat_map(|c| &c.tables)
            .map(|t| t.name.as_str())
            .collect();
        for a in &lib.analyses.analyses {
            // Read from a configuration, a version or a modeled path.
            if a.id == "x.known_advisory"
                || a.id == "x.newer_release"
                || super::path::is_end(&a.id)
                || a.id.starts_with("drift.")
            {
                continue;
            }
            assert!(!a.needs.is_empty(), "{} names no tables", a.id);
            for t in a.needs.iter().chain(&a.with) {
                assert!(
                    filled.contains(t.as_str()),
                    "{}: no playbook fills {t}",
                    a.id
                );
            }
        }
    }

    #[test]
    fn every_symptom_playbook_file_is_shipped() {
        let dir = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/diagnose/symptoms"
        ));
        let mut on_disk: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".yaml"))
            .map(|n| n.trim_end_matches(".yaml").to_string())
            .collect();
        on_disk.sort();
        let shipped: Vec<String> = super::SYMPTOMS.iter().map(|(n, _)| n.to_string()).collect();
        assert_eq!(on_disk, shipped);
        assert!(shipped.len() >= 25, "{}", shipped.len());
    }

    #[test]
    fn the_shipped_library_loads_and_every_reference_resolves() {
        let lib = super::Library::load().unwrap();
        assert_eq!(lib.playbooks.len(), super::PLAYBOOKS.len());
    }

    /// A class a command or a hypothesis is limited to must be one the
    /// investigation knows; the shipped files use only those.
    #[test]
    fn an_unknown_device_class_is_refused() {
        let lib = super::Library::load().unwrap();
        let ios = super::PLAYBOOKS
            .iter()
            .find(|(n, _)| *n == "cisco_ios")
            .unwrap()
            .1;
        let wrong = ios.replace("on: [wireless_controller]", "on: [access_point]");
        assert_ne!(wrong, ios, "the IOS playbook limits a command to a class");
        let pb: crate::playbook::Playbook = serde_yaml_ng::from_str(&wrong).unwrap();
        let err = pb.validate().unwrap_err();
        assert!(err.contains("access_point is not a device class"), "{err}");
        let mut book = lib
            .symptoms
            .iter()
            .find(|b| b.id == "wifi-cannot-connect")
            .unwrap()
            .clone();
        assert!(book
            .hypotheses
            .iter()
            .any(|h| h.on == ["wireless_controller"]));
        assert!(super::check_symptoms(&book, &lib.causes).is_ok());
        book.hypotheses[0].on = vec!["controller".into()];
        let err = super::check_symptoms(&book, &lib.causes).unwrap_err();
        assert!(err.contains("controller is not a device class"), "{err}");
        for b in &lib.symptoms {
            super::check_symptoms(b, &lib.causes).unwrap();
        }
    }
}
