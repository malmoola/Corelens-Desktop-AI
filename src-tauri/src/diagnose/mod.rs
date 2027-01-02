//! Diagnose network, from the app's side: a read-only sweep of the devices
//! a scope names, judged by the playbooks (`corelens_diagnose`), stored,
//! and a fix plan whose steps wait in Corelens as change proposals.
//!
//! One engine for every way in: the `run_diagnostic` tool (an MCP client
//! or the in-app chat) and the Diagnose buttons in the window run the same
//! [`run`]. Devices are asked in parallel, a few at a time, each with its
//! own time limit; a device that cannot be reached, or drops partway, is
//! reported and the run goes on. Every command is a read the allowlist
//! passes and the playbook names. Nothing the run finds changes a device:
//! each fix becomes a pending proposal, which only the engineer's click in
//! the approval dialog runs, with every rule a proposal has — the device's
//! name typed for every high-risk device, saving its own approval.

#[cfg(test)]
mod endpoint_tests;
pub mod meraki;
mod path_end;
pub mod pdf;
#[cfg(test)]
mod plan_order_tests;
pub mod reach;
#[cfg(test)]
mod reach_tests;
#[cfg(test)]
pub(crate) mod score;
pub mod session;
pub mod store;
#[cfg(test)]
mod tests;
pub(crate) mod through;
pub(crate) mod wlc;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_diagnose::host::HostEnd;
use corelens_diagnose::model::HypothesisStatus;
use corelens_diagnose::model::{
    Beside, DeviceInput, Investigation, Output, PathEnd, Report, Scope, StepStatus, Stored,
    TimelineStep, TopoLink, STOPPED,
};
use corelens_diagnose::path::{onto, StartVlan, Step};
use corelens_diagnose::playbook::{Depth, FixKind, PathValues, Severity};
use corelens_diagnose::{investigate, Library, PathPlan};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{watch, Semaphore};

use crate::commands::{open_project, AppState};
use crate::db;
use crate::mcp::changes::{self, platform::Platform, risk, ChangeHub};
use crate::mcp::{project, redact, tools, Activity, Host, Raw, Source};
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

pub const EVENT: &str = "corelens://diagnose";
/// How many devices are asked at once.
pub const CONCURRENCY: usize = 6;
/// The most devices one run asks; a project bigger than that is diagnosed
/// a site or a selection at a time.
pub const MAX_DEVICES: usize = 300;

fn per_device(depth: Depth) -> Duration {
    match depth {
        Depth::Quick => Duration::from_secs(150),
        Depth::Full => Duration::from_secs(420),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The runs going on, so the window can stop one.
#[derive(Default)]
pub struct DiagnoseHub {
    running: Mutex<HashMap<String, watch::Sender<bool>>>,
}

impl DiagnoseHub {
    pub fn register(&self, id: &str) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        if let Ok(mut m) = self.running.lock() {
            m.insert(id.to_string(), tx);
        }
        rx
    }

    pub fn cancel(&self, id: &str) -> bool {
        self.running
            .lock()
            .ok()
            .and_then(|m| m.get(id).map(|tx| tx.send(true).is_ok()))
            .unwrap_or(false)
    }

    /// Tells every run going on to stop, for a change of project; how many.
    pub fn cancel_all(&self) -> usize {
        self.running
            .lock()
            .map(|m| m.values().filter(|tx| tx.send(true).is_ok()).count())
            .unwrap_or(0)
    }

    pub fn done(&self, id: &str) {
        if let Ok(mut m) = self.running.lock() {
            m.remove(id);
        }
    }

    /// Whether a run is going on.
    ///
    /// A run is one somebody is carrying out: whoever does holds the other
    /// end of what is kept here. A run asked for from the chat is carried
    /// out inside the turn that asked, and a turn that is stopped, or ended
    /// with its project, is dropped where it stands and never reaches the
    /// line that takes its run off the list. Such an entry is taken off
    /// here; it used to stay, and nothing could be started until the
    /// application was closed.
    pub fn is_running(&self) -> bool {
        self.running
            .lock()
            .map(|mut m| {
                m.retain(|_, tx| !tx.is_closed());
                !m.is_empty()
            })
            .unwrap_or(false)
    }
}

/// What the window is told while a run goes on.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub run_id: String,
    pub project_id: String,
    /// `started`, `device`, `finished`, `failed`.
    pub kind: String,
    pub scope: String,
    pub devices: Vec<String>,
    pub device: String,
    /// `waiting`, `running`, `done`, `unreachable`, `stopped`.
    pub state: String,
    pub done: usize,
    pub total: usize,
    pub command: String,
    pub summary: Vec<String>,
    pub error: String,
}

/// `run_diagnostic`'s arguments.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RunArgs {
    /// `project`, `site`, `devices` or `path`.
    pub scope: String,
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub targets: Option<Vec<String>>,
    #[serde(default)]
    pub src: Option<String>,
    #[serde(default)]
    pub dst: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub depth: Option<String>,
    #[serde(default)]
    pub symptom: Option<String>,
    /// The most commands any one device is asked over the run; none for
    /// the playbooks' own count.
    #[serde(default)]
    pub budget: Option<usize>,
    /// The investigation the tool layer admitted the run under, which the
    /// report names; the tool layer takes off any other.
    #[serde(default)]
    pub investigation_id: Option<String>,
    /// The domain specialists to call on alone (switching, routing, …);
    /// none for all of them.
    #[serde(default)]
    pub specialists: Option<Vec<String>>,
    /// An endpoint a client complaint is about, by MAC address or user
    /// name: each saved ISE is asked why it was refused.
    #[serde(default)]
    pub client: Option<String>,
    /// The person's approval to ask the online advisory sources about the
    /// run's devices. Set only by the window's own command, never read
    /// from a tool's arguments.
    #[serde(skip)]
    pub advisory_approval: Option<String>,
}

/// The smallest budget a run takes: enough to identify a device and read
/// its health.
pub const MIN_BUDGET: usize = 3;

impl RunArgs {
    /// The specialists named, each one Diagnose has; none or an empty list
    /// for all of them.
    fn specialists(&self) -> Result<Option<Vec<String>>, String> {
        let Some(ids) = self.specialists.as_ref().filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let lib = Library::embedded();
        for id in ids {
            if lib.specialists.get(id).is_none() {
                let known: Vec<&str> = lib
                    .specialists
                    .specialists
                    .iter()
                    .map(|s| s.id.as_str())
                    .collect();
                return Err(format!(
                    "run_diagnostic: {id} is not a specialist; they are {}.",
                    known.join(", ")
                ));
            }
        }
        Ok(Some(ids.clone()))
    }

    fn budget(&self) -> Result<Option<usize>, String> {
        match self.budget {
            Some(b) if b < MIN_BUDGET => Err(format!(
                "run_diagnostic: budget is at least {MIN_BUDGET} commands per device, not {b}."
            )),
            b => Ok(b),
        }
    }

    fn depth(&self) -> Result<Depth, String> {
        match self
            .depth
            .as_deref()
            .unwrap_or("quick")
            .to_ascii_lowercase()
            .as_str()
        {
            "quick" | "auto" => Ok(Depth::Quick),
            "full" => Ok(Depth::Full),
            other => Err(format!(
                "run_diagnostic: depth is quick, full or auto, not {other}."
            )),
        }
    }

    /// `auto`: the quick commands first, and the rest only when they name
    /// no cause with confidence.
    fn auto(&self) -> bool {
        self.depth
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case("auto"))
    }

    fn scope(&self) -> Result<Scope, String> {
        let need = |v: &Option<String>, what: &str| {
            v.as_ref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("run_diagnostic: scope {} needs {what}.", self.scope))
        };
        Ok(match self.scope.trim().to_ascii_lowercase().as_str() {
            "project" => Scope::Project,
            "site" => Scope::Site {
                site: need(&self.site, "site")?,
            },
            "devices" | "device" => Scope::Devices {
                devices: self.targets.clone().filter(|t| !t.is_empty()).ok_or(
                    "run_diagnostic: scope devices needs targets (one or more device names).",
                )?,
            },
            "path" => Scope::Path {
                src: need(&self.src, "src")?,
                dst: need(&self.dst, "dst")?,
            },
            other => {
                return Err(format!(
                    "run_diagnostic: scope is project, site, devices or path, not {other}."
                ))
            }
        })
    }
}

/// A device the run will ask.
pub(crate) struct Target {
    pub(crate) device: project::Device,
    address: String,
}

/// What a scope resolves to: the devices, the project's links between
/// devices (by name), and for a path the hops.
pub(crate) struct Resolved {
    pub(crate) targets: Vec<Target>,
    /// The Meraki branch: devices the Dashboard manages, read through its
    /// API ([`meraki::device_inputs`]) rather than over SSH.
    pub(crate) meraki: Vec<project::Device>,
    links: Vec<TopoLink>,
    path: Option<(PathPlan, PathValues)>,
    pub(crate) note: String,
}

fn topo_links(document: &Value, all: &[project::Device]) -> Vec<TopoLink> {
    // A line may be drawn through a cloud or a box: it is no device to ask,
    // and is still what joins the two on either side of it.
    let shapes = project::shapes(document);
    let name: BTreeMap<&str, &str> = all
        .iter()
        .chain(&shapes)
        .map(|d| (d.id.as_str(), d.label()))
        .collect();
    project::links(document)
        .into_iter()
        .filter_map(|l| {
            let s = |k: &str| {
                l.data
                    .get(k)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            Some(TopoLink {
                a: name.get(l.source.as_str())?.to_string(),
                a_port: s("sourcePortLabel"),
                b: name.get(l.target.as_str())?.to_string(),
                b_port: s("targetPortLabel"),
            })
        })
        .collect()
}

/// An end of a path that follows the drawn links.
struct Endpoint<'a> {
    /// The device it is, or the one it is behind.
    device: &'a project::Device,
    ip: Option<std::net::Ipv4Addr>,
    /// The switch port the host is plugged into, or the last one known on
    /// the way to it, as the last project-wide run has it.
    at: Option<corelens_diagnose::host::At>,
    /// A host's address: what this run reads places it, or places it again.
    host: Option<HostEnd>,
}

/// The device an endpoint means: a device of the project by name or
/// address; the device that holds the address itself, by the last
/// project-wide run; the switch that run learned a host's MAC address on,
/// or the one that port leads to; or the device it saw the address on.
fn endpoint<'a>(
    all: &'a [project::Device],
    links: &[TopoLink],
    previous: Option<&Report>,
    what: &str,
    source: bool,
) -> Result<Endpoint<'a>, String> {
    use corelens_diagnose::host::{holder, Earlier, Place, Read};
    if let Ok(d) = project::resolve(all, what) {
        let ip = d.target().and_then(|a| a.parse().ok());
        return Ok(Endpoint {
            device: d,
            ip: what.parse().ok().or(ip),
            at: None,
            host: None,
        });
    }
    let Ok(ip) = what.trim().parse::<std::net::Ipv4Addr>() else {
        return Err(format!(
            "\"{what}\" is not a device of the project open in Corelens, nor an IPv4 address."
        ));
    };
    let read = previous.map(|r| Read {
        tables: &r.tables,
        sources: &r.sources,
        links,
    });
    // Its own address: no host's, however like one its MAC address looks
    // where it is learned.
    if let Some(d) = read
        .as_ref()
        .and_then(|r| holder(r, what))
        .and_then(|h| project::resolve(all, &h.device).ok())
    {
        return Ok(Endpoint {
            device: d,
            ip: Some(ip),
            at: None,
            host: None,
        });
    }
    let earlier = previous
        .zip(read.as_ref())
        .map(|(r, read)| Earlier::of(read, r.started_ms, what));
    let host = |device: &'a project::Device, at: Option<corelens_diagnose::host::At>| Endpoint {
        device,
        ip: Some(ip),
        at,
        host: Some(HostEnd {
            address: what.trim().to_string(),
            source,
            earlier: earlier.clone(),
        }),
    };
    match earlier.as_ref().map(|e| &e.place) {
        Some(Place::Plugged(at)) => {
            if let Ok(d) = project::resolve(all, &at.device) {
                return Ok(host(d, Some(at.clone())));
            }
        }
        Some(Place::Behind(at, far)) => {
            if let Some(d) = far.name().and_then(|f| project::resolve(all, f).ok()) {
                return Ok(host(d, None));
            }
            // Past here nothing of the diagram is known to be.
            if let Ok(d) = project::resolve(all, &at.device) {
                return Ok(host(d, Some(at.clone())));
            }
        }
        _ => {}
    }
    if let Some(r) = previous {
        let saw = |tables: &BTreeMap<String, Vec<BTreeMap<String, String>>>| {
            tables.get("arp").into_iter().flatten().any(|row| {
                row.get("ip")
                    .is_some_and(|v| v.split(',').any(|x| x.trim() == what.trim()))
            })
        };
        let routes = |dev: &String, tables: &BTreeMap<String, Vec<BTreeMap<String, String>>>| {
            corelens_diagnose::path::vlan_of(&BTreeMap::from([(dev.clone(), tables.clone())]), ip)
                .is_some()
        };
        let on = r
            .tables
            .iter()
            .find(|(_, t)| saw(t))
            .or_else(|| r.tables.iter().find(|(d, t)| routes(d, t)));
        if let Some(d) = on.and_then(|(dev, _)| project::resolve(all, dev).ok()) {
            return Ok(host(d, None));
        }
    }
    Err(format!("{what} is not the address of a device in the project, and no earlier diagnosis of the whole project saw it. Name the switch or gateway it sits behind, or diagnose the project first so Corelens knows where it is."))
}

/// The devices from `src` to `dst` as the path builder models them over the
/// project's newest collection run: each routing hop and the switches after
/// it, in order, with the ports entered and left by; and the other
/// equal-cost paths, each the same way. A path that stops short is kept:
/// where it stops is what a diagnosis wants. `Err` says why the model could
/// not be used.
pub(crate) struct Modeled {
    /// When the collection the path was modeled over was started.
    pub collected_ms: i64,
    pub chain: Vec<Step>,
    /// The other equal-cost paths, each a chain as `chain` is. A device of
    /// one that is not on the diagram keeps the name the model gives it.
    pub others: Vec<Vec<Step>>,
    /// The devices of the other paths that `chain` does not have and the
    /// diagram does.
    pub branches: Vec<String>,
    pub paths: usize,
    /// Where each path stops short, `chain`'s first and then each of
    /// `others`.
    pub ends: Vec<Option<PathEnd>>,
    /// What is not known of the way, as sentences.
    pub open_ends: Vec<String>,
    /// The ends that are hosts no MAC address table that was collected
    /// places.
    pub hosts: Vec<HostEnd>,
}

/// A VLAN's number as a device wrote it.
fn vlan_no(v: Option<&str>) -> Option<u16> {
    v.and_then(|v| v.trim().parse().ok())
}

/// The VLAN an interface is the routed end of (`Vlan30`).
fn vlan_of_svi(interface: Option<&str>) -> Option<u16> {
    vlan_no(interface.and_then(corelens_path::walk::svi_vlan).as_deref())
}

/// A modeled path as steps, each routing hop followed by the switches after
/// it, every device named by `name`, with the VLAN the packet is in at each
/// port. A device that routes the packet and then switches it to a port is
/// one step.
fn chain_of(
    path: &corelens_path::walk::Path,
    name: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Vec<Step>, String> {
    let mut chain = Vec::new();
    for hop in &path.hops {
        // Between two hosts of one subnet the packet does not cross their
        // gateway: the switches it goes through are the path, and the
        // gateway stands for it only where none of them is known.
        if !hop.bridged || hop.l2.is_empty() {
            onto(
                &mut chain,
                Step {
                    device: name(&hop.device)?,
                    in_port: hop.in_interface.clone().unwrap_or_default(),
                    out_port: hop.out_interface.clone().unwrap_or_default(),
                    in_vlan: vlan_of_svi(hop.in_interface.as_deref()),
                    out_vlan: vlan_of_svi(hop.out_interface.as_deref()),
                },
            );
        }
        for step in &hop.l2 {
            let vlan = vlan_no(step.vlan.as_deref());
            onto(
                &mut chain,
                Step {
                    device: name(&step.device)?,
                    in_port: step.in_port.clone().unwrap_or_default(),
                    out_port: step.out_port.clone().unwrap_or_default(),
                    in_vlan: vlan,
                    out_vlan: vlan,
                },
            );
        }
    }
    Ok(chain)
}

/// Puts the switches between a host and the first device that routes for it
/// before that device: from the port the host's MAC address is learned on,
/// each entered and left as the packet does. The switches were followed
/// from the routing device, `starts[0]`; where equal-cost paths start at
/// another one, only the switch the host is on is known to be theirs.
fn from_the_host(
    source: &corelens_path::walk::Source,
    chain: Vec<Step>,
    name: &dyn Fn(&str) -> String,
) -> Vec<Step> {
    let Some(first) = chain.first() else {
        return chain;
    };
    let mut out: Vec<Step> = Vec::new();
    let follows = source
        .starts
        .first()
        .is_some_and(|s| name(s) == first.device);
    if follows {
        for step in source.leg.iter().rev() {
            let vlan = vlan_no(step.vlan.as_deref());
            onto(
                &mut out,
                Step {
                    device: name(&step.device),
                    in_port: step.out_port.clone().unwrap_or_default(),
                    out_port: step.in_port.clone().unwrap_or_default(),
                    in_vlan: vlan,
                    out_vlan: vlan,
                },
            );
        }
    }
    if let (true, Some(at)) = (out.is_empty(), &source.endpoint) {
        onto(
            &mut out,
            Step {
                device: name(&at.switch),
                in_port: at.port.clone(),
                in_vlan: vlan_no(at.vlan.as_deref()),
                ..Default::default()
            },
        );
    }
    for step in chain {
        onto(&mut out, step);
    }
    out
}

pub(crate) fn modeled_path(
    state: &AppState,
    project_id: &str,
    all: &[project::Device],
    src: &str,
    dst: &str,
    port: Option<u16>,
) -> Result<Modeled, String> {
    let (run, collected_ms) = crate::collection::newest_run_at(state, project_id)?
        .ok_or("the project has no collection run")?;
    let net = crate::collection::path_model(state, &run)?;
    // A device drawn under another name than it was collected by is the one
    // collected at its address.
    let asked = |what: &str| -> String {
        let what = what.trim();
        if what.parse::<std::net::IpAddr>().is_ok() || net.find_box(what).is_some() {
            return what.into();
        }
        let Ok(d) = project::resolve(all, what) else {
            return what.into();
        };
        let address = d.target();
        // Two boxes can answer on one address, each on its own port: the
        // address alone then says neither.
        let mut at = net
            .boxes
            .iter()
            .filter(|b| address.as_deref() == Some(b.host.as_str()));
        match (at.next(), at.next()) {
            (Some(b), None) => Some(b.name.clone()),
            (Some(_), Some(_)) => None,
            _ => address,
        }
        .unwrap_or_else(|| what.into())
    };
    let request = corelens_path::Request {
        from: asked(src),
        to: asked(dst),
        port,
        ..Default::default()
    };
    let outcome = corelens_path::run(&net, &request);
    let source = outcome.forward.source;
    let paths = outcome.forward.paths;
    let first = paths
        .first()
        .filter(|p| !p.hops.is_empty())
        .ok_or_else(|| {
            format!(
                "the collection run of {} has no path from {src} to {dst}",
                corelens_diagnose::report::when(collected_ms)
            )
        })?;
    let label = |name: &str| {
        project::resolve(all, name)
            .map(|d| d.label().to_string())
            .map_err(|_| format!("{name}, on the modeled path, is not a device of the diagram"))
    };
    let known = |name: &str| label(name).unwrap_or_else(|_| name.to_string());
    let with_source = |chain: Vec<Step>| match &source {
        Some(s) => from_the_host(s, chain, &known),
        None => chain,
    };
    let chain = with_source(chain_of(first, &label)?);
    let replies = path_end::Replies::of(state, &run, collected_ms)?;
    let end_of = |p: &corelens_path::walk::Path| path_end::end_of(p, &net, &replies, &known);
    let mut ends = vec![end_of(first)];
    let mut others: Vec<Vec<Step>> = Vec::new();
    for p in paths.iter().skip(1).filter(|p| !p.hops.is_empty()) {
        let Ok(c) = chain_of(p, &|name: &str| {
            Ok(label(name).unwrap_or_else(|_| name.to_string()))
        }) else {
            continue;
        };
        let c = with_source(c);
        if c != chain && !others.contains(&c) {
            others.push(c);
            ends.push(end_of(p));
        }
    }
    // An end that is an address, not a collected device, is plugged into a
    // switch: known where its MAC address was learned.
    let mut open_ends = Vec::new();
    let mut hosts = Vec::new();
    if net.find_box(&request.from).is_none()
        && source.as_ref().is_some_and(|s| s.endpoint.is_none())
    {
        hosts.push(HostEnd {
            address: src.trim().to_string(),
            source: true,
            earlier: None,
        });
    }
    let unplaced = |p: &corelens_path::walk::Path| {
        matches!(
            p.ending,
            corelens_path::walk::Ending::Delivered {
                device: None,
                endpoint: None
            }
        )
    };
    if paths.iter().any(unplaced) {
        hosts.push(HostEnd {
            address: dst.trim().to_string(),
            source: false,
            earlier: None,
        });
    }
    // An address no device of the diagram has: what is past the device the
    // path stops at is nobody the report could name as not asked.
    if project::resolve(all, dst).is_err() {
        for end in ends.iter().flatten() {
            let said = format!(
                "What is past {} on the way to {} was not checked.",
                end.device,
                dst.trim()
            );
            if !open_ends.contains(&said) {
                open_ends.push(said);
            }
        }
    }
    let mut branches: Vec<String> = Vec::new();
    for p in paths.iter().skip(1) {
        for name in p.hops.iter().flat_map(|h| {
            std::iter::once(h.device.as_str()).chain(h.l2.iter().map(|s| s.device.as_str()))
        }) {
            if let Ok(l) = label(name) {
                if !chain.iter().any(|s| s.device == l) && !branches.contains(&l) {
                    branches.push(l);
                }
            }
        }
    }
    Ok(Modeled {
        collected_ms,
        ends,
        open_ends,
        hosts,
        chain,
        others,
        branches,
        paths: paths.len(),
    })
}

pub(crate) fn resolve(
    state: &AppState,
    project_id: &str,
    scope: &Scope,
    port: Option<u16>,
) -> Result<Resolved, String> {
    // The devices by every name the other tools take, the hostnames
    // discovery found at their addresses too.
    let (package, previous, all) = {
        let conn = state.db.lock().map_err(db_err)?;
        let p = db::load_project(&conn, project_id)
            .map_err(db_err)?
            .ok_or("The project open in Corelens could not be read.")?;
        let prev = store::latest_project(&conn, project_id).ok().flatten();
        let all = crate::mcp::devices_named(&conn, project_id, &p.document);
        (p, prev, all)
    };
    let links = topo_links(&package.document, &all);
    let pick = |d: &project::Device| {
        d.target().map(|address| Target {
            device: d.clone(),
            address,
        })
    };
    let mut note = String::new();
    let (chosen, path): (Vec<&project::Device>, Option<(PathPlan, PathValues)>) = match scope {
        // Each device once, however many pages it is drawn on.
        Scope::Project => (project::distinct(&all), None),
        Scope::Site { site } => {
            let s: Vec<&project::Device> = project::distinct(&all)
                .into_iter()
                .filter(|d| d.field("site").eq_ignore_ascii_case(site.trim()))
                .collect();
            if s.is_empty() {
                return Err(format!(
                    "No device of the open project is in site \"{site}\"."
                ));
            }
            (s, None)
        }
        Scope::Devices { devices } => {
            let mut out = Vec::new();
            for name in devices {
                let d = project::resolve(&all, name)?;
                if !out.iter().any(|x: &&project::Device| x.id == d.id) {
                    out.push(d);
                }
            }
            (out, None)
        }
        Scope::Path { src, dst } => {
            // The path as the routing, switching and policy collected say it
            // goes, where the project has a collection run; the drawn links
            // otherwise.
            let modeled = modeled_path(state, project_id, &all, src, dst, port);
            let ip_of = |what: &str| -> Option<std::net::Ipv4Addr> {
                what.trim().parse().ok().or_else(|| {
                    project::resolve(&all, what)
                        .ok()
                        .and_then(|d| d.target())
                        .and_then(|a| a.parse().ok())
                })
            };
            let mut plan = PathPlan {
                src: src.clone(),
                dst: dst.clone(),
                ..Default::default()
            };
            let (branches, a_ip, b_ip) = match modeled {
                Ok(m) => {
                    note = format!("The devices between them are the path Corelens modeled over the collection run of {}{}.", corelens_diagnose::report::when(m.collected_ms), if m.paths > 1 { format!(", with all {} equal-cost paths diagnosed", m.paths) } else { String::new() });
                    plan.modeled = true;
                    plan.chain = m.chain;
                    plan.others = m.others;
                    plan.ends = m.ends;
                    plan.open_ends = m.open_ends;
                    plan.hosts = m.hosts;
                    // The far end is a device, and no path comes to it.
                    if let Ok(d) = project::resolve(&all, dst) {
                        let on = std::iter::once(&plan.chain)
                            .chain(&plan.others)
                            .flatten()
                            .any(|s| s.device == d.label());
                        if !on {
                            let ends: Vec<&str> = plan
                                .ends
                                .iter()
                                .flatten()
                                .map(|e| e.device.as_str())
                                .collect();
                            plan.unasked.push((
                                d.label().to_string(),
                                match ends.first() {
                                    Some(at) => format!("the path ends at {at}, before it"),
                                    None => "it was not collected, so the path to it is known only as far as the port it is on".into(),
                                },
                            ));
                        }
                    }
                    (m.branches, ip_of(src), ip_of(dst))
                }
                Err(why) => {
                    let from = endpoint(&all, &links, previous.as_ref(), src, true)?;
                    let to = endpoint(&all, &links, previous.as_ref(), dst, false)?;
                    let (a, a_ip, b, b_ip) = (from.device, from.ip, to.device, to.ip);
                    plan.chain = corelens_diagnose::path::route(&links, a.label(), b.label()).ok_or_else(|| format!("The project's links do not join {} and {}, so Corelens cannot tell which devices are between them ({why}). Draw the links, collect, or name the devices to diagnose instead.", a.label(), b.label()))?.into_iter().map(Step::from).collect();
                    // The links say no VLAN: the source's, until a device
                    // routes the packet out of it.
                    let vlan = |ip: Option<std::net::Ipv4Addr>| {
                        ip.zip(previous.as_ref())
                            .and_then(|(ip, r)| corelens_diagnose::path::vlan_of(&r.tables, ip))
                    };
                    let id = vlan(a_ip);
                    plan.vlan = StartVlan {
                        id,
                        all_the_way: id.is_some() && vlan(b_ip) == id,
                    };
                    note = format!("The devices between them follow the diagram's links: {why}.");
                    if let (Some(at), Some(step)) = (&from.at, plan.chain.first_mut()) {
                        step.in_port.clone_from(&at.port);
                        step.in_vlan = at.vlan;
                    }
                    if let (Some(at), Some(step)) = (&to.at, plan.chain.last_mut()) {
                        step.out_port.clone_from(&at.port);
                        step.out_vlan = at.vlan;
                    }
                    plan.hosts = [from.host, to.host].into_iter().flatten().collect();
                    (Vec::new(), a_ip, b_ip)
                }
            };
            let mut devs = Vec::new();
            for name in plan.chain.iter().map(|s| &s.device).chain(branches.iter()) {
                if let Ok(d) = project::resolve(&all, name) {
                    if !devs.iter().any(|x: &&project::Device| x.id == d.id) {
                        devs.push(d);
                    }
                }
            }
            let values = PathValues {
                src: a_ip.map(|i| i.to_string()).unwrap_or_default(),
                dst: b_ip.map(|i| i.to_string()).unwrap_or_default(),
                port: port.unwrap_or(443).to_string(),
                proto: "6".into(),
            };
            if values.src.is_empty() || values.dst.is_empty() {
                note = format!("{note} An endpoint has no IPv4 address Corelens knows, so the route and policy lookups toward it were not asked.");
            } else if port.is_none() {
                note =
                    format!("{note} No port was given: the firewall policy lookups used TCP 443.");
            }
            (devs, Some((plan, values)))
        }
    };
    let mut targets = Vec::new();
    let mut skipped = Vec::new();
    // The Meraki branch: no address or login is needed for these.
    let (meraki, chosen): (Vec<&project::Device>, Vec<&project::Device>) = chosen
        .into_iter()
        .partition(|d| crate::meraki_scope::looks_meraki(d));
    let meraki: Vec<project::Device> = meraki.into_iter().cloned().collect();
    for d in chosen {
        match pick(d) {
            Some(t) => targets.push(t),
            None => skipped.push(d.label().to_string()),
        }
    }
    if !skipped.is_empty() {
        note = format!(
            "{note} Without an address, not asked: {}.",
            skipped.join(", ")
        )
        .trim()
        .to_string();
    }
    if targets.is_empty() && meraki.is_empty() {
        return Err(
            "None of those devices has an address in the project, so there is nothing to ask."
                .into(),
        );
    }
    if targets.len() + meraki.len() > MAX_DEVICES {
        return Err(format!("That is {} devices; one run asks at most {MAX_DEVICES}. Diagnose a site or a selection at a time.", targets.len() + meraki.len()));
    }
    Ok(Resolved {
        targets,
        meraki,
        links,
        path,
        note,
    })
}

/// Waits until the run is stopped (never, when nobody can stop it).
async fn stopped(mut rx: watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Every future to completion, side by side, results in order.
async fn join_all<T>(futures: Vec<Pin<Box<dyn Future<Output = T> + Send + '_>>>) -> Vec<T> {
    let mut futures: Vec<Option<Pin<Box<dyn Future<Output = T> + Send + '_>>>> =
        futures.into_iter().map(Some).collect();
    let mut out: Vec<Option<T>> = (0..futures.len()).map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (i, slot) in futures.iter_mut().enumerate() {
            if let Some(f) = slot {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => {
                        out[i] = Some(v);
                        *slot = None;
                    }
                    std::task::Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    out.into_iter()
        .map(|v| v.expect("every future finished"))
        .collect()
}

fn stored_running(state: &AppState, project_id: &str, d: &project::Device) -> Option<Stored> {
    let root = state
        .db
        .lock()
        .ok()
        .and_then(|c| db::project_settings(&c, project_id).ok())
        .and_then(|s| s.get("backupFolder").cloned())
        .map(std::path::PathBuf::from)?;
    let found = tools::captures(&root, d);
    let chosen = found
        .iter()
        .find(|p| tools::file_name(p).to_lowercase().contains("run"))
        .or_else(|| found.first())?;
    let text = std::fs::read_to_string(chosen).ok()?;
    Some(Stored {
        name: tools::file_name(chosen),
        text,
    })
}

fn platform_of(ntc: &str) -> Option<Platform> {
    Some(match ntc {
        "cisco_ios" => Platform::CiscoIos,
        "cisco_nxos" => Platform::CiscoNxOs,
        "aruba_aoscx" => Platform::ArubaOsCx,
        "juniper_junos" => Platform::Junos,
        "fortinet" => Platform::FortiOs,
        "paloalto_panos" => Platform::PanOs,
        "arista_eos" => Platform::AristaEos,
        "cisco_iosxr" => Platform::CiscoIosXr,
        "cisco_asa" => Platform::CiscoAsa,
        _ => return None,
    })
}

/// The running configuration the run read from a device, where it did.
fn running_of(dev: &DeviceInput) -> Option<&str> {
    dev.outputs
        .iter()
        .find(|o| o.command_id == "running")
        .and_then(|o| o.text.as_deref())
}

/// Whether this device puts a change back by itself, and whether the change
/// needs saving, as the approval dialog will say of it: from the same
/// table, and from its configuration where the run read it.
fn reverts_by_itself(platform: Platform, running: Option<&str>) -> String {
    use crate::mcp::changes::safety;
    let net = running.map_or_else(|| safety::net(platform), |r| safety::net_for(platform, r));
    let mut said = match (&net.timer, running) {
        (None, _) => "The device does not put a change back by itself.".to_string(),
        (Some(_), Some(r)) if safety::has_timer(platform, r) => {
            "The device also puts it back by itself unless the change is confirmed in time.".into()
        }
        (Some(t), read) => match (&t.needs, read) {
            (Some(needs), Some(_)) => format!(
                "The device does not put it back by itself: that needs {needs}, which it does not have."
            ),
            (Some(needs), None) => format!(
                "Where the device has {needs}, it also puts the change back by itself unless it is confirmed in time; the approval dialog says whether this one does."
            ),
            (None, _) => "The device also puts it back by itself unless the change is confirmed in time.".into(),
        },
    };
    if net.save.is_some() {
        said.push_str(" The change is not saved until a separate save is approved.");
    } else if platform == Platform::FortiOs && running.is_none() {
        said.push_str(" A unit set to save only by hand (`cfg-save manual`) loses the change at a restart until a separate save is approved; the approval dialog says whether this one is.");
    }
    said
}

/// The change layer's own risk for each step, and what undoes it on its
/// device, against what the run read.
fn assess_plan(report: &mut Report, devices: &[DeviceInput]) {
    for step in &mut report.plan {
        if step.kind == FixKind::Save {
            step.risk = "Medium: saving replaces the startup configuration".into();
            continue;
        }
        if step.commands.is_empty() {
            continue;
        }
        let Some(dev) = devices.iter().find(|d| d.name == step.device) else {
            continue;
        };
        let Some(platform) = platform_of(&dev.platform) else {
            continue;
        };
        let path = match running_of(dev) {
            Some(r) if platform.cisco_like() => risk::management_path(r, &dev.address),
            _ => risk::ManagementPath {
                address: dev.address.clone(),
                ..Default::default()
            },
        };
        step.rollback = format!(
            "{} {}",
            corelens_diagnose::plan::ROLLBACK,
            reverts_by_itself(platform, running_of(dev))
        );
        let a = risk::assess(platform, &step.commands, &path);
        step.risk = format!("{:?}: {}", a.class, a.summary);
    }
}

/// One device's part of a stage.
struct Ask<'t> {
    target: &'t Target,
    /// The command ids it is asked; all of the depth's when `None`.
    only: Option<BTreeSet<String>>,
    /// Its platform, when an earlier stage identified it: not identified again.
    known: Option<String>,
}

/// What every stage of a run asks with.
struct Asker<'a, 'h> {
    host: &'a Host<'h>,
    project_id: &'a str,
    sem: Arc<Semaphore>,
    store_keys: Arc<Mutex<corelens_discover::hostkeys::HostKeyStore>>,
    cancel: watch::Receiver<bool>,
    base: Progress,
    path_values: Option<PathValues>,
    progress: &'a (dyn Fn(&Progress) + Send + Sync),
    budget: Option<usize>,
    specialists: Option<&'a [String]>,
    /// How each device of the run is reached, by its name.
    reach: &'a BTreeMap<String, reach::Reach>,
    /// What each device is, as far as the ways in care, by its name.
    kinds: &'a BTreeMap<String, reach::Kind>,
    /// The run's devices, by name: a manager outside them is not contacted
    /// for an assistant, whose investigation names what it may reach.
    in_run: &'a BTreeSet<String>,
}

/// What one device is asked with, whichever way it is reached.
struct Way<'w> {
    label: &'w str,
    address: &'w str,
    names: Vec<String>,
    depth: Depth,
    before: &'w BTreeSet<String>,
    only: Option<&'w BTreeSet<String>>,
    known: Option<&'w str>,
    limit: Duration,
}

impl Asker<'_, '_> {
    /// One device, through the first way that gets in: its login, then a
    /// manager or SNMP. A way that cannot be used says why, and that is
    /// part of what the report says when none got in.
    async fn reach_one(
        &self,
        w: &Way<'_>,
        on: &(dyn Fn(usize, usize, &str) + Send + Sync),
    ) -> session::Collected {
        let state = self.host.state;
        let project_id = self.project_id;
        let label = w.label;
        let reach = self.reach.get(label).cloned().unwrap_or_default();
        let kind = self.kinds.get(label).copied().unwrap_or(reach::Kind::Other);
        let asked = through::Asked {
            depth: w.depth,
            asked_before: w.before,
            budget: self.budget,
            only: w.only,
            specialists: self.specialists,
        };
        let timed_out = |what: &str| {
            format!(
                "{label} ({}) did not finish within {}s{what}; what it had answered is not kept. Is the VPN still connected?",
                w.address,
                w.limit.as_secs()
            )
        };
        // A later stage asks a device the way the first one reached it.
        let known_via = w.known.filter(|p| {
            matches!(
                *p,
                "snmp"
                    | "fortinet_fortiap"
                    | "fortinet_fortiswitch"
                    | wlc::CONTROLLER_9800
                    | wlc::CONTROLLER_AIREOS
            )
        });
        let mut tried: Vec<String> = Vec::new();
        if known_via.is_none() && reach.has_login() {
            match crate::mcp::login_for(state, project_id, label, self.host.ssh_port) {
                Ok(crate::mcp::Prepared {
                    address,
                    port,
                    chain,
                    ..
                }) => {
                    for (id, _) in chain.iter().take(1) {
                        crate::vault_commands::note_use(
                            state,
                            Some(project_id),
                            id,
                            "Diagnose: read-only commands",
                            &crate::device_port::place(&address, port),
                        );
                    }
                    let logins: Vec<_> = chain.iter().map(|(_, c)| c.clone()).collect();
                    let got = tokio::time::timeout(
                        w.limit,
                        session::collect(
                            label,
                            &address,
                            port,
                            &logins,
                            Arc::clone(&self.store_keys),
                            w.depth,
                            self.path_values.as_ref(),
                            w.before,
                            self.budget,
                            w.only,
                            w.known,
                            self.specialists,
                            on,
                        ),
                    )
                    .await
                    .unwrap_or_else(|_| session::Collected {
                        unreachable: Some(timed_out("")),
                        ..Default::default()
                    });
                    // In, or nothing else to try: the login's answer stands.
                    if got.unreachable.is_none()
                        || reach.after_login().is_none()
                        || w.known.is_some()
                    {
                        return got;
                    }
                    tried.push(format!(
                        "the login: {}",
                        got.unreachable.unwrap_or_default()
                    ));
                }
                Err(e) => tried.push(format!("the login: {e}")),
            }
        }
        let assistant = crate::mcp::needs_investigation(&self.host.source);
        let mut fmc = false;
        for way in reach
            .ways
            .iter()
            .filter(|w| !matches!(w, reach::Way::Login { .. }))
        {
            if let Some(p) = known_via {
                let fits = match way {
                    reach::Way::Snmp { .. } => p == "snmp",
                    reach::Way::FortiGate { .. } => p.starts_with("fortinet_forti"),
                    reach::Way::WirelessController { .. } => {
                        p == wlc::CONTROLLER_9800 || p == wlc::CONTROLLER_AIREOS
                    }
                    _ => false,
                };
                if !fits {
                    continue;
                }
            }
            match way {
                reach::Way::Login { .. } => {}
                reach::Way::FortiGate { name } => {
                    if assistant && !self.in_run.contains(name) {
                        tried.push(format!("its FortiGate {name}: it is not one of this diagnosis's devices, so it is not contacted; name {name} with {label}"));
                        continue;
                    }
                    let got = tokio::time::timeout(
                        w.limit,
                        through::fortigate(state, project_id, self.host.ssh_port, Arc::clone(&self.store_keys), &w.names, kind, name, &asked, on),
                    )
                    .await
                    .unwrap_or_else(|_| Err(timed_out(&format!(" through its FortiGate {name}"))));
                    match got {
                        Ok(c) => return c,
                        Err(e) => tried.push(e),
                    }
                }
                reach::Way::Snmp { credential } => {
                    let got = tokio::time::timeout(
                        w.limit,
                        through::snmp(state, project_id, w.address, credential, &asked, on),
                    )
                    .await
                    .unwrap_or_else(|_| Err(timed_out(" over SNMP")));
                    match got {
                        Ok(c) => return c,
                        Err(e) => tried.push(e),
                    }
                }
                reach::Way::Fmc { .. } => {
                    // Asked once every device has been, with the run's other
                    // FTDs: the FMC that lists it carries its answers.
                    fmc = true;
                    tried.push(format!(
                        "{}: none of them lists {label} by its name or address",
                        way.words()
                    ));
                }
                reach::Way::WirelessController { name, recorded } => {
                    if assistant && !self.in_run.contains(name) {
                        tried.push(format!("its wireless controller {name}: it is not one of this diagnosis's devices, so it is not contacted; name {name} with {label}"));
                        continue;
                    }
                    let got = tokio::time::timeout(
                        w.limit,
                        wlc::controller(
                            state,
                            project_id,
                            self.host.ssh_port,
                            Arc::clone(&self.store_keys),
                            &w.names,
                            name,
                            *recorded,
                            &asked,
                            on,
                        ),
                    )
                    .await
                    .unwrap_or_else(|_| {
                        Err(timed_out(&format!(" through its wireless controller {name}")))
                    });
                    match got {
                        Ok(c) => return c,
                        Err(e) => tried.push(e),
                    }
                }
                // A Meraki device never gets here: `resolve` puts it in
                // `Resolved.meraki`, which `meraki::device_inputs` reads
                // through the Dashboard API.
                reach::Way::Meraki => tried.push(format!(
                    "the Meraki Dashboard: {label} is read through the Dashboard API, not as a device with an address"
                )),
            }
        }
        session::Collected {
            unreachable: Some(reach.not_checked(label, &tried)),
            via: fmc.then(|| FMC_PENDING.to_string()),
            ..Default::default()
        }
    }

    /// Asks these devices, a few at a time, each within `limit`; what each
    /// came to, in order. Nothing a device answered before is asked again.
    async fn ask(
        &self,
        asks: &[Ask<'_>],
        depth: Depth,
        limit: Duration,
        inputs: &[DeviceInput],
    ) -> Vec<DeviceInput> {
        let state = self.host.state;
        let project_id = self.project_id;
        let progress = self.progress;
        let asked_before: BTreeMap<String, BTreeSet<String>> = inputs
            .iter()
            .map(|d| {
                (
                    d.name.clone(),
                    d.outputs
                        .iter()
                        .filter(|o| o.text.is_some())
                        .map(|o| o.command.clone())
                        .collect(),
                )
            })
            .collect();
        let none = BTreeSet::new();
        let (asked_before, none) = (&asked_before, &none);
        // A device read under its manager's answers (an FMC's) has nothing
        // of its own to ask again; one still waiting on an FMC has been
        // asked every way it has.
        let settled: BTreeSet<&str> = inputs
            .iter()
            .filter(|d| d.outputs.is_empty() && d.via.is_some())
            .map(|d| d.name.as_str())
            .collect();
        let futures: Vec<Pin<Box<dyn Future<Output = DeviceInput> + Send + '_>>> = asks
            .iter()
            .filter(|a| !settled.contains(a.target.device.label()))
            .map(|a| {
                let t = a.target;
                let sem = Arc::clone(&self.sem);
                let cancel = self.cancel.clone();
                let base = self.base.clone();
                let fut = async move {
                    let label = t.device.label().to_string();
                    let mut input = DeviceInput { name: label.clone(), address: t.address.clone(), role: t.device.field("role").into(), site: t.device.field("site").into(), ..Default::default() };
                    let say = |state: &str, done: usize, total: usize, command: &str, error: &str| {
                        progress(&Progress { kind: "device".into(), device: label.clone(), state: state.into(), done, total, command: command.into(), error: error.into(), ..base.clone() });
                    };
                    say("waiting", 0, 0, "", "");
                    let work = async {
                        let _slot = sem.acquire().await;
                        let on = |done: usize, total: usize, command: &str| say("running", done, total, command, "");
                        let before = asked_before.get(&label).unwrap_or(none);
                        let names = std::iter::once(label.clone())
                            .chain(t.device.names().into_iter().map(str::to_string))
                            .chain(t.device.addresses().into_iter().map(|(_, a)| a))
                            .chain(Some(t.device.field("serial").to_string()).filter(|s| !s.is_empty()))
                            .chain(Some(t.device.field("mac").to_string()).filter(|s| !s.is_empty()))
                            .collect();
                        let way = Way { label: &label, address: &t.address, names, depth, before, only: a.only.as_ref(), known: a.known.as_deref(), limit };
                        self.reach_one(&way, &on).await
                    };
                    let got = tokio::select! {
                        c = work => c,
                        _ = stopped(cancel) => session::Collected { unreachable: Some(STOPPED.into()), ..Default::default() },
                    };
                    input.platform = got.platform;
                    input.outputs = got.outputs;
                    input.unreachable = got.unreachable;
                    input.class = got.class;
                    input.via = got.via;
                    if input.unreachable.is_none() && a.known.is_none() && input.via.is_none() {
                        input.stored = stored_running(state, project_id, &t.device);
                    }
                    let secrets = crate::mcp::vault_secrets(state);
                    let err = input.unreachable.as_deref().map(|e| redact::gate(e, &secrets).unwrap_or_else(|_| redact::WITHHELD.into())).unwrap_or_default();
                    let state = match input.unreachable.as_deref() {
                        Some(STOPPED) => "stopped",
                        Some(_) => "unreachable",
                        None => "done",
                    };
                    say(state, 0, 0, "", if state == "stopped" { "" } else { &err });
                    input
                };
                Box::pin(fut) as Pin<Box<dyn Future<Output = DeviceInput> + Send + '_>>
            })
            .collect();
        let got = join_all(futures).await;
        crate::discovery::persist_host_keys_to(state, &self.store_keys);
        crate::mcp::first_contact(
            state,
            project_id,
            &self.host.source.describe(),
            &self.store_keys,
        );
        got
    }
}

/// Marks a device that no login reached and an FMC was to be asked about.
const FMC_PENDING: &str = "an FMC";

/// A device no login reached and an FMC lists is read through that FMC:
/// its answers are the FMC's device of the run, whose findings name it.
/// One no FMC lists keeps why nothing reached it.
fn through_fmc(inputs: &mut [DeviceInput], covered: &BTreeMap<String, String>) {
    for d in inputs.iter_mut() {
        if d.via.as_deref() != Some(FMC_PENDING) {
            continue;
        }
        match covered.get(&d.name) {
            Some(fmc) if d.outputs.is_empty() => {
                d.unreachable = None;
                d.platform = String::new();
                d.class = "firewall".into();
                d.via = Some(format!(
                    "the FMC that manages it: its findings are under {fmc}"
                ));
            }
            _ => d.via = None,
        }
    }
}

/// What the planner is given that stays the same over a run.
struct Fixed<'a> {
    lib: &'a Library,
    links: &'a [TopoLink],
    symptom: String,
    chain: Vec<String>,
    path: bool,
    specialists: Option<&'a [String]>,
    budget: Option<usize>,
}

impl Fixed<'_> {
    fn ctx<'b>(
        &'b self,
        report: &'b Report,
        devices: &'b [DeviceInput],
        lost: &'b BTreeSet<String>,
    ) -> investigate::Ctx<'b> {
        investigate::Ctx {
            lib: self.lib,
            report,
            devices,
            links: self.links,
            symptom: &self.symptom,
            chain: &self.chain,
            path: self.path,
            specialists: self.specialists,
            budget: self.budget,
            lost,
        }
    }
}

/// How many of the project's newest diagnoses are looked through for what
/// was read of a device beside this run's.
const BESIDE_RUNS: i64 = 10;

/// What was read before of the devices drawn beside those this run read
/// and not read by it: from the newest diagnosis or collection run that
/// read each.
fn beside(
    state: &AppState,
    project_id: &str,
    links: &[TopoLink],
    inputs: &[DeviceInput],
) -> Result<BTreeMap<String, Beside>, String> {
    let read: BTreeSet<&str> = inputs
        .iter()
        .filter(|d| d.unreachable.is_none() && !d.outputs.is_empty())
        .map(|d| d.name.as_str())
        .collect();
    let wanted: BTreeSet<&str> = links
        .iter()
        .flat_map(|l| [(l.a.as_str(), l.b.as_str()), (l.b.as_str(), l.a.as_str())])
        .filter(|(here, there)| read.contains(here) && !read.contains(there))
        .map(|(_, there)| there)
        .collect();
    let mut out: BTreeMap<String, Beside> = BTreeMap::new();
    if wanted.is_empty() {
        return Ok(out);
    }
    let collected = crate::collection::newest_run_at(state, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    for mut r in store::newest(&conn, project_id, BESIDE_RUNS).map_err(db_err)? {
        let at_ms = r.started_ms;
        for name in &wanted {
            if out.contains_key(*name) {
                continue;
            }
            let Some(tables) = r.tables.remove(*name).filter(|t| !t.is_empty()) else {
                continue;
            };
            out.insert(
                (*name).to_string(),
                Beside {
                    tables,
                    at_ms,
                    ..Default::default()
                },
            );
        }
    }
    let Some((run, at_ms)) = collected else {
        return Ok(out);
    };
    if wanted
        .iter()
        .all(|n| out.get(*n).is_some_and(|b| b.at_ms >= at_ms))
    {
        return Ok(out);
    }
    let all = match db::load_project(&conn, project_id).map_err(db_err)? {
        Some(p) => crate::mcp::devices_named(&conn, project_id, &p.document),
        None => return Ok(out),
    };
    // Each by the project's name for it: its address, or the name it gave
    // where two devices answer on one address.
    for d in crate::collection_db::query_input(&conn, &run).map_err(db_err)? {
        let known = project::resolve(&all, &d.host)
            .or_else(|_| project::resolve(&all, &corelens_query::adapt::device_name(&d)));
        let Ok(device) = known else { continue };
        let name = device.label();
        if !wanted.contains(name) || out.get(name).is_some_and(|b| b.at_ms >= at_ms) {
            continue;
        }
        let read = corelens_query::adapt(std::slice::from_ref(&d), &[]);
        let Some(tables) = read.now.into_values().next().filter(|t| !t.is_empty()) else {
            continue;
        };
        out.insert(
            name.to_string(),
            Beside {
                tables,
                role: device.field("role").to_string(),
                at_ms,
                collected: true,
            },
        );
    }
    Ok(out)
}

/// The top cause is a warning or worse and sure enough to stop on.
fn confident(report: &Report) -> bool {
    report
        .top_cause()
        .is_some_and(|c| c.severity >= Severity::Warning && c.confidence >= investigate::CONFIDENT)
}

/// Every device reached has been asked as many commands as the budget allows.
fn spent(inputs: &[DeviceInput], budget: Option<usize>) -> bool {
    budget.is_some_and(|b| {
        inputs.iter().all(|d| {
            d.unreachable.is_some()
                || d.outputs
                    .iter()
                    .filter(|o| o.text.is_some())
                    .map(|o| o.command.as_str())
                    .collect::<BTreeSet<_>>()
                    .len()
                    >= b
        })
    })
}

/// The run's most likely cause so far, as a sentence.
fn leader(report: &Report) -> String {
    match report.top_cause() {
        Some(c) => format!(
            "Most likely: {} ({}% confidence).",
            c.title,
            (c.confidence * 100.0).round()
        ),
        None => "No cause found yet.".into(),
    }
}

/// A stage that asked every device: how far the run has got.
fn stage_step(
    kind: &str,
    inputs: &[DeviceInput],
    report: &Report,
    before: &[corelens_diagnose::model::Hypothesis],
) -> TimelineStep {
    let asked: usize = inputs
        .iter()
        .map(|d| d.outputs.iter().filter(|o| o.text.is_some()).count())
        .sum();
    let reached = inputs.iter().filter(|d| d.unreachable.is_none()).count();
    let changed = hypotheses_changed(before, &report.hypotheses);
    TimelineStep {
        at_ms: now_ms(),
        title: format!(
            "{kind} on {reached} of {}",
            corelens_diagnose::report::counted(inputs.len(), "device", "devices")
        ),
        detail: format!(
            "{asked} answers read so far; {}{changed}",
            match report.top_cause() {
                Some(c) => format!(
                    "most likely: {} ({}% confidence)",
                    c.title,
                    (c.confidence * 100.0).round()
                ),
                None => "no cause found yet".into(),
            }
        ),
    }
}

/// A run, start to finish. `progress` hears about every device as it goes;
/// `cancel` stops it, keeping what was read.
pub async fn run(
    host: &Host<'_>,
    project_id: &str,
    args: &RunArgs,
    run_id: &str,
    progress: &(dyn Fn(&Progress) + Send + Sync),
    cancel: watch::Receiver<bool>,
) -> Result<Report, String> {
    let started = now_ms();
    let scope = args.scope()?;
    let depth = args.depth()?;
    let budget = args.budget()?;
    let focus_on = args.specialists()?;
    let state = host.state;
    if state.vault_key.lock().map(|k| k.is_none()).unwrap_or(true) {
        return Err(crate::mcp::vault_closed(
            state,
            "no login can be used and no device can be asked",
            ", then ask again.",
        ));
    }
    let resolved = resolve(state, project_id, &scope, args.port)?;
    let names: Vec<String> = resolved
        .targets
        .iter()
        .map(|t| t.device.label().to_string())
        .collect();
    let base = Progress {
        run_id: run_id.into(),
        project_id: project_id.into(),
        scope: scope.describe(),
        ..Default::default()
    };
    progress(&Progress {
        kind: "started".into(),
        devices: names.clone(),
        total: names.len(),
        ..base.clone()
    });
    crate::applog::info(
        "diagnose",
        &format!(
            "run {run_id}: {} device(s), {:?} run, by {}",
            names.len(),
            depth,
            host.source.kind()
        ),
    );
    let store_keys = crate::mcp::approved_host_keys(state)?;
    // How each device is reached: its login, a manager, SNMP.
    let (reach, kinds) = {
        let conn = state.db.lock().map_err(db_err)?;
        let logins = reach::Logins::read(&conn, project_id);
        let mut all = db::load_project(&conn, project_id)
            .map_err(db_err)?
            .map(|p| project::devices(&p.document))
            .unwrap_or_default();
        project::with_discovered_names(&mut all, &crate::mcp::discovered_names(&conn, project_id));
        let mut r = BTreeMap::new();
        let mut k = BTreeMap::new();
        for t in &resolved.targets {
            let label = t.device.label().to_string();
            r.insert(label.clone(), reach::of(&logins, &all, &t.device));
            k.insert(label, reach::kind_of(&t.device));
        }
        (r, k)
    };
    let in_run: BTreeSet<String> = names.iter().cloned().collect();
    // The online advisory sources, where the person approved them for this
    // run: asked while the devices are, and waited for before judging.
    let advisory_answers = async {
        match args.advisory_approval.as_deref() {
            Some(a) => Some(crate::advisories::for_diagnosis(state, a, &names).await),
            None => None,
        }
    };
    let online_advisories: std::sync::OnceLock<
        BTreeMap<String, corelens_diagnose::advisories::Online>,
    > = std::sync::OnceLock::new();
    let newer_releases = {
        let conn = state.db.lock().map_err(db_err)?;
        crate::releases::newer(&conn, project_id, started).map_err(db_err)?
    };
    let known_beside: std::sync::OnceLock<BTreeMap<String, Beside>> = std::sync::OnceLock::new();
    let sem = Arc::new(Semaphore::new(CONCURRENCY));
    let path_values = resolved.path.as_ref().map(|(_, v)| v.clone());
    let auto = args.auto();
    let mut cancelled;
    let mut inputs: Vec<DeviceInput> = Vec::new();
    let previous = {
        let conn = state.db.lock().map_err(db_err)?;
        store::previous(&conn, project_id, &scope.key(), started).map_err(db_err)?
    };
    let secrets = crate::mcp::vault_secrets(state);
    let redact_fn =
        move |s: &str| redact::gate(s, &secrets).unwrap_or_else(|_| redact::WITHHELD.to_string());
    let templates = host
        .templates
        .as_deref()
        .and_then(corelens_diagnose::parse::templates);
    let lib = Library::embedded();
    let patterns = {
        let conn = state.db.lock().map_err(db_err)?;
        store::patterns_for(&conn, project_id).map_err(db_err)?
    };
    let symptom = args.symptom.clone().filter(|s| !s.trim().is_empty());
    let fixed = Fixed {
        lib,
        links: &resolved.links,
        symptom: symptom.clone().unwrap_or_default(),
        chain: resolved
            .path
            .as_ref()
            .map(|(p, _)| p.chain.iter().map(|s| s.device.clone()).collect())
            .unwrap_or_default(),
        path: resolved.path.is_some(),
        specialists: focus_on.as_deref(),
        budget,
    };
    let asker = Asker {
        host,
        project_id,
        sem,
        store_keys,
        cancel: cancel.clone(),
        base: base.clone(),
        path_values: path_values.clone(),
        progress,
        budget,
        specialists: focus_on.as_deref(),
        reach: &reach,
        kinds: &kinds,
        in_run: &in_run,
    };
    // Devices that answered and then could not be reached again: asked no more.
    let mut lost: BTreeSet<String> = BTreeSet::new();
    // Parsing is CPU work; the run already waited on the network.
    let judge = |inputs: &[DeviceInput],
                 depth: Depth,
                 targeted: bool,
                 cancelled: bool,
                 lost: &BTreeSet<String>|
     -> Report {
        let mut report = corelens_diagnose::diagnose(
            lib,
            &corelens_diagnose::Run {
                id: run_id.into(),
                scope: scope.clone(),
                depth,
                symptom: symptom.clone(),
                started_ms: started,
                finished_ms: now_ms(),
                cancelled,
                devices: inputs,
                links: &resolved.links,
                previous: previous.as_ref(),
                templates,
                redact: &redact_fn,
                path: resolved.path.as_ref().map(|(p, _)| p.clone()),
                path_note: resolved.note.clone(),
                probe: Vec::new(),
                patterns: &patterns,
                specialists: focus_on.as_deref(),
                targeted,
                budget,
                online_advisories: online_advisories.get(),
                newer_releases: Some(&newer_releases),
                beside: known_beside.get(),
            },
        );
        if !lost.is_empty() && !report.hypotheses.is_empty() {
            let hypotheses = investigate::hypotheses(&fixed.ctx(&report, inputs, lost));
            report.hypotheses = hypotheses;
        }
        report
    };
    let mut timeline: Vec<TimelineStep> = Vec::new();
    // The first stage: every device, the depth's commands.
    let first: Vec<Ask<'_>> = resolved
        .targets
        .iter()
        .map(|t| Ask {
            target: t,
            only: None,
            known: None,
        })
        .collect();
    let (got, answers) = tokio::join!(
        asker.ask(&first, depth, per_device(depth), &inputs),
        advisory_answers
    );
    match answers {
        Some(Ok(m)) => {
            let _ = online_advisories.set(m);
        }
        Some(Err(e)) => crate::applog::warn(
            "diagnose",
            &format!("run {run_id}: online advisories not asked: {e}"),
        ),
        None => {}
    }
    lost.extend(merge_stage(&mut inputs, got, &BTreeMap::new()));
    // What the FMCs that manage these devices, and ISE about the client
    // named, say: each a device of its own in the run, read once.
    if !*cancel.borrow() {
        let named: Vec<(String, String)> = resolved
            .targets
            .iter()
            .map(|t| (t.device.label().to_string(), t.address.clone()))
            .collect();
        let path_ask = path_values.as_ref().map(|p| crate::managers::PathAsk {
            src: p.src.clone(),
            dst: p.dst.clone(),
            port: p.port.clone(),
            proto: p.proto.clone(),
        });
        let (managed, covered) = crate::managers::diagnose_inputs_covering(
            state,
            project_id,
            &named,
            path_ask.as_ref(),
            args.client.as_deref(),
            !matches!(host.source, crate::mcp::Source::Operator),
        )
        .await;
        through_fmc(&mut inputs, &covered);
        for d in inputs.iter().filter(|d| {
            covered.contains_key(&d.name) && d.unreachable.is_none() && d.outputs.is_empty()
        }) {
            progress(&Progress {
                kind: "device".into(),
                device: d.name.clone(),
                state: "done".into(),
                ..base.clone()
            });
        }
        for m in managed {
            progress(&Progress {
                kind: "device".into(),
                device: m.name.clone(),
                state: "done".into(),
                ..base.clone()
            });
            inputs.push(m);
        }
    } else {
        through_fmc(&mut inputs, &BTreeMap::new());
    }
    // The Meraki branch: the Dashboard's devices, through its API.
    if !*cancel.borrow() && !resolved.meraki.is_empty() {
        let tell = |device: &str, state: &str| {
            progress(&Progress {
                kind: "device".into(),
                device: device.into(),
                state: state.into(),
                ..base.clone()
            })
        };
        inputs
            .extend(meraki::device_inputs(state, project_id, &resolved.meraki, depth, &tell).await);
    }
    cancelled = *cancel.borrow();
    match beside(state, project_id, &resolved.links, &inputs) {
        Ok(b) => {
            let _ = known_beside.set(b);
        }
        Err(e) => crate::applog::warn(
            "diagnose",
            &format!("run {run_id}: what was read before was not looked up: {e}"),
        ),
    }
    let mut report = judge(&inputs, depth, false, cancelled, &lost);
    timeline.push(stage_step(
        if depth == Depth::Quick {
            "Quick checks"
        } else {
            "Full checks"
        },
        &inputs,
        &report,
        &[],
    ));
    // When the first stage settles nothing: for a complaint, one check at a
    // time from its hypotheses; without one, the rest of every playbook.
    let mut investigation: Option<Investigation> = None;
    let mut fallback = false;
    if auto && !cancelled && !confident(&report) {
        if report.symptom_playbook.is_none() {
            if spent(&inputs, budget) {
                timeline.push(TimelineStep { at_ms: now_ms(), title: "Stopped at the budget".into(), detail: format!("No cause came out with confidence, but every device reached has been asked its {} commands; the rest of the playbook is listed as not asked.", budget.unwrap_or_default()) });
            } else {
                fallback = true;
            }
        } else {
            let mut inv = Investigation::default();
            let mut steps = 0usize;
            let over_budget = format!(
                "over this run's budget of {} commands per device",
                budget.unwrap_or_default()
            );
            let first_plan = investigate::plan(&fixed.ctx(&report, &inputs, &lost));
            timeline.push(TimelineStep {
                at_ms: now_ms(),
                title: "Hypotheses after the quick checks".into(),
                detail: investigate::standing_sentence(&first_plan),
            });
            loop {
                let ctx = fixed.ctx(&report, &inputs, &lost);
                let plan = investigate::plan(&ctx);
                let at_budget = |inv: &mut Investigation,
                                 timeline: &mut Vec<TimelineStep>,
                                 plan: &investigate::Plan| {
                    let best = plan.blocked.first().or(plan.fitting.first());
                    inv.next = best.map(|p| investigate::next_check(p, Some(over_budget.clone())));
                    inv.stopped = format!("Every device that could settle what is still open has been asked this run's budget of {} commands.", budget.unwrap_or_default());
                    timeline.push(TimelineStep {
                        at_ms: now_ms(),
                        title: "Stopped at the budget".into(),
                        detail: format!(
                            "{}{}",
                            inv.stopped,
                            best.map(|p| format!(" The next check would be {}.", p.brief()))
                                .unwrap_or_default()
                        ),
                    });
                };
                if spent(&inputs, budget) {
                    at_budget(&mut inv, &mut timeline, &plan);
                    break;
                }
                if steps >= investigate::MAX_ROUNDS {
                    match plan.fitting.first().or(plan.blocked.first()) {
                        Some(best) => {
                            inv.next = investigate::best_next(&plan, &over_budget);
                            inv.stopped = format!("Stopped after {} checks; what is still open is listed below, with the next check.", investigate::MAX_ROUNDS);
                            timeline.push(TimelineStep {
                                at_ms: now_ms(),
                                title: format!("Stopped after {} checks", investigate::MAX_ROUNDS),
                                detail: format!(
                                    "{} The next check would be {}.",
                                    inv.stopped,
                                    best.brief()
                                ),
                            });
                        }
                        None => fallback = true,
                    }
                    break;
                }
                let probe = if plan.fitting.is_empty() {
                    if !plan.blocked.is_empty() {
                        at_budget(&mut inv, &mut timeline, &plan);
                    } else {
                        fallback = true;
                    }
                    break;
                } else if steps + 1 < investigate::MAX_ROUNDS {
                    plan.fitting[0].clone()
                } else {
                    match investigate::union(&ctx, &plan) {
                        Some(p) => p,
                        None => {
                            fallback = true;
                            break;
                        }
                    }
                };
                steps += 1;
                let rest: Vec<investigate::Probe> = if steps < investigate::MAX_ROUNDS {
                    plan.fitting.iter().skip(1).cloned().collect()
                } else {
                    Vec::new()
                };
                let why = investigate::why_chosen(&probe, plan.fitting.len(), &rest);
                let devices = probe.devices();
                progress(&Progress {
                    kind: "deeper".into(),
                    devices: devices.clone(),
                    total: devices.len(),
                    summary: vec![format!(
                        "Check {steps}: {} on {}",
                        probe.title,
                        devices.join(", ")
                    )],
                    ..base.clone()
                });
                let ids = probe.ids();
                let asks: Vec<Ask<'_>> = resolved
                    .targets
                    .iter()
                    .filter_map(|t| {
                        let only = ids.get(t.device.label())?.clone();
                        let known = inputs
                            .iter()
                            .find(|d| d.name == t.device.label())
                            .map(|d| d.platform.clone())
                            .filter(|p| !p.is_empty());
                        Some(Ask {
                            target: t,
                            only: Some(only),
                            known,
                        })
                    })
                    .collect();
                let got = asker
                    .ask(&asks, Depth::Full, per_device(Depth::Quick), &inputs)
                    .await;
                let gone = merge_stage(&mut inputs, got, &probe.lines);
                lost.extend(gone.iter().cloned());
                cancelled = *cancel.borrow();
                let before = plan.views;
                report = judge(&inputs, Depth::Full, true, cancelled, &lost);
                let after = investigate::views(&fixed.ctx(&report, &inputs, &lost));
                let bore_on: Vec<String> = probe.bearings.iter().map(|b| b.cause.clone()).collect();
                let outcome = investigate::outcome(&before, &after, &bore_on);
                timeline.push(TimelineStep {
                    at_ms: now_ms(),
                    title: format!("Check {steps}: {} on {}", probe.title, devices.join(", ")),
                    detail: format!("{why} Result: {outcome}. {}", leader(&report)),
                });
                inv.rounds.push(investigate::round(
                    steps,
                    &probe,
                    why,
                    investigate::alternatives(&rest),
                    outcome,
                ));
                if cancelled {
                    inv.stopped = "Stopped by the engineer.".into();
                    // Unless what it read settled the run: the check it was
                    // asking, where it did not finish; or, if it did, the
                    // best one left.
                    if !confident(&report) {
                        let unfinished: BTreeSet<String> = gone
                            .into_iter()
                            .filter(|d| probe.lines.contains_key(d))
                            .collect();
                        inv.next = if unfinished.is_empty() {
                            investigate::best_next(
                                &investigate::plan(&fixed.ctx(&report, &inputs, &lost)),
                                &over_budget,
                            )
                        } else {
                            Some(investigate::next_check(&probe.only(&unfinished), None))
                        };
                    }
                    break;
                }
                if confident(&report) {
                    let top = report
                        .causes
                        .first()
                        .map(|c| {
                            format!(
                                "{} ({}% confidence)",
                                c.title,
                                (c.confidence * 100.0).round()
                            )
                        })
                        .unwrap_or_default();
                    inv.stopped = format!(
                        "Settled after {steps} check{}: {top}.",
                        if steps == 1 { "" } else { "s" }
                    );
                    timeline.push(TimelineStep {
                        at_ms: now_ms(),
                        title: "Settled".into(),
                        detail: format!("{} Nothing more is asked.", inv.stopped),
                    });
                    break;
                }
            }
            if fallback {
                inv.stopped = "Every check Corelens has for the complaint's hypotheses was asked; none named a cause with confidence, so the rest of each playbook was asked.".into();
            }
            investigation = Some(inv);
        }
    }
    if fallback {
        let after_checks = investigation.as_ref().is_some_and(|i| !i.rounds.is_empty());
        progress(&Progress {
            kind: "deeper".into(),
            devices: names.clone(),
            total: names.len(),
            summary: vec![
                "The quick checks named no cause with confidence; asking the rest.".into(),
            ],
            ..base.clone()
        });
        timeline.push(TimelineStep { at_ms: now_ms(), title: "Deeper".into(), detail: format!("No cause came out a warning with at least {}% confidence{}, so the rest of each playbook's commands are asked; nothing already answered is asked again.", (investigate::CONFIDENT * 100.0) as u32, if after_checks { " after the open hypotheses were checked" } else { "" }) });
        let asks: Vec<Ask<'_>> = resolved
            .targets
            .iter()
            .map(|t| Ask {
                target: t,
                only: None,
                known: inputs
                    .iter()
                    .find(|d| d.name == t.device.label() && d.unreachable.is_none())
                    .map(|d| d.platform.clone())
                    .filter(|p| !p.is_empty()),
            })
            .collect();
        let planned = remaining_full(&inputs, path_values.as_ref());
        let got = asker
            .ask(&asks, Depth::Full, per_device(Depth::Full), &inputs)
            .await;
        lost.extend(merge_stage(&mut inputs, got, &planned));
        cancelled = *cancel.borrow();
        let before = report.hypotheses.clone();
        report = judge(&inputs, Depth::Full, false, cancelled, &lost);
        timeline.push(stage_step("Full checks", &inputs, &report, &before));
    }
    if let Some(inv) = &mut investigation {
        let views = investigate::views(&fixed.ctx(&report, &inputs, &lost));
        let settled = confident(&report)
            .then(|| report.top_cause().map(|c| c.title.clone()))
            .flatten();
        inv.unknown = investigate::unknowns(&views, settled.as_deref());
        inv.settled = settled.is_some();
        inv.rest_asked = fallback;
        if inv.next.is_none() && !inv.settled {
            inv.by_hand = lib
                .symptoms
                .iter()
                .find(|b| {
                    report
                        .symptom_playbook
                        .as_deref()
                        .and_then(|p| p.split('@').next())
                        == Some(b.id.as_str())
                })
                .map(|b| b.notes.clone())
                .unwrap_or_default();
        }
    }
    report.investigation = investigation;
    report.inside = args
        .investigation_id
        .clone()
        .filter(|id| !id.trim().is_empty());
    report.summary = corelens_diagnose::report::summary(&report);
    report.timeline = timeline;
    assess_plan(&mut report, &inputs);
    if !proposes_plan(host) {
        // Suggestions only: the window offers each to the engineer to
        // propose.
        for s in report
            .plan
            .iter_mut()
            .filter(|s| s.status == StepStatus::Ready)
        {
            s.status = StepStatus::Suggested;
        }
    }
    {
        let conn = state.db.lock().map_err(db_err)?;
        store::put(&conn, project_id, host.source.kind(), &report).map_err(db_err)?;
        let _ = store::prune(&conn, now_ms(), crate::mcp::audit::retention_days(&conn));
    }
    progress(&Progress {
        kind: "finished".into(),
        summary: report.summary.clone(),
        total: names.len(),
        devices: names,
        ..base
    });
    crate::applog::info(
        "diagnose",
        &format!(
            "run {run_id}: {} finding(s), {} cause(s), {} plan step(s){}",
            report.findings.len(),
            report.causes.len(),
            report.plan.len(),
            if cancelled { ", stopped" } else { "" }
        ),
    );
    Ok(report)
}

/// What a later stage adds to what each device answered before.
///
/// A device that answered an earlier stage and cannot be reached by this
/// one stays a reached device: what it answered is kept, and each command
/// this stage meant to ask it (`planned`, by device) is listed as not
/// asked, with why. Those devices are returned, so the run asks them no
/// more. A device first reached by this stage becomes a reached one.
pub(crate) fn merge_stage(
    inputs: &mut Vec<DeviceInput>,
    got: Vec<DeviceInput>,
    planned: &BTreeMap<String, Vec<(String, String)>>,
) -> Vec<String> {
    let mut lost = Vec::new();
    if inputs.is_empty() {
        *inputs = got;
        return lost;
    }
    for g in got {
        let Some(d) = inputs.iter_mut().find(|d| d.name == g.name) else {
            inputs.push(g);
            continue;
        };
        match (&d.unreachable, &g.unreachable) {
            (None, Some(why)) => {
                let wanted = planned.get(&g.name).map(Vec::as_slice).unwrap_or_default();
                d.outputs.retain(|o| {
                    o.text.is_some() || !wanted.iter().any(|(id, _)| *id == o.command_id)
                });
                for (id, line) in wanted {
                    if !d.outputs.iter().any(|o| o.command_id == *id) {
                        d.outputs.push(Output {
                            command_id: id.clone(),
                            command: line.clone(),
                            text: None,
                            error: Some(format!("not asked: {why}")),
                            at_ms: 0,
                        });
                    }
                }
                lost.push(g.name);
            }
            _ => {
                // A command not asked before and asked now replaces its "not asked".
                d.outputs.retain(|o| {
                    o.text.is_some() || !g.outputs.iter().any(|n| n.command_id == o.command_id)
                });
                if d.unreachable.is_some() && g.unreachable.is_none() {
                    d.unreachable = None;
                    d.platform = g.platform;
                    d.class = g.class;
                    d.stored = g.stored;
                    d.via = g.via;
                }
                d.outputs.extend(g.outputs);
            }
        }
    }
    lost
}

/// Per device already identified, what a full stage would still ask it:
/// its playbook's commands at full depth, less the lines it has answered.
fn remaining_full(
    inputs: &[DeviceInput],
    path: Option<&PathValues>,
) -> BTreeMap<String, Vec<(String, String)>> {
    let lib = Library::embedded();
    inputs
        .iter()
        .filter_map(|d| {
            let pb = lib.playbook(&d.platform)?;
            let answered: BTreeSet<&str> = d
                .outputs
                .iter()
                .filter(|o| o.text.is_some())
                .map(|o| o.command.as_str())
                .collect();
            Some((
                d.name.clone(),
                session::plan(pb, Depth::Full, path)
                    .into_iter()
                    .filter(|(_, l)| !answered.contains(l.as_str()))
                    .collect(),
            ))
        })
        .collect()
}

/// What a stage did to the complaint's hypotheses, as a sentence to add.
fn hypotheses_changed(
    before: &[corelens_diagnose::model::Hypothesis],
    after: &[corelens_diagnose::model::Hypothesis],
) -> String {
    let mut found = Vec::new();
    let mut ruled_out = Vec::new();
    for h in after {
        let was = before.iter().find(|b| b.cause == h.cause).map(|b| b.status);
        if was == Some(h.status) {
            continue;
        }
        match h.status {
            HypothesisStatus::Found => found.push(h.title.as_str()),
            HypothesisStatus::RuledOut => ruled_out.push(h.title.as_str()),
            HypothesisStatus::NotChecked | HypothesisStatus::Explained => {}
        }
    }
    let mut out = String::new();
    if !found.is_empty() {
        out.push_str(&format!(". Found: {}", found.join("; ")));
    }
    if !ruled_out.is_empty() {
        out.push_str(&format!(". Ruled out: {}", ruled_out.join("; ")));
    }
    out
}

/// The arguments a plan step proposes with.
fn step_arguments(report: &Report, seq: u32) -> Option<(FixKind, Value)> {
    let step = report.plan.iter().find(|s| s.seq == seq)?;
    let cause = report
        .causes
        .iter()
        .find(|c| c.id == step.cause)
        .map(|c| c.title.clone())
        .unwrap_or_default();
    // The cause names the device at one end; a step at the other says what
    // was found there, so the change is not justified by another's port.
    let here = match step.at_this_end.trim().trim_end_matches('.') {
        "" => String::new(),
        found => format!(". At this end: {found}"),
    };
    let reason = format!(
        "Diagnosis {} — fix plan step {}: {}. Root cause: {cause}{here}.",
        report.id, step.seq, step.title
    );
    Some(match step.kind {
        FixKind::Save => (
            FixKind::Save,
            json!({ "target": step.device, "reason": reason }),
        ),
        FixKind::Change => (
            FixKind::Change,
            json!({ "target": step.device, "commands": step.commands, "reason": reason, "verify_commands": step.verify }),
        ),
        FixKind::Api => (
            FixKind::Api,
            json!({ "target": step.target, "api": step.api, "reason": reason }),
        ),
    })
}

/// Turns one plan step into a pending proposal and waits, as any proposal
/// does, for the engineer's decision. The report names the change before
/// the wait, so the window can open it.
#[cfg(test)]
pub async fn propose_step(
    host: &Host<'_>,
    project_id: &str,
    report_id: &str,
    seq: u32,
) -> Result<String, String> {
    propose_step_told(host, project_id, report_id, seq, &|| {}).await
}

/// Turns one plan step into a pending proposal and waits, as any proposal
/// does, for the engineer's decision. `began` is called once the stored
/// report names the step's proposal, before the device is read for it and
/// long before the engineer decides.
async fn propose_step_told(
    host: &Host<'_>,
    project_id: &str,
    report_id: &str,
    seq: u32,
    began: &(dyn Fn() + Send + Sync),
) -> Result<String, String> {
    let id = changes::fresh_id();
    let (kind, arguments) = {
        let conn = host.state.db.lock().map_err(db_err)?;
        let (_, mut report) = store::get(&conn, report_id)
            .map_err(db_err)?
            .ok_or("That diagnosis is no longer kept.")?;
        let step = report
            .plan
            .iter_mut()
            .find(|s| s.seq == seq)
            .ok_or("That diagnosis has no such step.")?;
        if step.kind == FixKind::Api {
            return Err("That step changes a setting through a vendor's API; it goes to the change path for API settings, not to a device.".into());
        }
        if step.status == StepStatus::Manual
            || step.commands.is_empty() && step.kind == FixKind::Change
        {
            return Err("That step has no commands Corelens can propose; it is for the engineer to do by hand.".into());
        }
        // What an earlier try could not do is no longer what the step says.
        if step.status == StepStatus::NotProposed {
            step.note.clear();
        }
        step.status = StepStatus::Proposed;
        step.proposal_id = Some(id.clone());
        let out = step_arguments(&report, seq).ok_or("That diagnosis has no such step.")?;
        store::put(&conn, project_id, "diagnose", &report).map_err(db_err)?;
        out
    };
    began();
    let body = json!({ "report": report_id, "step": seq, "change": id, "kind": if kind == FixKind::Save { "save" } else { "change" }, "device": arguments.get("target") });
    crate::mcp::ledger::note_logged(
        host.state,
        &crate::mcp::vault_secrets(host.state),
        Some(project_id),
        "diagnose.step_proposed",
        &host.source.describe(),
        body,
    );
    let raw: Raw = match kind {
        FixKind::Save => changes::propose_save_as(host, project_id, &arguments, id.clone()).await,
        FixKind::Change => changes::propose_as(host, project_id, &arguments, id.clone()).await,
        FixKind::Api => return Err("That step is not proposed to a device.".into()),
    };
    match raw.result {
        Ok(_) => Ok(id),
        Err(why) => {
            not_proposed(host, project_id, report_id, seq, &id, &why);
            Err(why)
        }
    }
}

/// The most of a reason a step's note keeps.
const NOT_PROPOSED_CHARS: usize = 300;

/// A step whose proposal ended in an error before any change was recorded
/// under `id` (the device's login failed, the vault was locked, the
/// platform is not one a change is written for): nothing waits for the
/// engineer, so the step says so, with the reason, and can be proposed
/// again. Where a change was recorded the step keeps naming it, and that
/// record says how it ended.
fn not_proposed(host: &Host<'_>, project_id: &str, report_id: &str, seq: u32, id: &str, why: &str) {
    let secrets = crate::mcp::vault_secrets(host.state);
    let reason = crate::mcp::redact::cut(
        &crate::mcp::redact::gate(why.trim(), &secrets)
            .unwrap_or_else(|_| crate::mcp::redact::WITHHELD.to_string())
            .replace('\n', " "),
        NOT_PROPOSED_CHARS,
    );
    let device = {
        let Ok(conn) = host.state.db.lock() else {
            return;
        };
        if changes::store::get(&conn, id).ok().flatten().is_some() {
            return;
        }
        let Some((_, mut report)) = store::get(&conn, report_id).ok().flatten() else {
            return;
        };
        // Only while the step still names this try: one proposed again
        // since belongs to that proposal.
        let Some(step) = report
            .plan
            .iter_mut()
            .find(|s| s.seq == seq && s.proposal_id.as_deref() == Some(id))
        else {
            return;
        };
        step.status = StepStatus::NotProposed;
        step.proposal_id = None;
        step.note = reason.clone();
        let device = step.device.clone();
        if store::put(&conn, project_id, "diagnose", &report).is_err() {
            return;
        }
        device
    };
    crate::mcp::ledger::note_logged(
        host.state,
        &secrets,
        Some(project_id),
        "diagnose.step_not_proposed",
        &host.source.describe(),
        json!({ "report": report_id, "step": seq, "device": device, "why": reason }),
    );
}

/// The steps whose proposal has begun, by report: what a test reads to see
/// which steps of a plan are still waiting for others to finish.
#[cfg(test)]
pub(crate) static PROPOSING: std::sync::Mutex<Vec<(String, u32)>> =
    std::sync::Mutex::new(Vec::new());

/// Where a ready step of a fix plan stands while this app is proposing the
/// plan. Kept in memory by the app that is doing it and never in the
/// stored report: a step still ready that nothing here holds was left by
/// an app closed before its turn came, and nothing is proposing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Queued {
    /// Proposed once the engineer has decided step `after`, the one
    /// before it on the same device, and that step has finished. Let go
    /// of, unproposed, if that step ends without their decision.
    Waits { after: u32 },
    /// Its turn has come: its device is being read for the proposal.
    Proposing,
}

/// The ready steps being proposed, by report and step.
static IN_HAND: Mutex<BTreeMap<(String, u32), Queued>> = Mutex::new(BTreeMap::new());

/// Where a ready step stands, if this app is proposing it.
fn in_hand(report_id: &str, seq: u32) -> Option<Queued> {
    IN_HAND
        .lock()
        .ok()?
        .get(&(report_id.to_string(), seq))
        .copied()
}

/// A step in hand, until this is dropped: however its proposing ends, the
/// step is let go.
struct Held {
    report: String,
    seq: u32,
}

impl Held {
    /// Takes the step, unless something already holds it.
    fn take(report: &str, seq: u32, as_: Queued) -> Option<Self> {
        let mut all = IN_HAND.lock().ok()?;
        let key = (report.to_string(), seq);
        if all.contains_key(&key) {
            return None;
        }
        all.insert(key, as_);
        Some(Self {
            report: report.to_string(),
            seq,
        })
    }

    fn now(&self, as_: Queued) {
        if let Ok(mut all) = IN_HAND.lock() {
            all.insert((self.report.clone(), self.seq), as_);
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Ok(mut all) = IN_HAND.lock() {
            all.remove(&(self.report.clone(), self.seq));
        }
    }
}

/// How a step's turn ended: `None` while it has not, `Some(true)` once the
/// engineer has decided its proposal (and, approved, it was carried out),
/// `Some(false)` when it ended any other way: not proposed, withdrawn, or
/// left until its time ran out.
type Ended = Option<bool>;

/// The last step taken in hand on each device of each report, with what
/// says how its turn ended: the step the next one taken on that device
/// waits for, whichever plan takes it. A step proposed again by itself
/// while another of its device waits for a decision is behind that one.
static TAILS: Mutex<BTreeMap<(String, String), Turn>> = Mutex::new(BTreeMap::new());

/// A step by its number, with what says how its turn ended.
type Turn = (u32, watch::Receiver<Ended>);

/// Whether a turn is over: it said how it ended, or what would have said
/// so is gone.
fn over(rx: &watch::Receiver<Ended>) -> bool {
    rx.borrow().is_some() || rx.has_changed().is_err()
}

/// One step taken in hand.
struct TakenStep {
    step: corelens_diagnose::model::PlanStep,
    /// The step before it on its device whose turn is not over, and what
    /// says how that turn ends.
    before: Option<Turn>,
    held: Held,
    /// Says how this step's own turn ended.
    tell: watch::Sender<Ended>,
}

/// The ready steps of a report taken in hand to be proposed, in the plan's
/// order, each with the step before it on the same device that it waits
/// for. A step something already holds is left to that.
pub(crate) struct Taken {
    report: String,
    steps: Vec<TakenStep>,
}

pub(crate) fn take_plan(report: &Report) -> Taken {
    let mut steps: Vec<TakenStep> = Vec::new();
    let mut ready: Vec<&corelens_diagnose::model::PlanStep> = report
        .plan
        .iter()
        // An API step is the API change path's to propose, not this one's.
        .filter(|s| s.status == StepStatus::Ready && s.kind != FixKind::Api)
        .collect();
    ready.sort_by_key(|s| s.seq);
    let mut tails = TAILS.lock().unwrap_or_else(|e| e.into_inner());
    tails.retain(|_, (_, rx)| !over(rx));
    for step in ready {
        let device = (report.id.clone(), step.device.to_ascii_lowercase());
        let before = tails.get(&device).cloned();
        let as_ = match &before {
            Some((after, _)) => Queued::Waits { after: *after },
            None => Queued::Proposing,
        };
        if let Some(held) = Held::take(&report.id, step.seq, as_) {
            let (tell, ends) = watch::channel(None);
            tails.insert(device, (step.seq, ends));
            steps.push(TakenStep {
                step: step.clone(),
                before,
                held,
                tell,
            });
        }
    }
    Taken {
        report: report.id.clone(),
        steps,
    }
}

/// Takes a report's ready steps in hand and proposes them, as the window's
/// own task does.
#[cfg(test)]
pub(crate) async fn propose_plan(
    host: &Host<'_>,
    project_id: &str,
    report: &Report,
    after: &(dyn Fn(u32) + Send + Sync),
    moved: &(dyn Fn() + Send + Sync),
) {
    propose_taken(host, project_id, take_plan(report), after, moved).await
}

/// Whether the engineer decided the proposal recorded as `id`: approved
/// (and so carried out, however that went) or denied. Not one that was
/// withdrawn or whose time ran out with nobody deciding.
fn decided_by_the_engineer(host: &Host<'_>, id: &str) -> bool {
    host.state
        .db
        .lock()
        .ok()
        .and_then(|conn| changes::store::get(&conn, id).ok().flatten())
        .is_some_and(|c| c.decided_by == "operator")
}

/// Proposes every step taken in hand, each waiting for its own decision.
/// Steps on different devices are proposed side by side; steps on one
/// device in the plan's order, each only once the engineer has decided the
/// one before it on that device and, approved, it has been carried out, so
/// that what a step shows, and is held to, is the configuration the steps
/// before it left: a change's predicted diff, a save's startup against
/// running.
///
/// A step whose turn ended any other way (it could not be proposed, or
/// nobody decided it before its time ran out) lets nothing follow it: the
/// steps behind it on that device are let go of, ready and in nobody's
/// hands, for the engineer to propose. Proposing reads the device, and a
/// device is not logged in to because a clock ran out.
///
/// `after` is told of each step once its proposal has ended; `moved`
/// whenever where a step stands has changed, for whoever shows the plan to
/// read it again.
async fn propose_taken(
    host: &Host<'_>,
    project_id: &str,
    taken: Taken,
    after: &(dyn Fn(u32) + Send + Sync),
    moved: &(dyn Fn() + Send + Sync),
) {
    let report_id = taken.report.as_str();
    moved();
    let futures: Vec<Pin<Box<dyn Future<Output = ()> + Send + '_>>> = taken
        .steps
        .into_iter()
        .map(
            |TakenStep {
                 step,
                 before,
                 held,
                 tell,
             }|
             -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
                let seq = step.seq;
                Box::pin(async move {
                    if let Some((_, mut rx)) = before {
                        // What says how it ended being gone is a turn that
                        // ended without a decision.
                        let decided = rx
                            .wait_for(|ended| ended.is_some())
                            .await
                            .is_ok_and(|ended| *ended == Some(true));
                        if !decided {
                            drop(held);
                            tell.send_replace(Some(false));
                            moved();
                            return;
                        }
                        held.now(Queued::Proposing);
                        moved();
                    }
                    #[cfg(test)]
                    PROPOSING.lock().unwrap().push((report_id.to_string(), seq));
                    // Let go once the stored report names the proposal:
                    // from then on the report and the change say where the
                    // step stands.
                    let held = Mutex::new(Some(held));
                    let began = || {
                        if let Ok(mut h) = held.lock() {
                            h.take();
                        }
                        moved();
                    };
                    let decided =
                        match propose_step_told(host, project_id, report_id, seq, &began).await {
                            Ok(id) => decided_by_the_engineer(host, &id),
                            Err(e) => {
                                crate::applog::info(
                                    "diagnose",
                                    &format!(
                                        "run {report_id} step {seq} not proposed: {}",
                                        e.chars().take(200).collect::<String>()
                                    ),
                                );
                                false
                            }
                        };
                    drop(held);
                    after(seq);
                    tell.send_replace(Some(decided));
                })
            },
        )
        .collect();
    join_all(futures).await;
}

/// Proposes every ready step of a report, on a task of its own, from the
/// window's app handle.
fn spawn_plan(app: &AppHandle, project_id: &str, report: &Report) {
    // Taken before the task starts, so that a report read from now on says
    // where each step stands.
    let taken = take_plan(report);
    let (app, project_id, report) = (app.clone(), project_id.to_string(), report.clone());
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let hub = app.state::<ChangeHub>();
        let emit = |_: &Activity| {};
        let emit_change = |c: &changes::Change| {
            let _ = app.emit(changes::EVENT, c);
        };
        let host = Host {
            state: state.inner(),
            templates: crate::collection::templates_dir(&app).ok(),
            ssh_port: 22,
            emit: &emit,
            changes: Some(hub.inner()),
            emit_change: &emit_change,
            source: Source::Diagnose {
                run: report.id.clone(),
            },
            app: Some(app.clone()),
        };
        let moved = || {
            let _ = app.emit(
                EVENT,
                Progress {
                    run_id: report.id.clone(),
                    project_id: project_id.clone(),
                    kind: "plan".into(),
                    ..Default::default()
                },
            );
        };
        let after = |_: u32| moved();
        propose_taken(&host, &project_id, taken, &after, &moved).await;
    });
}

/// The step a ready one was left behind by, by its number: a step left
/// undecided lets go of every later one on its device, so those between
/// that were let go with it, and those to be done by hand, are passed over.
/// `status` is that of the change a step was proposed as.
fn left_by(
    report: &Report,
    step: &corelens_diagnose::model::PlanStep,
    status: &dyn Fn(&corelens_diagnose::model::PlanStep) -> Option<changes::ChangeStatus>,
) -> Option<u32> {
    use changes::ChangeStatus;
    let mut before: Vec<_> = report
        .plan
        .iter()
        .filter(|b| b.seq < step.seq && b.device.eq_ignore_ascii_case(&step.device))
        .collect();
    before.sort_by_key(|b| std::cmp::Reverse(b.seq));
    let last = before
        .into_iter()
        .find(|b| !matches!(b.status, StepStatus::Ready | StepStatus::Manual))?;
    matches!(
        status(last)?,
        ChangeStatus::TimedOut | ChangeStatus::Withdrawn
    )
    .then_some(last.seq)
}

/// What became of a change that was approved and ran, by what its devices
/// hold now: the change's own status stays as its run ended, whatever was
/// rolled back or kept since.
fn carried_out(c: &changes::Change) -> &'static str {
    use changes::TargetStatus as T;
    let approved: Vec<T> = c
        .targets
        .iter()
        .map(|t| t.status)
        .filter(|s| *s != T::Denied)
        .collect();
    let any = |s: T| approved.contains(&s);
    let done = c.status == changes::ChangeStatus::Done;
    if any(T::RollbackFailed) {
        "approved, but its rollback failed: some of its lines may still be on the device"
    } else if any(T::KeepFailed) {
        "approved, but its checks failed and keeping it did not go through: read the device before relying on it"
    } else if any(T::Interrupted) {
        "approved, but it was interrupted: read the device before relying on it"
    } else if any(T::VerifyFailed) {
        "approved, but held by its checks: its lines are still on the device"
    } else if any(T::DeviceRollingBack) {
        "approved, but it was not confirmed: the device is putting it back by itself"
    } else if any(T::Kept) {
        "approved, and kept although its checks failed"
    } else if any(T::RolledBack) && done {
        "approved, carried out and rolled back since"
    } else if any(T::RolledBack) {
        "approved, but it failed and was rolled back"
    } else if any(T::PushFailed) {
        "approved, but it did not go through: none of its lines is left on the device"
    } else if any(T::SaveFailed) {
        "approved, but the save failed"
    } else if done {
        "approved and carried out"
    } else {
        "approved, but it failed"
    }
}

/// Where each step of a report's plan stands now, in words, as the record
/// of its change says: the stored report knows only that it was proposed.
/// What the window's plan shows, for the report as a file and as a model
/// reads it.
pub(crate) fn steps_now(
    conn: &rusqlite::Connection,
    report: &Report,
) -> corelens_diagnose::report::StepsNow {
    use changes::api::model::ApiStatus;
    use changes::ChangeStatus;
    let record = |id: &str| changes::store::get(conn, id).ok().flatten();
    let mut out = BTreeMap::new();
    for s in &report.plan {
        let words = if let Some(id) = &s.api_proposal_id {
            let Some(c) = changes::api::store::get(conn, id).ok().flatten() else {
                continue;
            };
            let said = match c.status {
                ApiStatus::Pending => "proposed, waiting for approval in Corelens",
                ApiStatus::Denied => "denied, so nothing was sent",
                ApiStatus::Running => "approved, being made",
                ApiStatus::Verified => "approved, made and read back as expected",
                ApiStatus::Failed => "approved, but it failed",
                ApiStatus::RollbackFailed => {
                    "approved, but it failed and not everything could be put back"
                }
                ApiStatus::RolledBack => "approved, made and rolled back since",
                ApiStatus::Interrupted => "interrupted when Corelens closed",
                ApiStatus::Unverified => "approved and made, but it could not be read back",
                ApiStatus::NotDeployed => "approved and made on the FMC, not deployed",
            };
            format!("{said} (change {id})")
        } else if let Some(id) = s
            .proposal_id
            .as_ref()
            .filter(|_| s.status == StepStatus::Proposed)
        {
            let Some(c) = record(id) else { continue };
            let said = match c.status {
                ChangeStatus::Pending => "proposed, waiting for approval in Corelens",
                ChangeStatus::Denied => "denied, so nothing was sent",
                ChangeStatus::TimedOut => "not decided in time, so nothing was sent",
                ChangeStatus::Withdrawn => "withdrawn before it was decided, so nothing was sent",
                ChangeStatus::Running => "approved, being carried out",
                ChangeStatus::Done | ChangeStatus::Failed => carried_out(&c),
                ChangeStatus::Interrupted => "interrupted when Corelens closed",
            };
            format!("{said} (change {id})")
        } else if s.status == StepStatus::Ready && s.kind != FixKind::Api {
            match in_hand(&report.id, s.seq) {
                Some(Queued::Proposing) => "being proposed".into(),
                Some(Queued::Waits { after }) => {
                    format!("not proposed yet: it waits for step {after}")
                }
                // Left by a step before it on its device, or by an app
                // closed before its turn.
                None => match left_by(report, s, &|b| {
                    Some(record(b.proposal_id.as_deref()?)?.status)
                }) {
                    Some(before) => format!("not proposed: step {before} was left undecided"),
                    None => "not proposed".into(),
                },
            }
        } else {
            continue;
        };
        out.insert(s.seq, words);
    }
    out
}

/// A report as the model is handed it. The report is kept whole for the
/// window; while connected devices are closed to the AI, the endpoint MAC
/// addresses and user names ISE gave it, and those of the run it is
/// compared with, are masked everywhere they appear, the way the Meraki
/// tools mask clients.
pub(crate) fn for_model(conn: &rusqlite::Connection, project: &str, report: &Report) -> String {
    let steps = steps_now(conn, report);
    if crate::connected::ai_refused(conn).is_none() {
        return corelens_diagnose::report::for_model_now(project, report, &steps);
    }
    let mut ids = ise_identities(report);
    if let Some((_, previous)) = report
        .diff
        .as_ref()
        .and_then(|d| store::get(conn, &d.previous_id).ok().flatten())
    {
        ids.extend(ise_identities(&previous));
    }
    match masked(report, &ids) {
        Some(r) => corelens_diagnose::report::for_model_now(project, &r, &steps),
        None => "The report could not be masked for the model, so it is not shown here; the engineer can read it in Corelens.".into(),
    }
}

/// The endpoint MAC addresses and user names ISE answered in a report:
/// its ISE findings' fields and the rows of its ISE devices' tables.
fn ise_identities(report: &Report) -> BTreeMap<String, String> {
    let mask = crate::mcp::meraki_tools::Mask { on: true };
    let mut out = BTreeMap::new();
    let mut add = |fields: &BTreeMap<String, String>| {
        for (k, v) in fields {
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            match k.as_str() {
                "mac" => {
                    out.insert(v.to_string(), mask.mac(v));
                }
                "user" => {
                    out.insert(v.to_string(), mask.user(v));
                }
                _ => {}
            }
        }
    };
    for f in report
        .findings
        .iter()
        .filter(|f| f.check.starts_with("aaa.ise_"))
    {
        add(&f.fields);
    }
    for d in report.devices.iter().filter(|d| d.platform == "cisco_ise") {
        for rows in report
            .tables
            .get(&d.name)
            .into_iter()
            .flat_map(|t| t.values())
        {
            rows.iter().for_each(&mut add);
        }
    }
    out
}

/// A copy of a report with each identity replaced in every text it holds,
/// whatever its case; a MAC address also in its other spellings.
fn masked(report: &Report, ids: &BTreeMap<String, String>) -> Option<Report> {
    if ids.is_empty() {
        return Some(report.clone());
    }
    let mut spelled: Vec<(String, &String)> = Vec::new();
    for (id, mask) in ids {
        spelled.push((id.clone(), mask));
        if let Some(m) = corelens_meraki::troubleshoot::normal_mac(id) {
            let hex: String = m.chars().filter(|c| *c != ':').collect();
            spelled.push((m.replace(':', "-"), mask));
            spelled.push((m.clone(), mask));
            spelled.push((format!("{}.{}.{}", &hex[..4], &hex[4..8], &hex[8..]), mask));
        }
    }
    // The longest first, so no identity is replaced inside a longer one.
    spelled.sort_by_key(|(s, _)| std::cmp::Reverse(s.len()));
    let pattern = spelled
        .iter()
        .map(|(s, _)| {
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            format!(
                "{}{}{}",
                if word(s.chars().next()) { r"\b" } else { "" },
                regex::escape(s),
                if word(s.chars().last()) { r"\b" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("|");
    let re = regex::RegexBuilder::new(&pattern)
        .case_insensitive(true)
        .build()
        .ok()?;
    let lookup: BTreeMap<String, &String> = spelled
        .iter()
        .map(|(s, m)| (s.to_lowercase(), *m))
        .collect();
    fn walk(v: &mut Value, re: &regex::Regex, lookup: &BTreeMap<String, &String>) {
        match v {
            Value::String(s) => {
                if re.is_match(s) {
                    *s = re
                        .replace_all(s, |c: &regex::Captures<'_>| {
                            lookup
                                .get(&c[0].to_lowercase())
                                .map(|m| m.to_string())
                                .unwrap_or_else(|| "[masked]".into())
                        })
                        .into_owned();
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, re, lookup)),
            // Keys are field, device and command names, never an identity.
            Value::Object(m) => m.values_mut().for_each(|x| walk(x, re, lookup)),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(report).ok()?;
    walk(&mut v, &re, &lookup);
    serde_json::from_value(v).ok()
}

/// `run_diagnostic`, for an MCP client or the chat.
pub async fn tool(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    tool_counted(host, project_id, arguments).await.0
}

/// [`tool`], with the commands this run itself sent to devices: none for
/// a call that ended before any device was asked.
pub async fn tool_counted(host: &Host<'_>, project_id: &str, arguments: &Value) -> (Raw, u32) {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    let args: RunArgs = match tools::args("run_diagnostic", arguments) {
        Ok(a) => a,
        Err(e) => {
            raw.result = Err(e);
            return (raw, 0);
        }
    };
    let run_id = new_run_id();
    let hub = host.app.as_ref().map(|a| a.state::<DiagnoseHub>());
    let cancel = hub
        .as_ref()
        .map(|h| h.register(&run_id))
        .unwrap_or_else(|| watch::channel(false).1);
    let app = host.app.clone();
    let emit = move |p: &Progress| {
        if let Some(a) = &app {
            let _ = a.emit(EVENT, p);
        }
    };
    let result = run(host, project_id, &args, &run_id, &emit, cancel).await;
    if let Some(h) = &hub {
        h.done(&run_id);
    }
    raw.command = args.scope.clone();
    let propose = proposes_plan(host);
    let sent = result
        .as_ref()
        .map(|r| r.devices.iter().map(|d| d.commands_run as u32).sum())
        .unwrap_or(0);
    raw.result = result.map(|report| {
        raw.device = report.devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>().join(", ");
        // `run` leaves a diagnose-only AI's steps as suggestions.
        let suggested = report.plan.iter().any(|s| s.status == StepStatus::Suggested);
        let ready = report.plan.iter().any(|s| s.status == StepStatus::Ready);
        if let (true, Some(app)) = (propose, &host.app) {
            spawn_plan(app, project_id, &report);
        }
        let mut text = match host.state.db.lock() {
            Ok(c) => {
                let name = db::load_project(&c, project_id).ok().flatten().map(|p| p.meta.name).unwrap_or_default();
                for_model(&c, &name, &report)
            }
            Err(_) => "The report could not be read back for the model: the database is busy.".into(),
        };
        if !propose && suggested {
            text.push_str("This AI is set to diagnose only, so the fix plan's steps are suggestions only: none was proposed, and none may be. Give them to the engineer as recommendations with their commands; the engineer proposes a step from the report in Corelens if it is wanted.\n");
        } else if propose && host.app.is_some() && ready {
            text.push_str("The ready plan steps are being proposed in Corelens now, each as its own pending proposal for the engineer to approve or deny, the steps on one device one after another in the plan's order; do not propose them again.\n");
        }
        text
    });
    (raw, sent)
}

/// Whether the fix plan of a diagnosis run for `host` is proposed: not
/// for an AI set to diagnose only, whose plan is given as suggestions.
pub(crate) fn proposes_plan(host: &Host<'_>) -> bool {
    match &host.source {
        Source::Chat { provider, .. } => crate::ai::may_change(host.state, provider),
        _ => true,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetArgs {
    #[serde(default)]
    diagnosis_id: Option<String>,
}

/// `get_diagnosis`: a stored report, with where each plan step's proposal
/// stands now.
pub fn get_tool(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = (|| {
        let args: GetArgs = tools::args("get_diagnosis", arguments)?;
        let conn = host.state.db.lock().map_err(db_err)?;
        let report = match args
            .diagnosis_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(id) => match store::get(&conn, id).map_err(db_err)? {
                Some((p, r)) if p == project_id => r,
                _ => return Err(format!("There is no diagnosis {id} in the open project.")),
            },
            None => {
                let newest = store::list(&conn, project_id, 1).map_err(db_err)?;
                let id = newest.first().map(|s| s.id.clone()).ok_or(
                    "No diagnosis has been run in the open project yet; run_diagnostic runs one.",
                )?;
                store::get(&conn, &id)
                    .map_err(db_err)?
                    .map(|(_, r)| r)
                    .ok_or("That diagnosis is no longer kept.")?
            }
        };
        let name = db::load_project(&conn, project_id)
            .ok()
            .flatten()
            .map(|p| p.meta.name)
            .unwrap_or_default();
        let mut text = for_model(&conn, &name, &report);
        for step in report.plan.iter().filter(|s| s.proposal_id.is_some()) {
            let id = step.proposal_id.as_deref().unwrap_or("");
            let now = changes::store::get(&conn, id)
                .ok()
                .flatten()
                .map(|c| c.status.as_str())
                .unwrap_or("not found");
            text.push_str(&format!(
                "Plan step {} (change {id}) is {now} now.\n",
                step.seq
            ));
        }
        Ok(text)
    })();
    raw
}

fn new_run_id() -> String {
    format!("d{}", &uuid::Uuid::new_v4().simple().to_string()[..7])
}

// ---- What the window calls ----

/// Starts a run from the window; its progress and report arrive as events.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn diagnose_start(
    app: AppHandle,
    scope: String,
    site: Option<String>,
    targets: Option<Vec<String>>,
    src: Option<String>,
    dst: Option<String>,
    port: Option<u16>,
    depth: Option<String>,
    symptom: Option<String>,
    budget: Option<usize>,
    specialists: Option<Vec<String>>,
    client: Option<String>,
    advisory_approval: Option<String>,
) -> CmdResult<String> {
    let args = RunArgs {
        scope,
        site,
        targets,
        src,
        dst,
        port,
        depth,
        symptom,
        budget,
        investigation_id: None,
        specialists,
        client: client
            .map(|c| c.trim().chars().take(128).collect())
            .filter(|c: &String| !c.is_empty()),
        advisory_approval: advisory_approval.filter(|a| !a.trim().is_empty()),
    };
    let state = app.state::<AppState>();
    crate::licence::permit(&state, crate::licence::Action::Diagnose)?;
    let project_id = open_project(&state).ok_or("Open a project first.")?;
    args.scope()?;
    args.depth()?;
    args.budget()?;
    args.specialists()?;
    // A run logs in to every device of its scope. One at a time from the
    // window, and so many a minute: started in a loop, they used to run
    // side by side with nothing counting them.
    if app.state::<DiagnoseHub>().is_running() {
        return Err("A diagnosis is still running. Wait for it, or press Stop and start again once it has stopped.".into());
    }
    state.limiter.allow(crate::ratelimit::Job::Diagnose)?;
    let run_id = new_run_id();
    let cancel = app.state::<DiagnoseHub>().register(&run_id);
    let id = run_id.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let hub = app.state::<ChangeHub>();
        let emit = |_: &Activity| {};
        let emit_change = |c: &changes::Change| {
            let _ = app.emit(changes::EVENT, c);
        };
        let host = Host {
            state: state.inner(),
            templates: crate::collection::templates_dir(&app).ok(),
            ssh_port: 22,
            emit: &emit,
            changes: Some(hub.inner()),
            emit_change: &emit_change,
            source: Source::Operator,
            app: Some(app.clone()),
        };
        let progress = |p: &Progress| {
            let _ = app.emit(EVENT, p);
        };
        match run(&host, &project_id, &args, &id, &progress, cancel).await {
            Ok(report) => spawn_plan(&app, &project_id, &report),
            Err(e) => {
                let secrets = crate::mcp::vault_secrets(&state);
                let _ = app.emit(
                    EVENT,
                    Progress {
                        run_id: id.clone(),
                        project_id,
                        kind: "failed".into(),
                        error: redact::gate(&e, &secrets)
                            .unwrap_or_else(|_| redact::WITHHELD.into()),
                        ..Default::default()
                    },
                );
            }
        }
        app.state::<DiagnoseHub>().done(&id);
    });
    Ok(run_id)
}

/// What one platform's playbook asks at a depth, before anything is sent.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPlatform {
    pub platform: String,
    pub title: String,
    /// The commands asked first, and for `auto` the ones asked only when
    /// those name no cause.
    pub first: Vec<String>,
    pub then: Vec<String>,
}

/// The commands a run at this depth would send, per platform, each once,
/// with a path's own commands left out (they need the path's values).
pub fn preview(
    depth: &str,
    specialists: Option<Vec<String>>,
) -> Result<Vec<PreviewPlatform>, String> {
    let args = RunArgs {
        scope: "project".into(),
        depth: Some(depth.into()),
        specialists,
        ..Default::default()
    };
    let first_depth = args.depth()?;
    let only = args.specialists()?;
    let lib = Library::embedded();
    Ok(lib
        .playbooks
        .iter()
        // An API playbook asks no device anything.
        .filter(|pb| !pb.reads_over_api())
        .map(|pb| {
            let narrowed = only
                .as_deref()
                .map(|ids| lib.commands_for_specialists(pb, ids));
            let unique = |v: Vec<(String, String)>| {
                let mut seen = BTreeSet::new();
                v.into_iter()
                    .filter(|(id, _)| narrowed.as_ref().is_none_or(|n| n.contains(id)))
                    .map(|(_, l)| l)
                    .filter(|l| seen.insert(l.clone()))
                    .collect::<Vec<_>>()
            };
            let first = unique(session::plan(pb, first_depth, None));
            let then = if args.auto() {
                unique(session::plan(pb, Depth::Full, None))
                    .into_iter()
                    .filter(|l| !first.contains(l))
                    .collect()
            } else {
                Vec::new()
            };
            PreviewPlatform {
                platform: pb.platform.clone(),
                title: pb.name.clone(),
                first,
                then,
            }
        })
        .collect())
}

#[tauri::command]
pub fn diagnose_preview(
    depth: String,
    specialists: Option<Vec<String>>,
) -> CmdResult<Vec<PreviewPlatform>> {
    preview(&depth, specialists)
}

/// The domain specialists a run can be focused on, for the form.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecialistInfo {
    pub id: String,
    pub title: String,
    pub about: String,
}

#[tauri::command]
pub fn diagnose_specialists() -> Vec<SpecialistInfo> {
    Library::embedded()
        .specialists
        .specialists
        .iter()
        .map(|s| SpecialistInfo {
            id: s.id.clone(),
            title: s.title.clone(),
            about: s.about.clone(),
        })
        .collect()
}

#[tauri::command]
pub fn diagnose_cancel(hub: State<'_, DiagnoseHub>, run_id: String) -> CmdResult<bool> {
    Ok(hub.cancel(&run_id))
}

#[tauri::command(async)]
pub fn diagnose_list(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> CmdResult<Vec<store::Summary>> {
    let Some(project) = open_project(&state) else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    store::list(&conn, &project, limit.unwrap_or(50).clamp(1, 500)).map_err(db_err)
}

/// Keeps a plan step's fix as a pattern, at the engineer's word: the
/// complaint's kind (its symptom playbook), the cause and the commands.
/// Only a fix that was approved, pushed and verified on every device it
/// touched can be kept.
pub(crate) fn save_pattern(
    state: &AppState,
    project: &str,
    run_id: &str,
    seq: u32,
) -> Result<Vec<corelens_diagnose::model::PatternIn>, String> {
    let conn = state.db.lock().map_err(db_err)?;
    let report = match store::get(&conn, run_id).map_err(db_err)? {
        Some((p, r)) if p == project => r,
        _ => return Err("That diagnosis is not one of the open project's.".into()),
    };
    let step = report
        .plan
        .iter()
        .find(|s| s.seq == seq)
        .ok_or("That fix is not in the diagnosis's plan.")?;
    let id = step
        .proposal_id
        .as_deref()
        .ok_or("That fix was never proposed, so it was never verified.")?;
    let change = changes::store::get(&conn, id)
        .map_err(db_err)?
        .ok_or("The change behind that fix is no longer in the record.")?;
    let verified = change.status == changes::ChangeStatus::Done
        && !change.targets.is_empty()
        && change.targets.iter().all(|t| {
            matches!(
                t.status,
                changes::TargetStatus::Verified | changes::TargetStatus::Saved
            )
        });
    if !verified {
        return Err("Only a fix that was approved, pushed and verified on every device can be kept as a pattern.".into());
    }
    let playbook = report.symptom_playbook.as_deref().and_then(|p| p.split('@').next()).filter(|p| !p.is_empty()).ok_or("This diagnosis had no complaint, so there is nothing to recognise the pattern by next time.")?;
    let cause = step.cause.split('|').next().unwrap_or_default();
    let platform = report
        .devices
        .iter()
        .find(|d| d.name == step.device)
        .map(|d| d.platform.as_str())
        .unwrap_or("");
    store::save_pattern(
        &conn,
        &store::NewPattern {
            saved_ms: now_ms(),
            project_id: project,
            playbook,
            cause,
            platform,
            symptom: report.symptom.as_deref().unwrap_or(""),
            commands: &step.commands,
            run_id,
            step: seq,
        },
    )
    .map_err(db_err)?;
    store::patterns_for(&conn, project).map_err(db_err)
}

#[tauri::command(async)]
pub fn diagnose_pattern_save(
    state: State<'_, AppState>,
    run_id: String,
    seq: u32,
) -> CmdResult<Vec<corelens_diagnose::model::PatternIn>> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    let project = open_project(&state).ok_or("Open a project first.")?;
    let out = save_pattern(&state, &project, &run_id, seq)?;
    crate::applog::info(
        "diagnose",
        &format!("a pattern was saved from run {run_id}"),
    );
    Ok(out)
}

#[tauri::command(async)]
pub fn diagnose_patterns(
    state: State<'_, AppState>,
) -> CmdResult<Vec<corelens_diagnose::model::PatternIn>> {
    let project = open_project(&state).unwrap_or_default();
    let conn = state.db.lock().map_err(db_err)?;
    store::patterns_for(&conn, &project).map_err(db_err)
}

#[tauri::command(async)]
pub fn diagnose_pattern_delete(
    state: State<'_, AppState>,
    id: i64,
) -> CmdResult<Vec<corelens_diagnose::model::PatternIn>> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    let project = open_project(&state).ok_or("Open a project first.")?;
    let conn = state.db.lock().map_err(db_err)?;
    if store::delete_pattern(&conn, id, &project).map_err(db_err)? == 0 {
        return Err("Only a pattern kept in the open project can be deleted from it.".into());
    }
    store::patterns_for(&conn, &project).map_err(db_err)
}

/// A report as the window is given it: the stored report, and where each
/// step of its plan that is still ready stands in the plan this app is
/// proposing. A ready step `queue` does not name is one nothing is
/// proposing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    #[serde(flatten)]
    pub report: Report,
    pub queue: BTreeMap<u32, Queued>,
    /// What became of each step proposed through a vendor's API, as the
    /// record of its change says now. The window is told of the other
    /// changes as they move.
    pub api: BTreeMap<u32, changes::api::model::ApiStatus>,
}

fn api_now(
    conn: &rusqlite::Connection,
    report: &Report,
) -> BTreeMap<u32, changes::api::model::ApiStatus> {
    report
        .plan
        .iter()
        .filter_map(|s| {
            let id = s.api_proposal_id.as_deref()?;
            let c = changes::api::store::get(conn, id).ok().flatten()?;
            Some((s.seq, c.status))
        })
        .collect()
}

/// Where each ready step of a report stands in the plan being proposed.
fn queue_of(report: &Report) -> BTreeMap<u32, Queued> {
    report
        .plan
        .iter()
        .filter(|s| s.status == StepStatus::Ready)
        .filter_map(|s| Some((s.seq, in_hand(&report.id, s.seq)?)))
        .collect()
}

/// One of the open project's reports, as it is stored.
fn stored_report(state: &AppState, run_id: &str) -> CmdResult<Report> {
    let project = open_project(state).ok_or("Open a project first.")?;
    let conn = state.db.lock().map_err(db_err)?;
    match store::get(&conn, run_id).map_err(db_err)? {
        Some((p, r)) if p == project => Ok(r),
        _ => Err("That diagnosis is not one of the open project's.".into()),
    }
}

#[tauri::command(async)]
pub fn diagnose_get(state: State<'_, AppState>, run_id: String) -> CmdResult<Shown> {
    let report = stored_report(&state, &run_id)?;
    let api = api_now(&*state.db.lock().map_err(db_err)?, &report);
    Ok(Shown {
        queue: queue_of(&report),
        api,
        report,
    })
}

/// A report as Markdown, for the page to save.
#[tauri::command(async)]
pub fn diagnose_export_md(state: State<'_, AppState>, run_id: String) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let report = stored_report(&state, &run_id)?;
    export_md(&state, &report)
}

/// The open project's report as Markdown, its plan as it stands now.
pub(crate) fn export_md(state: &AppState, report: &Report) -> CmdResult<String> {
    let project = open_project(state).unwrap_or_default();
    let conn = state.db.lock().map_err(db_err)?;
    let name = db::load_project(&conn, &project)
        .ok()
        .flatten()
        .map(|p| p.meta.name)
        .unwrap_or_default();
    Ok(corelens_diagnose::report::markdown_now(
        &name,
        report,
        &steps_now(&conn, report),
    ))
}

/// A report as a PDF, for the page to save. `map_svg` is the page's
/// drawing of the report on the map, built from the document and the
/// report; where the page sends one it is the PDF's last page.
#[tauri::command(async)]
pub fn diagnose_export_pdf(
    state: State<'_, AppState>,
    run_id: String,
    map_svg: Option<String>,
) -> CmdResult<Vec<u8>> {
    let md = diagnose_export_md(state, run_id)?;
    pdf::report_pdf(&md, map_svg.as_deref())
}

/// Makes one step of a stored report ready to be proposed again, and gives
/// the report with that step alone as its plan: what [`spawn_plan`] then
/// takes in hand. Behind any step of its device whose turn is not over.
fn again(state: &AppState, project_id: &str, run_id: &str, seq: u32) -> CmdResult<Report> {
    let conn = state.db.lock().map_err(db_err)?;
    let (p, mut report) = store::get(&conn, run_id)
        .map_err(db_err)?
        .ok_or("That diagnosis is no longer kept.")?;
    if p != project_id {
        return Err("That diagnosis is not one of the open project's.".into());
    }
    let step = report
        .plan
        .iter_mut()
        .find(|s| s.seq == seq)
        .ok_or("That diagnosis has no such step.")?;
    if step.status == StepStatus::Manual {
        return Err("That step is for the engineer to do by hand.".into());
    }
    // One proposal a step: what is waiting its turn, or having its
    // device read, is not proposed a second time beside that.
    if step.status == StepStatus::Ready && in_hand(run_id, seq).is_some() {
        return Err("That step is already being proposed.".into());
    }
    step.status = StepStatus::Ready;
    step.proposal_id = None;
    let step = step.clone();
    store::put(&conn, project_id, "diagnose", &report).map_err(db_err)?;
    Ok(Report {
        plan: vec![step],
        ..report
    })
}

/// Proposes one step again (its proposal was denied or timed out), or for
/// the first time where nothing proposed it. Where another step of its
/// device is being proposed or waits for a decision, this one waits for
/// that one, as it would in the plan.
#[tauri::command]
pub async fn diagnose_propose(app: AppHandle, run_id: String, seq: u32) -> CmdResult<()> {
    let state = app.state::<AppState>();
    crate::licence::permit(&state, crate::licence::Action::Proposal)?;
    let project_id = open_project(&state).ok_or("Open a project first.")?;
    let one = again(&state, &project_id, &run_id, seq)?;
    spawn_plan(&app, &project_id, &one);
    Ok(())
}

#[tauri::command(async)]
pub fn diagnose_clear(state: State<'_, AppState>) -> CmdResult<usize> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    let Some(project) = open_project(&state) else {
        return Ok(0);
    };
    let conn = state.db.lock().map_err(db_err)?;
    store::clear(&conn, Some(&project)).map_err(db_err)
}
