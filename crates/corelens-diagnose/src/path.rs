//! Path mode: the devices between two endpoints, as the project's links
//! join them, and at each one whether the packet would get through — the
//! ports up, the VLAN carried on a trunk, a route onward, an ACL in the
//! way, a firewall's policy — and the first hop where it would not.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::Ipv4Addr;

use crate::analyses::{canon_port, vlan_set, DeviceTables};
use crate::model::{Finding, Hop, HopCheck, PathLeg, PathResult, TopoLink};
use crate::playbook::{Layer, Severity};
use crate::rules::{source_of, Sources};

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

/// One path's hops, each judged, and the first where it breaks.
pub fn leg(chain: &[(String, String, String)], read: &Read<'_>, vlan: Option<u16>) -> PathLeg {
    let mut hops = Vec::new();
    for (dev, in_port, out_port) in chain {
        let mut checks = Vec::new();
        let faults: Vec<String> = read
            .findings
            .iter()
            .filter(|f| f.device == *dev && forwards(f.layer) && f.severity >= Severity::Warning)
            .map(|f| f.id.clone())
            .collect();
        let Some(t) = read.tables.get(dev) else {
            checks.push(check(
                "reached".into(),
                false,
                format!("{dev} could not be read, so nothing past here is known"),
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
        for (which, port) in [("in", in_port), ("out", out_port)] {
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
        if let Some(v) = vlan {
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
            .filter(|f| f.device == *dev && f.layer == Layer::Path)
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
    PathLeg { hops, first_break }
}

/// The hops' verdicts along `chain`, which is also the result's first leg.
pub fn walk(
    chain: &[(String, String, String)],
    read: &Read<'_>,
    vlan: Option<u16>,
    src: &str,
    dst: &str,
) -> PathResult {
    let first = leg(chain, read, vlan);
    PathResult {
        src: src.into(),
        dst: dst.into(),
        hops: first.hops.clone(),
        first_break: first.first_break,
        probe: Vec::new(),
        note: String::new(),
        legs: vec![first],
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

    fn chain() -> Vec<(String, String, String)> {
        vec![
            ("SW1".into(), "Gi1/0/1".into(), "Gi1/0/2".into()),
            ("SW2".into(), "Gi0/1".into(), String::new()),
        ]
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
        let read = Read {
            tables: &tables,
            sources: &sources,
            findings: &[],
            passed: &passed,
        };
        let r = walk(&chain(), &read, Some(10), "SW1", "SW2");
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
        };
        let r = walk(&chain(), &read, None, "SW1", "SW2");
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
        };
        let r = walk(&chain(), &read, Some(10), "SW1", "SW2");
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
        let read = Read {
            tables: &tables,
            sources: &sources,
            findings: &[],
            passed: &passed,
        };
        let other = vec![(
            "SW1".to_string(),
            "Gi1/0/1".to_string(),
            "Gi1/0/2".to_string(),
        )];
        let l = leg(&other, &read, Some(10));
        assert_eq!((l.hops.len(), l.first_break), (1, None));
        assert!(
            l.hops[0].checks.iter().any(|c| c.warn),
            "the leg's hop is judged as the main path's is"
        );
    }
}
