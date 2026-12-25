//! Path mode: the devices between two endpoints, as the project's links
//! join them, and at each one whether the packet would get through — the
//! ports up, the VLAN carried on a trunk, a route onward, an ACL in the
//! way, a firewall's policy — and the first hop where it would not.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::Ipv4Addr;

use crate::analyses::{canon_port, vlan_set, DeviceTables};
use crate::model::{EndKind, Finding, Hop, HopCheck, PathEnd, PathLeg, PathResult, TopoLink};
use crate::playbook::{Layer, Severity};
use crate::rules::{source_of, Sources};

/// One device of a path, with the ports it is entered and left by, and the
/// VLAN the packet is in on each where that is known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub device: String,
    pub in_port: String,
    pub out_port: String,
    pub in_vlan: Option<u16>,
    pub out_vlan: Option<u16>,
}

impl From<(String, String, String)> for Step {
    fn from((device, in_port, out_port): (String, String, String)) -> Self {
        Step {
            device,
            in_port,
            out_port,
            ..Default::default()
        }
    }
}

/// The VLAN a path starts in, for a path whose steps do not name theirs
/// (the drawn links say no VLAN).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartVlan {
    pub id: Option<u16>,
    /// The far end is in it as well, so the packet stays in it all the way.
    /// Otherwise it leaves it at the first device that routes for it.
    pub all_the_way: bool,
}

/// The devices from `src` to `dst` over the links, with the ports each
/// one is entered and left by; `None` when the links do not join them.
pub fn route(links: &[TopoLink], src: &str, dst: &str) -> Option<Vec<(String, String, String)>> {
    if src == dst {
        return Some(vec![(src.to_string(), String::new(), String::new())]);
    }
    let mut prev: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    let mut seen: BTreeSet<String> = [src.to_string()].into();
    let mut q: VecDeque<String> = [src.to_string()].into();
    while let Some(at) = q.pop_front() {
        if at == dst {
            break;
        }
        for l in links {
            let next = if l.a == at {
                Some((l.b.clone(), l.a_port.clone(), l.b_port.clone()))
            } else if l.b == at {
                Some((l.a.clone(), l.b_port.clone(), l.a_port.clone()))
            } else {
                None
            };
            if let Some((n, out_port, in_port)) = next {
                if seen.insert(n.clone()) {
                    prev.insert(n.clone(), (at.clone(), out_port, in_port));
                    q.push_back(n);
                }
            }
        }
    }
    if !seen.contains(dst) {
        return None;
    }
    // Walk back: each device with the port it was entered and left by.
    let mut chain: Vec<(String, String, String)> = Vec::new();
    let mut at = dst.to_string();
    let mut left_by = String::new();
    while let Some((p, p_out, at_in)) = prev.get(&at).cloned() {
        chain.push((at, at_in, std::mem::take(&mut left_by)));
        left_by = p_out;
        at = p;
    }
    chain.push((at, String::new(), left_by));
    chain.reverse();
    Some(chain)
}

/// Adds a device to a chain. The device the chain ends on again is the same
/// one a second time (it routes the packet, then switches it to a port):
/// it stays one hop, left by the port named last.
pub fn onto(chain: &mut Vec<Step>, step: Step) {
    match chain.last_mut() {
        Some(last) if last.device == step.device => {
            if last.in_port.is_empty() {
                last.in_port = step.in_port;
                last.in_vlan = step.in_vlan;
            }
            if !step.out_port.is_empty() {
                last.out_port = step.out_port;
                last.out_vlan = step.out_vlan;
            }
        }
        _ => chain.push(step),
    }
}

/// The analysis a path that is lost on the way is reported as.
pub const ENDS: &str = "path.ends";
/// The analysis a path that could not be followed further is reported as:
/// nothing is known to be wrong there.
pub const NOT_FOLLOWED: &str = "path.not_followed";

/// Whether a check says where a modeled path stops.
pub fn is_end(check: &str) -> bool {
    check == ENDS || check == NOT_FOLLOWED
}

/// What the check of a device that was not read is called.
pub const REACHED: &str = "reached";

fn get<'a>(r: &'a BTreeMap<String, String>, f: &str) -> &'a str {
    r.get(f).map(String::as_str).unwrap_or("")
}

/// The row of `table` for `port`, with its index.
fn port_row<'a>(
    t: &'a DeviceTables,
    table: &str,
    port: &str,
) -> Option<(usize, &'a BTreeMap<String, String>)> {
    let want = canon_port(port);
    t.get(table)?
        .iter()
        .enumerate()
        .find(|(_, r)| canon_port(get(r, "port")) == want)
}

/// The VLAN whose SVI holds `ip`, on any device's `ip_interfaces`.
pub fn vlan_of(tables: &BTreeMap<String, DeviceTables>, ip: Ipv4Addr) -> Option<u16> {
    for t in tables.values() {
        for r in t.get("ip_interfaces").into_iter().flatten() {
            let (Ok(a), Ok(len)) = (
                get(r, "ip").parse::<Ipv4Addr>(),
                get(r, "prefix_length").parse::<u32>(),
            ) else {
                continue;
            };
            if len == 0 || len > 32 {
                continue;
            }
            let mask = u32::MAX << (32 - len);
            if u32::from(a) & mask == u32::from(ip) & mask {
                if let Some(v) = canon_port(get(r, "interface"))
                    .strip_prefix("vlan")
                    .and_then(|v| v.parse().ok())
                {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// What a run read, which the hops are judged by.
pub struct Read<'a> {
    pub tables: &'a BTreeMap<String, DeviceTables>,
    /// Per device, the answers that filled its tables.
    pub sources: &'a BTreeMap<String, Sources>,
    /// The run's findings, of which the `path` layer's (no route, a policy
    /// that denies) count at their hop.
    pub findings: &'a [Finding],
    /// Per device, the checks that passed on it.
    pub passed: &'a BTreeMap<String, BTreeSet<String>>,
    /// Why a device was not read, where the run did not try it.
    pub unread: &'a BTreeMap<String, String>,
}

fn check(what: String, ok: bool, detail: String) -> HopCheck {
    HopCheck {
        what,
        ok,
        detail,
        warn: false,
        finding: String::new(),
        command: String::new(),
        asked_ms: 0,
        collected: false,
    }
}

/// A check read from row `row` of `table`, citing the answer that filled it.
fn cited(mut c: HopCheck, sources: Option<&Sources>, table: &str, row: usize) -> HopCheck {
    if let Some(s) = sources.and_then(|s| source_of(s, table, row)) {
        c.command.clone_from(&s.command);
        c.asked_ms = s.asked_ms;
    }
    c
}

/// The layers whose faults are in the way of traffic a hop forwards.
fn forwards(layer: Layer) -> bool {
    matches!(layer, Layer::L1 | Layer::L2 | Layer::L3 | Layer::Firewall)
}

/// Whether a device routes for a VLAN: it has an interface in it, and an
/// address on another as well. One address alone is a switch's own.
fn routes_for(t: &DeviceTables, vlan: u16) -> bool {
    let mut addressed: BTreeSet<String> = BTreeSet::new();
    for r in t.get("ip_interfaces").into_iter().flatten() {
        if get(r, "ip").parse::<Ipv4Addr>().is_ok() {
            addressed.insert(canon_port(get(r, "interface")));
        }
    }
    addressed.len() > 1 && addressed.contains(&format!("vlan{vlan}"))
}

/// One path's hops, each judged, and the first where it breaks. `start`:
/// the VLAN the path starts in, where the chain's steps name none.
pub fn leg(chain: &[Step], read: &Read<'_>, start: StartVlan) -> PathLeg {
    let mut hops = Vec::new();
    // The start's VLAN, for as long as the packet is known to be in it.
    let mut still_in = start.id;
    for step in chain {
        let Step {
            device: dev,
            in_port,
            out_port,
            ..
        } = step;
        let in_vlan = step.in_vlan.or(still_in);
        if !start.all_the_way
            && still_in.is_some_and(|v| read.tables.get(dev).is_none_or(|t| routes_for(t, v)))
        {
            still_in = None;
        }
        let out_vlan = step.out_vlan.or(still_in);
        let mut checks = Vec::new();
        let faults: Vec<String> = read
            .findings
            .iter()
            .filter(|f| f.device == *dev && forwards(f.layer) && f.severity >= Severity::Warning)
            .map(|f| f.id.clone())
            .collect();
        let Some(t) = read.tables.get(dev) else {
            checks.push(check(
                REACHED.into(),
                false,
                match read.unread.get(dev) {
                    Some(why) => format!("{dev} was not asked: {why}"),
                    None => format!("{dev} could not be read, so nothing past here is known"),
                },
            ));
            hops.push(Hop {
                device: dev.clone(),
                in_port: in_port.clone(),
                out_port: out_port.clone(),
                checks,
                faults,
            });
            continue;
        };
        let sources = read.sources.get(dev);
        for (which, port, vlan) in [("in", in_port, in_vlan), ("out", out_port, out_vlan)] {
            if port.is_empty() {
                continue;
            }
            if let Some((i, r)) = port_row(t, "interfaces", port) {
                let s = get(r, "status").to_ascii_lowercase();
                let ok = s == "up" || s == "connected";
                checks.push(cited(
                    check(
                        format!("{port} ({which}) up"),
                        ok,
                        if ok {
                            format!("{port} is up")
                        } else {
                            format!("{port} is {s}")
                        },
                    ),
                    sources,
                    "interfaces",
                    i,
                ));
            }
            if let Some((i, r)) = port_row(t, "counters", port) {
                let crc = crate::parse::number(get(r, "crc")).unwrap_or(0.0);
                let ie = crate::parse::number(get(r, "input_errors")).unwrap_or(0.0);
                if crc > 0.0 || ie > 0.0 {
                    let mut c = check(format!("{port} errors"), true, format!("{port} has {ie} input errors, {crc} CRC: it passes traffic, but loses some"));
                    c.warn = true;
                    checks.push(cited(c, sources, "counters", i));
                }
            }
            if let (Some(v), Some((i, r))) = (vlan, port_row(t, "switchport", port)) {
                if get(r, "mode").to_ascii_lowercase().contains("trunk") {
                    let ok = vlan_set(get(r, "allowed")).contains(&v);
                    checks.push(cited(
                        check(
                            format!("VLAN {v} on {port}"),
                            ok,
                            if ok {
                                format!("{port} carries VLAN {v}")
                            } else {
                                format!(
                                    "{port} does not carry VLAN {v} (allowed: {})",
                                    get(r, "allowed")
                                )
                            },
                        ),
                        sources,
                        "switchport",
                        i,
                    ));
                }
            }
        }
        let vlans: BTreeSet<u16> = in_vlan.into_iter().chain(out_vlan).collect();
        for v in vlans {
            for (i, r) in t.get("ip_interfaces").into_iter().flatten().enumerate() {
                if canon_port(get(r, "interface")) == format!("vlan{v}") {
                    for (dir, f) in [("inbound", "acl_in"), ("outbound", "acl_out")] {
                        let acl = get(r, f);
                        if !acl.is_empty() && !acl.eq_ignore_ascii_case("not set") {
                            checks.push(cited(check(format!("ACL on Vlan{v}"), true, format!("{acl} is applied {dir} on Vlan{v}; Corelens does not evaluate ACL entries, so read it with show ip access-lists {acl}")), sources, "ip_interfaces", i));
                        }
                    }
                }
            }
        }
        for f in read
            .findings
            .iter()
            // Where a modeled path stops is said on the leg that stops.
            .filter(|f| f.device == *dev && f.layer == Layer::Path && !is_end(&f.check))
        {
            let mut c = check(
                f.title.clone(),
                f.severity < Severity::Critical,
                f.says.clone(),
            );
            c.warn = f.severity == Severity::Warning;
            c.finding.clone_from(&f.id);
            c.command.clone_from(&f.command);
            c.asked_ms = f.asked_ms;
            checks.push(c);
        }
        for c in read
            .passed
            .get(dev)
            .into_iter()
            .flatten()
            .filter(|c| c.starts_with("path."))
        {
            checks.push(check(
                c.trim_start_matches("path.").replace('_', " "),
                true,
                "passed".into(),
            ));
        }
        hops.push(Hop {
            device: dev.clone(),
            in_port: in_port.clone(),
            out_port: out_port.clone(),
            checks,
            faults,
        });
    }
    let first_break = hops.iter().position(|h| h.checks.iter().any(|c| !c.ok));
    PathLeg {
        hops,
        first_break,
        ends_at: None,
    }
}

/// Marks where a modeled leg stops short: a check that fails on the hop it
/// stops at, and so the leg's break unless an earlier hop has one. `id` is
/// the finding that says so.
pub fn stop(leg: &mut PathLeg, end: &PathEnd, id: &str) {
    leg.ends_at = Some(end.device.clone());
    let Some(i) = leg
        .hops
        .iter()
        .rposition(|h| h.device == end.device)
        .or(leg.hops.len().checked_sub(1))
    else {
        return;
    };
    let mut c = check(
        match end.kind {
            EndKind::NoRoute | EndKind::Dropped => "the way on".into(),
            EndKind::Unknown => REACHED.into(),
        },
        false,
        end.why.clone(),
    );
    c.finding = id.into();
    if let Some(cite) = end.cites.iter().find(|x| x.device == end.device) {
        c.command.clone_from(&cite.command);
        c.asked_ms = cite.at_ms;
        c.collected = cite.collected;
    }
    // The hop may say it already, from the device's own answer just now.
    if id.is_empty() || !leg.hops[i].checks.iter().any(|x| x.finding == id) {
        leg.hops[i].checks.push(c);
    }
    leg.first_break = Some(leg.first_break.map_or(i, |b| b.min(i)));
}

/// The hops' verdicts along `chain`, which is also the result's first leg.
pub fn walk(chain: &[Step], read: &Read<'_>, start: StartVlan, src: &str, dst: &str) -> PathResult {
    let first = leg(chain, read, start);
    PathResult {
        src: src.into(),
        dst: dst.into(),
        hops: first.hops.clone(),
        first_break: first.first_break,
        probe: Vec::new(),
        note: String::new(),
        legs: vec![first],
        open_ends: Vec::new(),
        modeled: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(a: &str, ap: &str, b: &str, bp: &str) -> TopoLink {
        TopoLink {
            a: a.into(),
            a_port: ap.into(),
            b: b.into(),
            b_port: bp.into(),
        }
    }

    #[test]
    fn the_route_names_each_hops_ports() {
        let links = [
            l("ACC1", "Gi1/0/48", "DIST1", "Gi1/0/1"),
            l("DIST1", "Gi1/0/2", "CORE1", "Te1/1/1"),
            l("DIST1", "Gi1/0/3", "ACC2", "Gi1/0/48"),
        ];
        let r = route(&links, "ACC1", "CORE1").unwrap();
        assert_eq!(
            r,
            vec![
                ("ACC1".into(), "".into(), "Gi1/0/48".into()),
                ("DIST1".into(), "Gi1/0/1".into(), "Gi1/0/2".into()),
                ("CORE1".into(), "Te1/1/1".into(), "".into())
            ]
        );
        assert!(route(&links, "ACC1", "NOWHERE").is_none());
        assert_eq!(route(&links, "ACC1", "ACC1").unwrap().len(), 1);
    }

    fn row(fields: &[(&str, &str)]) -> BTreeMap<String, String> {
        fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn source(command: &str, asked_ms: i64, rows: std::ops::Range<usize>) -> crate::rules::Source {
        crate::rules::Source {
            command: command.into(),
            asked_ms,
            rows,
        }
    }

    fn found(id: &str, layer: Layer, severity: Severity, command: &str, asked_ms: i64) -> Finding {
        Finding {
            id: id.into(),
            check: id.split('|').next().unwrap().into(),
            title: format!("{id} title"),
            layer,
            severity,
            device: "SW1".into(),
            says: format!("{id} says"),
            fields: BTreeMap::new(),
            evidence: Vec::new(),
            fix: None,
            command: command.into(),
            asked_ms,
            cites: Vec::new(),
        }
    }

    /// SW1 entered on Gi1/0/1 and left by Gi1/0/2, both up; Gi1/0/2 has
    /// CRC errors; the trunk carries VLAN 10. The interfaces table was
    /// filled by two answers, so each port's check cites its own.
    fn sw1() -> (BTreeMap<String, DeviceTables>, BTreeMap<String, Sources>) {
        let t: DeviceTables = [
            (
                "interfaces".to_string(),
                vec![
                    row(&[("port", "Gi1/0/1"), ("status", "connected")]),
                    row(&[("port", "Gi1/0/2"), ("status", "connected")]),
                ],
            ),
            (
                "counters".to_string(),
                vec![row(&[
                    ("port", "GigabitEthernet1/0/2"),
                    ("crc", "17"),
                    ("input_errors", "17"),
                ])],
            ),
            (
                "switchport".to_string(),
                vec![row(&[
                    ("port", "Gi1/0/1"),
                    ("mode", "trunk"),
                    ("allowed", "1-20"),
                ])],
            ),
        ]
        .into();
        let s: Sources = [
            (
                "interfaces".to_string(),
                vec![
                    source("show interfaces status | include Gi1/0/1", 1_000, 0..1),
                    source("show interfaces status | include Gi1/0/2", 2_000, 1..2),
                ],
            ),
            (
                "counters".to_string(),
                vec![source("show interfaces", 3_000, 0..1)],
            ),
            (
                "switchport".to_string(),
                vec![source("show interfaces switchport", 4_000, 0..1)],
            ),
        ]
        .into();
        (
            [("SW1".to_string(), t)].into(),
            [("SW1".to_string(), s)].into(),
        )
    }

    fn step(device: &str, in_port: &str, out_port: &str) -> Step {
        (device.into(), in_port.into(), out_port.into()).into()
    }

    fn chain() -> Vec<Step> {
        vec![step("SW1", "Gi1/0/1", "Gi1/0/2"), step("SW2", "Gi0/1", "")]
    }

    /// The path starts in this VLAN and is not known to stay in it.
    fn from(vlan: u16) -> StartVlan {
        StartVlan {
            id: Some(vlan),
            all_the_way: false,
        }
    }

    fn on<'a>(r: &'a PathResult, what: &str) -> &'a HopCheck {
        r.hops[0]
            .checks
            .iter()
            .find(|c| c.what == what)
            .unwrap_or_else(|| panic!("no check {what}: {:#?}", r.hops[0].checks))
    }

    #[test]
    fn a_hops_checks_cite_the_answer_they_were_read_from() {
        let (tables, sources) = sw1();
        let passed = BTreeMap::new();
        let none = BTreeMap::new();
        let read = Read {
            tables: &tables,
            sources: &sources,
            findings: &[],
            passed: &passed,
            unread: &none,
        };
        let r = walk(&chain(), &read, from(10), "SW1", "SW2");
        let up_in = on(&r, "Gi1/0/1 (in) up");
        assert_eq!(
            (up_in.command.as_str(), up_in.asked_ms, up_in.ok, up_in.warn),
            (
                "show interfaces status | include Gi1/0/1",
                1_000,
                true,
                false
            )
        );
        let up_out = on(&r, "Gi1/0/2 (out) up");
        assert_eq!(
            (up_out.command.as_str(), up_out.asked_ms),
            ("show interfaces status | include Gi1/0/2", 2_000)
        );
        let vlan = on(&r, "VLAN 10 on Gi1/0/1");
        assert_eq!(
            (vlan.command.as_str(), vlan.asked_ms, vlan.ok),
            ("show interfaces switchport", 4_000, true)
        );
        // Errors pass traffic: the hop is degraded, not broken.
        let errors = on(&r, "Gi1/0/2 errors");
        assert_eq!(
            (
                errors.ok,
                errors.warn,
                errors.command.as_str(),
                errors.asked_ms
            ),
            (true, true, "show interfaces", 3_000)
        );
        assert!(
            r.hops[0].checks.iter().all(|c| c.finding.is_empty()),
            "no check here is a finding"
        );
        // SW2 was not read: the path breaks there, as before.
        assert_eq!(r.first_break, Some(1));
        assert_eq!(r.hops[1].checks.len(), 1);
        assert!(!r.hops[1].checks[0].ok && r.hops[1].checks[0].command.is_empty());
        // The result's first leg is its hops.
        assert_eq!(r.legs.len(), 1);
        assert_eq!(
            (r.legs[0].hops.len(), r.legs[0].first_break),
            (r.hops.len(), r.first_break)
        );
    }

    #[test]
    fn a_path_layer_finding_is_its_hops_check_and_below_critical_it_degrades() {
        let (tables, sources) = sw1();
        let passed = BTreeMap::new();
        let none = BTreeMap::new();
        let findings = [
            found(
                "path.no_route|sw1",
                Layer::Path,
                Severity::Critical,
                "show ip route 192.0.2.9",
                5_000,
            ),
            found(
                "path.policy_warn|sw1",
                Layer::Path,
                Severity::Warning,
                "test security-policy-match",
                6_000,
            ),
        ];
        let read = Read {
            tables: &tables,
            sources: &sources,
            findings: &findings,
            passed: &passed,
            unread: &none,
        };
        let r = walk(&chain(), &read, StartVlan::default(), "SW1", "SW2");
        let no_route = on(&r, "path.no_route|sw1 title");
        assert_eq!(
            (
                no_route.ok,
                no_route.warn,
                no_route.finding.as_str(),
                no_route.command.as_str(),
                no_route.asked_ms
            ),
            (
                false,
                false,
                "path.no_route|sw1",
                "show ip route 192.0.2.9",
                5_000
            )
        );
        let warned = on(&r, "path.policy_warn|sw1 title");
        assert_eq!(
            (
                warned.ok,
                warned.warn,
                warned.finding.as_str(),
                warned.asked_ms
            ),
            (true, true, "path.policy_warn|sw1", 6_000)
        );
        // The first break is still the first check that is not ok.
        assert_eq!(r.first_break, Some(0));
        assert!(
            r.hops
                .iter()
                .flat_map(|h| &h.checks)
                .all(|c| !(c.warn && !c.ok)),
            "a check that fails is broken, not degraded"
        );
    }

    #[test]
    fn a_hops_faults_are_its_devices_forwarding_findings_at_warning_or_worse() {
        let (tables, sources) = sw1();
        let passed = BTreeMap::new();
        let none = BTreeMap::new();
        let findings = [
            found(
                "l1.crc_errors|sw1|gi1/0/2",
                Layer::L1,
                Severity::Warning,
                "show interfaces",
                3_000,
            ),
            found(
                "l2.err_disabled|sw1|gi1/0/9",
                Layer::L2,
                Severity::Critical,
                "show interfaces status err-disabled",
                3_000,
            ),
            found(
                "x.firewall_drop|sw1",
                Layer::Firewall,
                Severity::Warning,
                "",
                0,
            ),
            found(
                "l3.svi_note|sw1",
                Layer::L3,
                Severity::Info,
                "show ip interface brief",
                3_000,
            ),
            found(
                "health.cpu_high|sw1",
                Layer::Health,
                Severity::Critical,
                "show processes cpu",
                3_000,
            ),
            found(
                "services.ntp_unsynced|sw1",
                Layer::Services,
                Severity::Warning,
                "show ntp status",
                3_000,
            ),
            found(
                "drift.unsaved|sw1",
                Layer::Drift,
                Severity::Warning,
                "show running-config",
                3_000,
            ),
        ];
        let read = Read {
            tables: &tables,
            sources: &sources,
            findings: &findings,
            passed: &passed,
            unread: &none,
        };
        let r = walk(&chain(), &read, from(10), "SW1", "SW2");
        assert_eq!(
            r.hops[0].faults,
            vec![
                "l1.crc_errors|sw1|gi1/0/2".to_string(),
                "l2.err_disabled|sw1|gi1/0/9".into(),
                "x.firewall_drop|sw1".into()
            ]
        );
        assert!(r.hops[1].faults.is_empty());
        // Faults mark a hop degraded; they do not move the break.
        assert_eq!(r.first_break, Some(1));
    }

    #[test]
    fn each_further_path_is_its_own_leg() {
        let (tables, sources) = sw1();
        let passed = BTreeMap::new();
        let none = BTreeMap::new();
        let read = Read {
            tables: &tables,
            sources: &sources,
            findings: &[],
            passed: &passed,
            unread: &none,
        };
        let other = vec![step("SW1", "Gi1/0/1", "Gi1/0/2")];
        let l = leg(&other, &read, from(10));
        assert_eq!((l.hops.len(), l.first_break), (1, None));
        assert!(
            l.hops[0].checks.iter().any(|c| c.warn),
            "the leg's hop is judged as the main path's is"
        );
    }

    /// A path whose steps say no VLAN is in the source's until a device
    /// routes for it, and a step that says its own is judged by that: the
    /// trunk to a server does not carry the VLAN of the client.
    #[test]
    fn the_sources_vlan_is_asked_for_only_as_far_as_its_gateway() {
        let addressed = |interface: &str, ip: &str| row(&[("interface", interface), ("ip", ip)]);
        let trunk = |port: &str, allowed: &str| {
            row(&[("port", port), ("mode", "trunk"), ("allowed", allowed)])
        };
        let device = |ports: Vec<BTreeMap<String, String>>, ips: Vec<BTreeMap<String, String>>| {
            DeviceTables::from([
                ("switchport".to_string(), ports),
                ("ip_interfaces".to_string(), ips),
            ])
        };
        let tables: BTreeMap<String, DeviceTables> = [
            // A switch with one address, its own, in the client's VLAN.
            (
                "ACC".to_string(),
                device(
                    vec![trunk("Gi1/0/48", "20")],
                    vec![addressed("Vlan10", "192.0.2.9")],
                ),
            ),
            (
                "DIST".to_string(),
                device(
                    vec![trunk("Gi1/0/1", "10"), trunk("Gi1/0/2", "20")],
                    vec![
                        addressed("Vlan10", "192.0.2.1"),
                        addressed("Vlan20", "198.51.100.1"),
                    ],
                ),
            ),
            (
                "SRV".to_string(),
                device(vec![trunk("Gi1/0/1", "20")], Vec::new()),
            ),
        ]
        .into();
        let (sources, passed, none) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        let read = Read {
            tables: &tables,
            sources: &sources,
            findings: &[],
            passed: &passed,
            unread: &none,
        };
        let chain = [
            step("DIST", "Gi1/0/1", "Gi1/0/2"),
            step("SRV", "Gi1/0/1", ""),
        ];
        let l = leg(&chain, &read, from(10));
        assert_eq!(l.first_break, None, "{l:#?}");
        assert!(l.hops[0]
            .checks
            .iter()
            .any(|c| c.what == "VLAN 10 on Gi1/0/1"));
        // Before the gateway it is asked for, a switch's own address there
        // or not, and all the way where the far end is in the VLAN too.
        let l = leg(&[step("ACC", "", "Gi1/0/48")], &read, from(10));
        assert_eq!(l.first_break, Some(0), "{l:#?}");
        let whole = StartVlan {
            all_the_way: true,
            ..from(10)
        };
        assert_eq!(leg(&chain, &read, whole).first_break, Some(0));
        // A modeled step says which VLAN the packet is in at each port.
        let mut modeled = chain.clone();
        modeled[0].in_vlan = Some(10);
        modeled[0].out_vlan = Some(20);
        modeled[1].in_vlan = Some(20);
        let l = leg(&modeled, &read, StartVlan::default());
        assert_eq!(l.first_break, None, "{l:#?}");
        modeled[1].in_vlan = Some(30);
        let l = leg(&modeled, &read, StartVlan::default());
        assert_eq!(l.first_break, Some(1), "{l:#?}");
    }
}
