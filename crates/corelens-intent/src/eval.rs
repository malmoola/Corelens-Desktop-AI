//! Each assertion judged over one run.
//!
//! The consistency kinds that compare both ends of a link are Diagnose's
//! own analyses over the run as corelens-query adapts it, so a trunk that
//! fails here is the trunk Diagnose names. What they cite is the run's own
//! rows: each end's port as the device reported it, and the VLAN each
//! switch has, by device, command and time.
//!
//! A table the run holds no row of is never read as "nothing wrong": the
//! verdict is unjudged with the table's coverage state, or, where other
//! devices could be read, the device is listed as not judged.

use std::collections::{BTreeMap, BTreeSet};

use corelens_diagnose::analyses::{canon_port, vlan_set};
use corelens_diagnose::model::{Finding, TopoLink};
use corelens_diagnose::Library;
use corelens_query::{adapt, analyse, device_name, Adapted, Analysed, State};
use corelens_topology::identity::name_key;
use corelens_topology::{Graph, Row};
use serde_json::Value;

use crate::model::{
    Assertion, Check, Cite, Condition, Count, Evaluated, Failure, Gap, Match, Run, Verdict,
};
use crate::path::{Flow, NetCell, PathKind, WhatIf};

/// A run read once for every assertion judged over it.
pub struct Over<'a> {
    pub run: &'a Run,
    /// Each device's name, as the run's links and the adapted tables name it.
    pub names: Vec<String>,
    pub graph: Graph,
    pub adapted: Adapted,
    pub analysed: Analysed,
    /// What the path kinds trace with marked down.
    pub what_if: WhatIf,
    pub(crate) net: NetCell,
}

/// Every assertion judged over `run`, in order.
pub fn evaluate(run: &Run, assertions: &[Assertion]) -> Vec<Evaluated> {
    evaluate_with(run, assertions, &WhatIf::default())
}

/// The same, with the path kinds traced as if `what_if`'s devices and
/// interfaces were down. The consistency kinds read the run as collected.
pub fn evaluate_with(run: &Run, assertions: &[Assertion], what_if: &WhatIf) -> Vec<Evaluated> {
    let over = Over::with_what_if(run, what_if.clone());
    assertions.iter().map(|a| over.judge(a)).collect()
}

impl<'a> Over<'a> {
    pub fn new(run: &'a Run) -> Over<'a> {
        Over::with_what_if(run, WhatIf::default())
    }

    pub fn with_what_if(run: &'a Run, what_if: WhatIf) -> Over<'a> {
        let names: Vec<String> = run.devices.iter().map(device_name).collect();
        let graph = corelens_topology::build(&run.devices);
        let name = |id: &str| {
            graph
                .node(id)
                .map(|n| n.name.clone())
                .unwrap_or_else(|| id.to_string())
        };
        let links: Vec<TopoLink> = graph
            .links
            .iter()
            .map(|l| TopoLink {
                a: name(&l.a.node),
                a_port: l.a.port.clone().unwrap_or_default(),
                b: name(&l.b.node),
                b_port: l.b.port.clone().unwrap_or_default(),
            })
            .collect();
        let mut adapted = adapt(&run.devices, &links);
        adapted.run = run.id.clone();
        let analysed = analyse(&Library::embedded().analyses, &adapted, None);
        Over {
            run,
            names,
            graph,
            adapted,
            analysed,
            what_if,
            net: NetCell::new(),
        }
    }

    /// One assertion's verdict, with the devices it could not read.
    pub fn judge(&self, a: &Assertion) -> Evaluated {
        let mut out = Evaluated {
            id: a.id.clone(),
            name: a.name.clone(),
            kind: a.check.kind().to_string(),
            run: self.run.id.clone(),
            verdict: unjudged(String::new(), Vec::new()),
            not_judged: Vec::new(),
            representatives: Vec::new(),
            notes: Vec::new(),
        };
        let (kind, flow, via) = match &a.check {
            Check::Reachable {
                from,
                to,
                vrf,
                protocol,
                port,
            } => (
                PathKind::Reachable,
                Flow {
                    from,
                    to,
                    vrf,
                    protocol,
                    port,
                },
                None,
            ),
            Check::Isolated {
                from,
                to,
                vrf,
                protocol,
                port,
            } => (
                PathKind::Isolated,
                Flow {
                    from,
                    to,
                    vrf,
                    protocol,
                    port,
                },
                None,
            ),
            Check::OnlyThrough {
                from,
                to,
                vrf,
                protocol,
                port,
                via,
            } => (
                PathKind::OnlyThrough,
                Flow {
                    from,
                    to,
                    vrf,
                    protocol,
                    port,
                },
                Some(via),
            ),
            check => {
                let (verdict, not_judged) = match self.scope(check.devices()) {
                    Err(v) => (v, Vec::new()),
                    Ok(scope) => self.check(check, &scope),
                };
                // An unjudged verdict carries its gaps itself.
                out.not_judged = if verdict.is_unjudged() {
                    Vec::new()
                } else {
                    not_judged
                };
                out.verdict = verdict;
                return out;
            }
        };
        let judged = self.path(kind, &flow, via);
        out.verdict = judged.verdict;
        out.representatives = judged.representatives;
        out.notes = judged.notes;
        out
    }

    fn check(&self, check: &Check, scope: &[usize]) -> (Verdict, Vec<Gap>) {
        match check {
            Check::VlanDefinedWhereCarried { .. } => self.vlan_defined(scope),
            Check::TrunkEndsAgree { .. } => {
                self.analysis("x.trunk_vlan_mismatch", scope, Read::Switchport)
            }
            Check::NativeVlanAgrees { .. } => {
                self.analysis("x.native_vlan_mismatch", scope, Read::Switchport)
            }
            Check::LinkEndsAgree { .. } => {
                self.analysis("x.duplex_mismatch", scope, Read::Interfaces)
            }
            Check::NoHalfDuplex { .. } => self.no_half_duplex(scope),
            Check::Fact {
                table,
                conditions,
                count,
                devices,
            } => self.fact(table, conditions, *count, scope, !devices.is_empty()),
            Check::Unknown { kind } => (
                unjudged(
                    format!(
                        "This Corelens does not know the kind `{kind}`: a newer version wrote it."
                    ),
                    Vec::new(),
                ),
                Vec::new(),
            ),
            Check::Reachable { .. } | Check::Isolated { .. } | Check::OnlyThrough { .. } => {
                unreachable!("judged as a path")
            }
        }
    }

    // ------------------------------------------------------------ devices

    /// The device a name means, case and domain aside: its name, its id or
    /// the address it was reached on.
    pub fn device(&self, name: &str) -> Option<usize> {
        let key = name_key(name);
        let t = name.trim();
        self.names
            .iter()
            .position(|n| name_key(n) == key)
            .or_else(|| {
                self.run
                    .devices
                    .iter()
                    .position(|d| d.device_id == t || d.host == t)
            })
    }

    /// The devices an assertion names, or every device; an unknown name
    /// is unjudged with the run's real names.
    pub fn scope(&self, devices: &[String]) -> Result<Vec<usize>, Verdict> {
        if devices.is_empty() {
            return Ok((0..self.run.devices.len()).collect());
        }
        let mut out = Vec::new();
        for d in devices {
            match self.device(d) {
                Some(i) if !out.contains(&i) => out.push(i),
                Some(_) => {}
                None => {
                    return Err(unjudged(
                        format!(
                            "The {} has no device called {d}. Its devices: {}.",
                            self.run.named(),
                            self.names.join(", ")
                        ),
                        Vec::new(),
                    ))
                }
            }
        }
        Ok(out)
    }

    fn in_scope(&self, scope: &[usize], name: &str) -> bool {
        self.device(name).is_some_and(|i| scope.contains(&i))
    }

    // ------------------------------------------------------------ cites

    /// The cite of each of `i`'s rows of `table` that `keep` keeps.
    pub fn rows_where(&self, i: usize, table: &str, keep: impl Fn(&Row) -> bool) -> Vec<Cite> {
        let d = &self.run.devices[i];
        d.rows(table)
            .iter()
            .filter(|r| keep(r))
            .map(|r| self.run.cite(d, &self.names[i], table, r))
            .collect()
    }

    /// Each reply that filled `i`'s `table`, cited once, by its first row:
    /// what a verdict over the whole table read.
    pub fn replies(&self, i: usize, table: &str) -> Vec<Cite> {
        let d = &self.run.devices[i];
        let mut seen = BTreeSet::new();
        d.rows(table)
            .iter()
            .filter(|r| {
                seen.insert((
                    r.extra.get("_seq").and_then(Value::as_i64),
                    r.columns.get("_cmd").cloned(),
                    r.command.clone(),
                ))
            })
            .map(|r| self.run.cite(d, &self.names[i], table, r))
            .collect()
    }

    /// `i`'s rows of `port` as switchport settings: the port's own settings
    /// and its line among the trunks.
    fn switchport_rows(&self, i: usize, port: &str) -> Vec<Cite> {
        let mut out = self.rows_where(i, "interface", |r| {
            is_switchport(r) && same_port(r.get("name"), port)
        });
        out.extend(self.rows_where(i, "trunk", |r| same_port(r.get("interface"), port)));
        out
    }

    /// `i`'s rows of `port` that say its speed or duplex.
    fn status_rows(&self, i: usize, port: &str) -> Vec<Cite> {
        let with = self.rows_where(i, "interface", |r| {
            same_port(r.get("name"), port)
                && (r.get("duplex").is_some() || r.get("speed").is_some())
        });
        if with.is_empty() {
            self.rows_where(i, "interface", |r| same_port(r.get("name"), port))
        } else {
            with
        }
    }

    fn vlan_rows(&self, i: usize, vlan: &str) -> Vec<Cite> {
        self.rows_where(i, "vlan", |r| {
            r.get("vlan_id").is_some_and(|v| v.trim() == vlan.trim())
        })
    }

    // ------------------------------------------------------------ gaps

    /// Each device in scope that holds no row of a table it is read for.
    /// `trunk` stands for a port's switchport settings, which come from
    /// the interface table or the trunk table.
    pub fn gaps(&self, scope: &[usize], tables: &[&str]) -> Vec<Gap> {
        let mut out = Vec::new();
        for &i in scope {
            let d = &self.run.devices[i];
            for &t in tables {
                let held = if t == "trunk" {
                    !d.rows("trunk").is_empty() || d.rows("interface").iter().any(is_switchport)
                } else {
                    !d.rows(t).is_empty()
                };
                if !held {
                    out.push(Gap {
                        device: d.device_id.clone(),
                        name: self.names[i].clone(),
                        table: t.to_string(),
                        coverage: self.run.coverage_of(&d.device_id, t),
                    });
                }
            }
        }
        out
    }

    // ------------------------------------------------------------ kinds

    /// A kind that is one of Diagnose's analyses across devices.
    fn analysis(&self, id: &str, scope: &[usize], read: Read) -> (Verdict, Vec<Gap>) {
        let tables: &[&str] = match read {
            Read::Switchport if id == "x.trunk_vlan_mismatch" => &["trunk", "vlan"],
            Read::Switchport => &["trunk"],
            Read::Interfaces => &["interface"],
        };
        let gaps = self.gaps(scope, tables);
        let Some(outcome) = self.analysed.outcome(id) else {
            return (
                unjudged(format!("This Corelens has no analysis {id}."), gaps),
                Vec::new(),
            );
        };
        let says = match &outcome.state {
            State::NotAvailable { reason } => {
                return (unjudged(sentence(reason), gaps), Vec::new())
            }
            State::NothingToCompare => {
                return (
                    unjudged(format!("Nothing to compare: {}.", read.nothing()), gaps),
                    Vec::new(),
                )
            }
            State::Passed { says } => says.clone(),
            State::Found { .. } => Library::embedded()
                .analyses
                .get(id)
                .map(|s| s.passed.clone())
                .unwrap_or_default(),
        };
        let mine: Vec<&Finding> = self
            .analysed
            .findings
            .iter()
            .filter(|f| f.check == id)
            .filter(|f| {
                self.in_scope(scope, &f.device)
                    || f.fields
                        .get("peer")
                        .is_some_and(|p| self.in_scope(scope, p))
            })
            .collect();
        if !mine.is_empty() {
            let failures = mine
                .iter()
                .map(|f| Failure {
                    device: f.device.clone(),
                    says: f.says.clone(),
                    cites: self.finding_cites(f, read),
                })
                .collect();
            return (Verdict::Fail { failures }, gaps);
        }
        let evidence = self.compared(scope, read);
        if evidence.is_empty() {
            return (
                unjudged(format!("Nothing to compare: {}.", read.nothing()), gaps),
                Vec::new(),
            );
        }
        (Verdict::Pass { says, evidence }, gaps)
    }

    /// The rows a finding was read from, at both ends.
    fn finding_cites(&self, f: &Finding, read: Read) -> Vec<Cite> {
        let field = |k: &str| f.fields.get(k).map(String::as_str).unwrap_or("");
        let mut out = Vec::new();
        for (dev, port) in [
            (f.device.as_str(), field("port")),
            (field("peer"), field("peer_port")),
        ] {
            let Some(i) = self.device(dev) else { continue };
            match read {
                Read::Switchport => out.extend(self.switchport_rows(i, port)),
                Read::Interfaces => out.extend(self.status_rows(i, port)),
            }
        }
        if read == Read::Switchport && !field("vlan").is_empty() {
            for dev in [f.device.as_str(), field("peer")] {
                if let Some(i) = self.device(dev) {
                    out.extend(self.vlan_rows(i, field("vlan")));
                }
            }
        }
        dedup(out)
    }

    /// The links with an end in scope whose ends the analysis compared:
    /// trunks at both ends, or ports up at both ends. Each end's rows.
    fn compared(&self, scope: &[usize], read: Read) -> Vec<Cite> {
        let table = match read {
            Read::Switchport => "switchport",
            Read::Interfaces => "interfaces",
        };
        let row = |dev: &str, port: &str| {
            self.adapted
                .now
                .get(dev)
                .and_then(|t| t.get(table))
                .and_then(|rows| {
                    rows.iter().find(|r| {
                        r.get("port")
                            .is_some_and(|p| canon_port(p) == canon_port(port))
                    })
                })
                .cloned()
        };
        let mut out = Vec::new();
        for l in self.ends() {
            if !(self.in_scope(scope, &l.a) || self.in_scope(scope, &l.b)) {
                continue;
            }
            let (Some(ra), Some(rb)) = (row(&l.a, &l.a_port), row(&l.b, &l.b_port)) else {
                continue;
            };
            let compared = match read {
                Read::Switchport => is_trunk(&ra) && is_trunk(&rb),
                Read::Interfaces => is_up(&ra) && is_up(&rb),
            };
            if !compared {
                continue;
            }
            for (dev, port) in [(&l.a, &l.a_port), (&l.b, &l.b_port)] {
                let Some(i) = self.device(dev) else { continue };
                out.extend(match read {
                    Read::Switchport => self.switchport_rows(i, port),
                    Read::Interfaces => self.status_rows(i, port),
                });
            }
        }
        dedup(out)
    }

    /// The two ends of every link between devices of the run: its links,
    /// and those its devices' neighbour tables show, as Diagnose takes them.
    fn ends(&self) -> Vec<TopoLink> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        let mut add = |l: TopoLink| {
            if l.a_port.is_empty() || l.b_port.is_empty() {
                return;
            }
            let mut k = [
                (name_key(&l.a), canon_port(&l.a_port)),
                (name_key(&l.b), canon_port(&l.b_port)),
            ];
            k.sort();
            if seen.insert(k) {
                out.push(l);
            }
        };
        for l in &self.adapted.links {
            add(l.clone());
        }
        for (dev, t) in &self.adapted.now {
            for n in t.get("neighbors").map(Vec::as_slice).unwrap_or(&[]) {
                let remote = n.get("remote").map(String::as_str).unwrap_or("");
                let base = remote.split(['.', '(']).next().unwrap_or("");
                if let Some(peer) = self
                    .adapted
                    .device(remote)
                    .or_else(|| self.adapted.device(base))
                {
                    if peer != dev {
                        add(TopoLink {
                            a: dev.clone(),
                            a_port: n.get("local_port").cloned().unwrap_or_default(),
                            b: peer.to_string(),
                            b_port: n.get("remote_port").cloned().unwrap_or_default(),
                        });
                    }
                }
            }
        }
        out
    }

    /// Every VLAN a trunk's allowed list names is one its switch defines.
    /// A trunk that allows every VLAN carries those the switch defines.
    fn vlan_defined(&self, scope: &[usize]) -> (Verdict, Vec<Gap>) {
        let mut gaps = Vec::new();
        let mut failures = Vec::new();
        let mut evidence = Vec::new();
        for &i in scope {
            let name = &self.names[i];
            let tables = self.adapted.now.get(name);
            let trunks: Vec<&BTreeMap<String, String>> = tables
                .and_then(|t| t.get("switchport"))
                .map(|rows| rows.iter().filter(|r| is_trunk(r)).collect())
                .unwrap_or_default();
            let missing = self.gaps(&[i], &["trunk", "vlan"]);
            if trunks.is_empty() || missing.iter().any(|g| g.table == "vlan") {
                gaps.extend(missing);
                continue;
            }
            let defined: BTreeSet<u16> = tables
                .and_then(|t| t.get("vlans"))
                .map(|rows| {
                    rows.iter()
                        .filter_map(|r| r.get("vlan").and_then(|v| v.trim().parse().ok()))
                        .collect()
                })
                .unwrap_or_default();
            let vlans_read = self.replies(i, "vlan");
            for t in trunks {
                let port = t.get("port").map(String::as_str).unwrap_or("");
                let allowed = vlan_set(t.get("allowed").map(String::as_str).unwrap_or(""));
                let rows = self.switchport_rows(i, port);
                let lacking: Vec<u16> = if allowed.len() >= 4094 {
                    Vec::new()
                } else {
                    allowed.difference(&defined).copied().collect()
                };
                if lacking.is_empty() {
                    evidence.extend(rows);
                    continue;
                }
                let (word, list) = if lacking.len() == 1 {
                    ("VLAN", lacking[0].to_string())
                } else {
                    ("VLANs", ranges(&lacking))
                };
                let mut cites = rows;
                cites.extend(vlans_read.iter().cloned());
                failures.push(Failure { device: name.clone(), says: format!("{name} {port} carries {word} {list} in its allowed list, which {name} does not define."), cites });
            }
            evidence.extend(vlans_read);
        }
        if !failures.is_empty() {
            return (Verdict::Fail { failures }, gaps);
        }
        if evidence.is_empty() {
            return (unjudged("Nothing to compare: no device in scope has both a trunk and its VLAN table in this run.".into(), gaps), Vec::new());
        }
        (
            Verdict::Pass {
                says: "Every VLAN a trunk carries is defined on its switch.".into(),
                evidence: dedup(evidence),
            },
            gaps,
        )
    }

    /// No port that is up runs half duplex.
    fn no_half_duplex(&self, scope: &[usize]) -> (Verdict, Vec<Gap>) {
        let gaps = self.gaps(scope, &["interface"]);
        let mut failures = Vec::new();
        let mut judged = Vec::new();
        for &i in scope {
            let name = &self.names[i];
            let ports = self
                .adapted
                .now
                .get(name)
                .and_then(|t| t.get("interfaces"))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut any = false;
            for p in ports
                .iter()
                .filter(|p| is_up(p) && !p.get("duplex").is_none_or(|d| d.trim().is_empty()))
            {
                any = true;
                let duplex = p.get("duplex").map(String::as_str).unwrap_or("");
                if duplex.to_ascii_lowercase().trim_start_matches("a-") == "half" {
                    let port = p.get("port").map(String::as_str).unwrap_or("");
                    let speed = p.get("speed").map(String::as_str).unwrap_or("");
                    let says = if speed.is_empty() {
                        format!("{name} {port} is up at half duplex ({duplex}).")
                    } else {
                        format!("{name} {port} is up at half duplex ({duplex}, {speed}).")
                    };
                    failures.push(Failure {
                        device: name.clone(),
                        says,
                        cites: self.status_rows(i, port),
                    });
                }
            }
            if any {
                judged.extend(
                    self.replies(i, "interface")
                        .into_iter()
                        .filter(|c| self.status_reply(i, c)),
                );
            }
        }
        if !failures.is_empty() {
            return (Verdict::Fail { failures }, gaps);
        }
        if judged.is_empty() {
            return (
                unjudged(
                    "Nothing to compare: no port in scope is up with its duplex read.".into(),
                    gaps,
                ),
                Vec::new(),
            );
        }
        (
            Verdict::Pass {
                says: "No port that is up runs half duplex.".into(),
                evidence: dedup(judged),
            },
            gaps,
        )
    }

    /// Whether a reply of `i`'s interface table said a port's duplex.
    fn status_reply(&self, i: usize, c: &Cite) -> bool {
        self.run.devices[i].rows("interface").iter().any(|r| {
            r.extra
                .get("_seq")
                .and_then(Value::as_i64)
                .filter(|s| *s > 0)
                == c.seq
                && r.get("duplex").is_some()
        })
    }

    /// How many rows of `table` meet every condition, against `count`.
    fn fact(
        &self,
        table: &str,
        conditions: &[Condition],
        count: Count,
        scope: &[usize],
        named: bool,
    ) -> (Verdict, Vec<Gap>) {
        let table = table.trim().strip_prefix("d_").unwrap_or(table.trim());
        // A count reads the table itself: a device holding none of its
        // rows is a gap even where another table says what this one would
        // (a switchport's settings stand in for the trunk table only for
        // the kinds that read the port).
        let gaps: Vec<Gap> = scope
            .iter()
            .filter(|&&i| self.run.devices[i].rows(table).is_empty())
            .map(|&i| {
                let d = &self.run.devices[i];
                Gap {
                    device: d.device_id.clone(),
                    name: self.names[i].clone(),
                    table: table.to_string(),
                    coverage: self.run.coverage_of(&d.device_id, table),
                }
            })
            .collect();
        let held: Vec<usize> = scope
            .iter()
            .copied()
            .filter(|&i| !self.run.devices[i].rows(table).is_empty())
            .collect();
        if held.is_empty() {
            return (
                unjudged(
                    format!("No device in scope holds a row of {table} in this run."),
                    gaps,
                ),
                Vec::new(),
            );
        }
        if named && !gaps.is_empty() {
            let who: Vec<&str> = gaps.iter().map(|g| g.name.as_str()).collect();
            return (
                unjudged(
                    format!("{} holds no row of {table} in this run.", who.join(", ")),
                    gaps,
                ),
                Vec::new(),
            );
        }
        let mut matched = Vec::new();
        for &i in &held {
            matched.extend(self.rows_where(i, table, |r| conditions.iter().all(|c| meets(r, c))));
        }
        let have = matched.len() as u64;
        let what = describe(table, conditions);
        let devices = if scope.len() == self.run.devices.len() {
            "the run".to_string()
        } else {
            held.iter()
                .map(|&i| self.names[i].clone())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let rows = |n: u64| {
            if n == 1 {
                "1 row".to_string()
            } else {
                format!("{n} rows")
            }
        };
        let says = format!(
            "{} of {what} on {devices}; wanted {} {}.",
            rows(have),
            count.op.words(),
            count.n
        );
        let cites = if matched.is_empty() {
            held.iter().flat_map(|&i| self.replies(i, table)).collect()
        } else {
            matched
        };
        if count.op.holds(have, count.n) {
            (
                Verdict::Pass {
                    says,
                    evidence: cites,
                },
                gaps,
            )
        } else {
            let device = if held.len() == 1 {
                self.names[held[0]].clone()
            } else {
                String::new()
            };
            (
                Verdict::Fail {
                    failures: vec![Failure {
                        device,
                        says,
                        cites,
                    }],
                },
                gaps,
            )
        }
    }
}

/// What a kind reads: each port's switchport settings, or its status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    Switchport,
    Interfaces,
}

impl Read {
    fn nothing(self) -> &'static str {
        match self {
            Read::Switchport => "no link in scope has a trunk at both ends collected",
            Read::Interfaces => "no link in scope is up at both ends with both ports collected",
        }
    }
}

pub(crate) fn unjudged(reason: String, gaps: Vec<Gap>) -> Verdict {
    Verdict::Unjudged { reason, gaps }
}

/// A reason as a sentence: capitalised, with its full stop.
fn sentence(s: &str) -> String {
    let mut c = s.trim().chars();
    let mut out: String = c
        .next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default();
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

pub(crate) fn dedup(cites: Vec<Cite>) -> Vec<Cite> {
    let mut out: Vec<Cite> = Vec::new();
    for c in cites {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// Whether an `interface` row is a port's switchport settings, as the
/// adapter reads them.
fn is_switchport(r: &Row) -> bool {
    [
        "trunking_vlans",
        "native_vlan",
        "admin_mode",
        "allowed_vlans",
        "trunk_vlans",
    ]
    .iter()
    .any(|k| r.extra.contains_key(*k) || r.columns.contains_key(*k))
}

/// Whether a column names `port`, flags such as `Po13(SU)` aside.
fn same_port(v: Option<&str>, port: &str) -> bool {
    v.is_some_and(|v| canon_port(v.split('(').next().unwrap_or(v)) == canon_port(port))
}

fn is_trunk(r: &BTreeMap<String, String>) -> bool {
    r.get("mode")
        .is_some_and(|m| m.to_ascii_lowercase().contains("trunk"))
}

fn is_up(r: &BTreeMap<String, String>) -> bool {
    r.get("status")
        .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "up" | "connected"))
}

/// A row's value of `column`, or of a key it kept beside its columns.
fn value(r: &Row, column: &str) -> Option<String> {
    if let Some(v) = r.get(column) {
        return Some(v.trim().to_string());
    }
    match r.extra.get(column)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(a) if !a.is_empty() => Some(
            a.iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string())
                })
                .collect::<Vec<_>>()
                .join(","),
        ),
        _ => None,
    }
}

fn meets(r: &Row, c: &Condition) -> bool {
    let have = value(r, &c.column).map(|v| v.to_ascii_lowercase());
    let want = c
        .value
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    match c.op {
        Match::Present => have.is_some(),
        Match::Absent => have.is_none(),
        Match::Eq => have.is_some_and(|h| h == want),
        Match::Ne => have.is_none_or(|h| h != want),
        Match::Contains => have.is_some_and(|h| h.contains(&want)),
    }
}

/// The rows a fact counts, in words: `rows of interface where admin is down`.
fn describe(table: &str, conditions: &[Condition]) -> String {
    if conditions.is_empty() {
        return table.to_string();
    }
    let each: Vec<String> = conditions
        .iter()
        .map(|c| {
            let v = c.value.as_deref().unwrap_or("");
            match c.op {
                Match::Eq => format!("{} is {v}", c.column),
                Match::Ne => format!("{} is not {v}", c.column),
                Match::Contains => format!("{} contains {v}", c.column),
                Match::Present => format!("{} is given", c.column),
                Match::Absent => format!("{} is not given", c.column),
            }
        })
        .collect();
    format!("{table} where {}", each.join(" and "))
}

/// VLAN numbers as a list with ranges: `10-12, 30`.
fn ranges(v: &[u16]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let start = v[i];
        let mut end = start;
        while i + 1 < v.len() && v[i + 1] == end + 1 {
            i += 1;
            end = v[i];
        }
        out.push(if start == end {
            start.to_string()
        } else {
            format!("{start}-{end}")
        });
        i += 1;
    }
    out.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cols: &[(&str, &str)]) -> Row {
        Row {
            command: "step".into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
            at: None,
        }
    }

    #[test]
    fn vlan_lists_are_written_with_ranges() {
        assert_eq!(ranges(&[10, 11, 12, 30]), "10-12, 30");
        assert_eq!(ranges(&[5]), "5");
    }

    #[test]
    fn a_condition_reads_a_column_case_aside() {
        let r = row(&[("admin", "Down"), ("name", "Gi1/0/1")]);
        let c = |column: &str, op: Match, value: Option<&str>| Condition {
            column: column.into(),
            op,
            value: value.map(str::to_string),
        };
        assert!(meets(&r, &c("admin", Match::Eq, Some("down"))));
        assert!(!meets(&r, &c("admin", Match::Ne, Some("DOWN"))));
        assert!(meets(&r, &c("name", Match::Contains, Some("gi1/"))));
        assert!(meets(&r, &c("descr", Match::Absent, None)));
        assert!(meets(&r, &c("descr", Match::Ne, Some("x"))));
        assert!(!meets(&r, &c("descr", Match::Present, None)));
    }

    #[test]
    fn a_reason_reads_as_a_sentence() {
        assert_eq!(
            sentence("not available over this run: vlan not collected"),
            "Not available over this run: vlan not collected."
        );
    }
}
