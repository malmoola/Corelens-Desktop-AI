//! The path kinds: reachable, isolated and only_through.
//!
//! Each endpoint is expanded to its representatives and every pair is
//! traced over the run with the path builder (`corelens_path::run`), with
//! anything the evaluation marks down. A verdict is read from how each
//! branch of each trace ends:
//!
//! - `reachable` passes only if every branch is delivered; a branch dropped
//!   or denied fails it; one that leaves the collected network, needs a
//!   table that was not collected, or loops leaves it unjudged.
//! - `isolated` passes only if every branch is denied by a firewall or
//!   dropped at a collected device; a delivered branch fails it; the rest
//!   leave it unjudged.
//! - `only_through` passes only if every delivered branch, equal-cost ones
//!   included, crosses `via`; one that avoids it fails it; with no branch
//!   delivered it is unjudged.
//!
//! A pass says which representatives it passed for. A trace follows only
//! the routes the devices held when collected: "no path in the collected
//! routes" never means a routing protocol could not find one.

use std::cell::OnceCell;

use corelens_path::compare::routers;
use corelens_path::firewall::Verdict as FwVerdict;
use corelens_path::walk::{Decision, DownLink, Ending, Hop, Path, Request, Trace};
use corelens_path::Net;
use corelens_topology::identity::name_key;
use serde::{Deserialize, Serialize};

use crate::eval::{dedup, unjudged, Over};
use crate::expand::{Endpoint, Representative, HOSTS_PER_PREFIX};
use crate::model::{Cite, Failure, Verdict};

/// What `only_through` must cross.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Via {
    /// A collected device, by name: a router on the path or a switch
    /// between two of them.
    Device(String),
    /// A firewall zone (a PAN-OS or FortiOS zone, an ASA interface's
    /// nameif) the path enters or leaves.
    Zone(String),
}

impl Via {
    pub fn words(&self) -> String {
        match self {
            Via::Device(d) => d.clone(),
            Via::Zone(z) => format!("zone {z}"),
        }
    }
}

/// What an evaluation marks down: the path what-if.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WhatIf {
    pub down_devices: Vec<String>,
    pub down_links: Vec<DownLink>,
}

impl WhatIf {
    pub fn is_empty(&self) -> bool {
        self.down_devices.is_empty() && self.down_links.is_empty()
    }
}

/// Which path kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    Reachable,
    Isolated,
    OnlyThrough,
}

/// A flow to judge: both ends and what the packet is.
pub struct Flow<'f> {
    pub from: &'f Endpoint,
    pub to: &'f Endpoint,
    pub vrf: &'f Option<String>,
    pub protocol: &'f Option<String>,
    pub port: &'f Option<u16>,
}

/// One pair of representatives traced.
struct Pair {
    from: String,
    to: String,
    trace: Trace,
}

/// What a path verdict comes with.
pub struct Judged {
    pub verdict: Verdict,
    pub representatives: Vec<Representative>,
    pub notes: Vec<String>,
}

/// The model of the run the path kinds trace over, built once.
pub(crate) type NetCell = OnceCell<Net>;

fn delivered(e: &Ending) -> bool {
    matches!(e, Ending::Delivered { .. })
}

/// A firewall on the branch whose policy could not be decided.
fn undecided(p: &Path) -> Option<&Hop> {
    p.hops.iter().find(|h| {
        h.firewall
            .as_ref()
            .is_some_and(|f| f.verdict == FwVerdict::Undetermined)
    })
}

/// How a branch ends, in words.
fn ending_words(e: &Ending) -> String {
    match e {
        Ending::Delivered {
            device: Some(d), ..
        } => format!("delivered at {d}"),
        Ending::Delivered {
            endpoint: Some(p), ..
        } => format!("delivered on {} {}", p.switch, p.port),
        Ending::Delivered { .. } => "delivered".into(),
        Ending::Dropped { at, reason } => {
            format!("dropped at {at}: {}", reason.trim_end_matches('.'))
        }
        Ending::Denied {
            at,
            policy: Some(p),
        } => format!("denied at {at} by {p}"),
        Ending::Denied { at, policy: None } => format!("denied at {at}"),
        Ending::Unmanaged { at, next_hop, .. } => {
            format!("leaves the collected network at {at} for {next_hop}")
        }
        Ending::Insufficient {
            at: Some(at),
            reason,
        } => format!(
            "cannot be followed past {at}: {}",
            reason.trim_end_matches('.')
        ),
        Ending::Insufficient { at: None, reason } => {
            format!("cannot be followed: {}", reason.trim_end_matches('.'))
        }
        Ending::Loop { at } => format!("loops at {at}"),
    }
}

/// A branch in words: `10.50.10.21 → 10.50.20.21 by CORE-SW, delivered on ACC-SW Gi1/0/17`.
fn branch_words(pair: &Pair, p: &Path) -> String {
    let by = routers(p);
    if by.is_empty() {
        format!("{} → {}: {}", pair.from, pair.to, ending_words(&p.ending))
    } else {
        format!(
            "{} → {} by {}: {}",
            pair.from,
            pair.to,
            by.join(" → "),
            ending_words(&p.ending)
        )
    }
}

fn labels(reps: &[Representative]) -> String {
    reps.iter()
        .map(Representative::label)
        .collect::<Vec<_>>()
        .join(", ")
}

impl Over<'_> {
    fn net(&self) -> &Net {
        self.net
            .get_or_init(|| Net::build(&self.run.devices, &self.graph))
    }

    /// A path kind's verdict over the run.
    pub fn path(&self, kind: PathKind, flow: &Flow<'_>, via: Option<&Via>) -> Judged {
        let mut notes = Vec::new();
        let none = |verdict: Verdict| Judged {
            verdict,
            representatives: Vec::new(),
            notes: Vec::new(),
        };
        let from = match self.expand(flow.from) {
            Ok(r) => r,
            Err(why) => return none(unjudged(why, Vec::new())),
        };
        let to = match self.expand(flow.to) {
            Ok(r) => r,
            Err(why) => {
                return Judged {
                    verdict: unjudged(why, Vec::new()),
                    representatives: from,
                    notes,
                }
            }
        };
        let mut representatives = from.clone();
        representatives.extend(to.iter().cloned());
        if let Some(Via::Device(d)) = via {
            if self.device(d).is_none() {
                return Judged {
                    verdict: unjudged(
                        format!(
                            "The {} has no device called {d}. Its devices: {}.",
                            self.run.named(),
                            self.names.join(", ")
                        ),
                        Vec::new(),
                    ),
                    representatives,
                    notes,
                };
            }
        }
        for e in [flow.from, flow.to] {
            if matches!(e, Endpoint::Vlan(_) | Endpoint::Prefix(_)) {
                let used: Vec<&str> = representatives
                    .iter()
                    .filter(|r| r.stands_for == e.words())
                    .map(|r| r.target.as_str())
                    .collect();
                notes.push(format!("{} is traced as {}: its interface addresses and at most {HOSTS_PER_PREFIX} hosts the ARP tables place in it.", e.words(), used.join(", ")));
            }
        }
        let mut pairs = Vec::new();
        for f in &from {
            for t in &to {
                if f.target == t.target {
                    continue;
                }
                let req = Request {
                    from: f.target.clone(),
                    to: t.target.clone(),
                    vrf: flow.vrf.clone(),
                    protocol: flow.protocol.clone(),
                    port: *flow.port,
                    down_devices: self.what_if.down_devices.clone(),
                    down_links: self.what_if.down_links.clone(),
                    no_reverse: true,
                    ..Request::default()
                };
                let trace = corelens_path::run(self.net(), &req).forward;
                for w in &trace.warnings {
                    if !notes.contains(w) {
                        notes.push(w.clone());
                    }
                }
                pairs.push(Pair {
                    from: f.label(),
                    to: t.label(),
                    trace,
                });
            }
        }
        if pairs.is_empty() {
            return Judged {
                verdict: unjudged(
                    format!(
                        "{} and {} stand for the same address, so there is nothing to trace.",
                        flow.from.words(),
                        flow.to.words()
                    ),
                    Vec::new(),
                ),
                representatives,
                notes,
            };
        }
        if let Some(p) = pairs.iter().find(|p| p.trace.truncated) {
            return Judged { verdict: unjudged(format!("{} → {} has more branches than are followed, so not every branch could be judged.", p.from, p.to), Vec::new()), representatives, notes };
        }
        let passed_for = format!("Passed for {} to {}", labels(&from), labels(&to));
        let verdict = match kind {
            PathKind::Reachable => self.reachable(&pairs, &passed_for),
            PathKind::Isolated => self.isolated(&pairs, &passed_for),
            PathKind::OnlyThrough => self.only_through(
                &pairs,
                via.expect("only_through names what it crosses"),
                &passed_for,
            ),
        };
        Judged {
            verdict,
            representatives,
            notes,
        }
    }

    fn reachable(&self, pairs: &[Pair], passed_for: &str) -> Verdict {
        let branches = || {
            pairs
                .iter()
                .flat_map(|p| p.trace.paths.iter().map(move |b| (p, b)))
        };
        let failures: Vec<Failure> = branches()
            .filter(|(_, b)| matches!(b.ending, Ending::Dropped { .. } | Ending::Denied { .. }))
            .map(|(p, b)| {
                // With something marked down, the trace knows only the
                // routes each device held when collected.
                let says = if !self.what_if.is_empty() && matches!(b.ending, Ending::Dropped { .. })
                {
                    format!(
                        "{}. No path in the collected routes; a routing protocol may find one.",
                        branch_words(p, b)
                    )
                } else {
                    format!("{}.", branch_words(p, b))
                };
                self.failure(b, says)
            })
            .collect();
        if !failures.is_empty() {
            return Verdict::Fail { failures };
        }
        let open: Vec<String> = branches()
            .filter(|(_, b)| !delivered(&b.ending))
            .map(|(p, b)| branch_words(p, b))
            .collect();
        if !open.is_empty() {
            return unjudged(
                format!(
                    "Not every branch could be followed to its end: {}.",
                    open.join("; ")
                ),
                Vec::new(),
            );
        }
        let unsure: Vec<String> = branches()
            .filter_map(|(p, b)| {
                undecided(b).map(|h| {
                    format!(
                        "{} → {}: {} decides, and whether it allows the flow is not known",
                        p.from, p.to, h.device
                    )
                })
            })
            .collect();
        if !unsure.is_empty() {
            return unjudged(
                format!(
                    "Every branch is delivered, but a firewall's policy could not be decided: {}.",
                    unsure.join("; ")
                ),
                Vec::new(),
            );
        }
        Verdict::Pass {
            says: format!("{passed_for}: every branch is delivered."),
            evidence: self.evidence(pairs),
        }
    }

    fn isolated(&self, pairs: &[Pair], passed_for: &str) -> Verdict {
        let branches = || {
            pairs
                .iter()
                .flat_map(|p| p.trace.paths.iter().map(move |b| (p, b)))
        };
        let failures: Vec<Failure> = branches()
            .filter(|(_, b)| delivered(&b.ending) && undecided(b).is_none())
            .map(|(p, b)| self.failure(b, format!("{}.", branch_words(p, b))))
            .collect();
        if !failures.is_empty() {
            return Verdict::Fail { failures };
        }
        let collected = |at: &str| self.device(at).is_some();
        let open: Vec<String> = branches()
            .filter(|(_, b)| match &b.ending {
                Ending::Denied { .. } => false,
                Ending::Dropped { at, .. } => !collected(at),
                _ => true,
            })
            .map(|(p, b)| match undecided(b) {
                Some(h) if delivered(&b.ending) => format!(
                    "{} ({} decides, and whether it allows the flow is not known)",
                    branch_words(p, b),
                    h.device
                ),
                _ => branch_words(p, b),
            })
            .collect();
        if !open.is_empty() {
            return unjudged(
                format!(
                    "Not every branch is denied or dropped at a collected device: {}.",
                    open.join("; ")
                ),
                Vec::new(),
            );
        }
        let dropped = branches().any(|(_, b)| matches!(b.ending, Ending::Dropped { .. }));
        let says = if dropped {
            format!("{passed_for}: every branch is denied by a firewall or dropped. No path in the collected routes; a routing protocol may find one.")
        } else {
            format!("{passed_for}: every branch is denied by a firewall.")
        };
        Verdict::Pass {
            says,
            evidence: self.evidence(pairs),
        }
    }

    fn only_through(&self, pairs: &[Pair], via: &Via, passed_for: &str) -> Verdict {
        let crosses = |b: &Path| match via {
            Via::Device(d) => {
                let k = name_key(d);
                b.hops.iter().any(|h| {
                    name_key(&h.device) == k || h.l2.iter().any(|l| name_key(&l.device) == k)
                })
            }
            Via::Zone(z) => {
                let z = z.trim().to_ascii_lowercase();
                b.hops.iter().filter_map(|h| h.firewall.as_ref()).any(|f| {
                    [&f.zone_in, &f.zone_out].iter().any(|x| {
                        x.as_deref()
                            .is_some_and(|x| x.trim().to_ascii_lowercase() == z)
                    })
                })
            }
        };
        let failures: Vec<Failure> = pairs
            .iter()
            .flat_map(|p| p.trace.paths.iter().map(move |b| (p, b)))
            .filter(|(_, b)| delivered(&b.ending) && !crosses(b))
            .map(|(p, b)| {
                self.failure(
                    b,
                    format!("{}, without crossing {}.", branch_words(p, b), via.words()),
                )
            })
            .collect();
        if !failures.is_empty() {
            return Verdict::Fail { failures };
        }
        let none: Vec<&Pair> = pairs
            .iter()
            .filter(|p| !p.trace.paths.iter().any(|b| delivered(&b.ending)))
            .collect();
        if none.len() == pairs.len() {
            let how: Vec<String> = pairs
                .iter()
                .flat_map(|p| p.trace.paths.iter().map(move |b| branch_words(p, b)))
                .collect();
            return unjudged(format!("No branch delivered in the collected routes, so whether the flow crosses {} cannot be said: {}.", via.words(), how.join("; ")), Vec::new());
        }
        if !none.is_empty() {
            let how: Vec<String> = none
                .iter()
                .flat_map(|p| p.trace.paths.iter().map(move |b| branch_words(p, b)))
                .collect();
            return unjudged(format!("Every delivered branch crosses {}, but some representatives have no branch delivered in the collected routes: {}.", via.words(), how.join("; ")), Vec::new());
        }
        Verdict::Pass {
            says: format!(
                "{passed_for}: every delivered branch, equal-cost branches included, crosses {}.",
                via.words()
            ),
            evidence: self.evidence(pairs),
        }
    }

    /// A branch as a failure on the first device it names.
    fn failure(&self, b: &Path, says: String) -> Failure {
        let device = match &b.ending {
            Ending::Dropped { at, .. } | Ending::Denied { at, .. } => at.clone(),
            _ => b.hops.first().map(|h| h.device.clone()).unwrap_or_default(),
        };
        Failure {
            device,
            says,
            cites: dedup(b.hops.iter().flat_map(|h| self.hop_cites(h)).collect()),
        }
    }

    fn evidence(&self, pairs: &[Pair]) -> Vec<Cite> {
        dedup(
            pairs
                .iter()
                .flat_map(|p| &p.trace.paths)
                .flat_map(|b| &b.hops)
                .flat_map(|h| self.hop_cites(h))
                .collect(),
        )
    }

    /// The rows one hop was read from: the route each lookup matched, the
    /// ARP entry of its next hop, the firewall policy that decided, and
    /// the MAC table of each switch between it and the next.
    fn hop_cites(&self, h: &Hop) -> Vec<Cite> {
        let mut out = Vec::new();
        let Some(i) = self.device(&h.device) else {
            return out;
        };
        for m in h.matched.iter().chain(&h.via) {
            let step = m.command.strip_prefix("fib:").unwrap_or(&m.command);
            let d = &self.run.devices[i];
            let mut first: Option<Cite> = None;
            let mut exact: Option<Cite> = None;
            for (table, rows) in &d.tables {
                for r in rows.iter().filter(|r| r.command == step) {
                    if first.is_none() {
                        first = Some(self.run.cite(d, &self.names[i], table, r));
                    }
                    if exact.is_none() && route_prefix(r).as_deref() == Some(m.prefix.as_str()) {
                        exact = Some(self.run.cite(d, &self.names[i], table, r));
                    }
                }
            }
            out.extend(exact.or(first));
        }
        // Delivered to the device's own address: the row that says it holds it.
        if h.decision == Decision::Local {
            out.extend(
                self.rows_where(i, "ip_address", |r| {
                    r.get("ip")
                        .and_then(|ip| ip.split('/').next())
                        .is_some_and(|ip| ip.trim() == h.dst)
                })
                .into_iter()
                .take(1),
            );
        }
        if let Some(nh) = &h.next_hop {
            if h.next_hop_mac.is_some() {
                out.extend(
                    self.rows_where(i, "arp", |r| r.get("ip").is_some_and(|ip| ip.trim() == nh))
                        .into_iter()
                        .take(1),
                );
            }
        }
        if h.firewall.is_some() {
            out.extend(self.replies(i, "fw_policy").into_iter().take(1));
        }
        for l in &h.l2 {
            if let Some(j) = self.device(&l.device) {
                out.extend(self.replies(j, "mac_table").into_iter().take(1));
            }
        }
        out
    }
}

/// A route row's prefix as the path builder writes a match: `10.50.0.0/16`.
fn route_prefix(r: &corelens_topology::Row) -> Option<String> {
    let p = r.get("prefix")?.trim();
    if p.contains('/') {
        return Some(p.to_string());
    }
    let len = r.get("mask")?.trim();
    let len = match len.parse::<u8>() {
        Ok(n) => n,
        Err(_) => u32::from(len.parse::<std::net::Ipv4Addr>().ok()?).leading_ones() as u8,
    };
    Some(format!("{p}/{len}"))
}
