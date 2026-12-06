//! What no single device can show: the two ends of a link compared, the
//! same VLAN's root and gateway across switches, an address claimed twice,
//! the diagram against what the devices say, and this run against the
//! last. They read the tables the playbooks fill (`interfaces`,
//! `switchport`, `neighbors`, `stp_root`, `fhrp`, `arp`, `ip_interfaces`,
//! `ospf`, `vlans`, `helpers`), so they do not care which vendor said it.
//! What each finding is called, how bad it is and which fix it takes is
//! data, in `resources/diagnose/analyses.yaml`. Each finding cites every
//! answer it was read from: the rows it compared, or the whole table where
//! what a device lacks counts, each traced to the command that filled it
//! and when that was answered.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::model::{Cite, Finding, Sources, TopoLink};
use crate::playbook::{Layer, Severity};
use crate::rules::{fill, finding_id};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisSpec {
    pub id: String,
    pub title: String,
    pub layer: Layer,
    pub severity: Severity,
    pub says: String,
    #[serde(default)]
    pub key: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub fix: Option<String>,
    pub passed: String,
    /// The tables the comparison reads, so an investigation can ask only
    /// the commands that fill them.
    #[serde(default)]
    pub needs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analyses {
    pub format: u32,
    pub version: u32,
    pub analyses: Vec<AnalysisSpec>,
}

impl Analyses {
    pub fn get(&self, id: &str) -> Option<&AnalysisSpec> {
        self.analyses.iter().find(|a| a.id == id)
    }
}

/// One device's tables, in the tables' own field names.
pub type DeviceTables = BTreeMap<String, Vec<BTreeMap<String, String>>>;

/// What the analyses are given.
pub struct Input<'a> {
    /// Device name → its tables, for the devices reached this run.
    pub now: &'a BTreeMap<String, DeviceTables>,
    /// The same, from the previous run of this scope, when there was one.
    pub before: Option<&'a BTreeMap<String, DeviceTables>>,
    pub links: &'a [TopoLink],
    /// Device name → its role in the project ("core", "access", …).
    pub roles: &'a BTreeMap<String, String>,
    /// Device name → the answers that filled its tables this run.
    pub sources: &'a BTreeMap<String, Sources>,
    /// The previous run's id and the answers that filled its tables, when
    /// there was one.
    pub before_sources: Option<(&'a str, &'a BTreeMap<String, Sources>)>,
}

/// One row of a table.
type TableRow = BTreeMap<String, String>;

/// What a comparison read on one device: a row, or the whole table where
/// what it lacks counts too.
#[derive(Clone, Copy)]
struct Read<'r> {
    device: &'r str,
    table: &'static str,
    /// A reference into the input's own table, so its answer can be found.
    row: Option<&'r TableRow>,
    /// Read from the previous run's tables.
    before: bool,
}

fn row_of<'r>(device: &'r str, table: &'static str, row: &'r TableRow) -> Read<'r> {
    Read {
        device,
        table,
        row: Some(row),
        before: false,
    }
}

fn whole<'r>(device: &'r str, table: &'static str) -> Read<'r> {
    Read {
        device,
        table,
        row: None,
        before: false,
    }
}

fn earlier<'r>(device: &'r str, table: &'static str, row: &'r TableRow) -> Read<'r> {
    Read {
        device,
        table,
        row: Some(row),
        before: true,
    }
}

/// The answers a read came from: the one that filled its row, or every one
/// that filled its table. Nothing where the table was never filled.
fn resolve(input: &Input<'_>, r: &Read<'_>) -> Vec<Cite> {
    let (tables, sources, run) = if r.before {
        match (input.before, input.before_sources) {
            (Some(t), Some((id, s))) => (t, s, id),
            _ => return Vec::new(),
        }
    } else {
        (input.now, input.sources, "")
    };
    let Some(filled) = sources.get(r.device).and_then(|s| s.get(r.table)) else {
        return Vec::new();
    };
    let index = r.row.and_then(|row| {
        tables
            .get(r.device)
            .and_then(|t| rows(t, r.table).iter().position(|x| std::ptr::eq(x, row)))
    });
    filled
        .iter()
        .filter(|s| index.is_none_or(|i| s.rows.contains(&i)))
        .map(|s| Cite {
            device: r.device.to_string(),
            table: r.table.to_string(),
            command: s.command.clone(),
            at_ms: s.asked_ms,
            run: run.to_string(),
        })
        .collect()
}

/// Every read's answers, each once, those of `device` first.
fn cites(input: &Input<'_>, device: &str, reads: &[Read<'_>]) -> Vec<Cite> {
    let mut out: Vec<Cite> = Vec::new();
    for c in reads.iter().flat_map(|r| resolve(input, r)) {
        if !out.iter().any(|o| {
            o.device == c.device && o.command == c.command && o.at_ms == c.at_ms && o.run == c.run
        }) {
            out.push(c);
        }
    }
    out.sort_by_key(|c| c.device != device);
    out
}

/// A port's name in one spelling: `GigabitEthernet1/0/1`, `Gi1/0/1` and
/// `gi1/0/1` are the same port.
pub fn canon_port(p: &str) -> String {
    let p = p.trim().to_ascii_lowercase().replace(' ', "");
    let split = p.find(|c: char| c.is_ascii_digit()).unwrap_or(p.len());
    let (letters, rest) = p.split_at(split);
    let short = match letters {
        l if l.starts_with("gi") => "gi",
        l if l.starts_with("te") => "te",
        l if l.starts_with("fa") => "fa",
        l if l.starts_with("twe") => "twe",
        l if l.starts_with("two") || l == "tw" => "tw",
        l if l.starts_with("fo") => "fo",
        l if l.starts_with("hu") => "hu",
        l if l.starts_with("et") => "eth",
        l if l.starts_with("po") => "po",
        l if l.starts_with("vl") => "vlan",
        l if l.starts_with("mg") || l.starts_with("ma") => "mgmt",
        l => l,
    };
    format!("{short}{rest}")
}

/// A VLAN list as devices write one: `1-10,20`, `ALL`, `none`.
pub fn vlan_set(list: &str) -> BTreeSet<u16> {
    let l = list.trim().to_ascii_lowercase();
    if l.is_empty() || l == "none" {
        return BTreeSet::new();
    }
    if l == "all" || l == "1-4094" || l == "1-4095" {
        return (1..=4094).collect();
    }
    let mut out = BTreeSet::new();
    for part in l.split([',', ' ']).filter(|p| !p.is_empty()) {
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>()) {
                if a <= b && b <= 4094 {
                    out.extend(a..=b);
                }
            }
        } else if let Ok(v) = part.parse::<u16>() {
            out.insert(v);
        }
    }
    out
}

fn rows<'a>(t: &'a DeviceTables, table: &str) -> &'a [BTreeMap<String, String>] {
    t.get(table).map(Vec::as_slice).unwrap_or(&[])
}

fn get<'a>(r: &'a BTreeMap<String, String>, f: &str) -> &'a str {
    r.get(f).map(String::as_str).unwrap_or("")
}

fn port_row<'a>(
    t: &'a DeviceTables,
    table: &str,
    field: &str,
    port: &str,
) -> Option<&'a BTreeMap<String, String>> {
    let want = canon_port(port);
    rows(t, table)
        .iter()
        .find(|r| canon_port(get(r, field)) == want)
}

/// The two ends of every link both of whose devices were reached: the
/// diagram's links, and those the devices' own neighbour tables show.
fn ends(input: &Input<'_>) -> Vec<TopoLink> {
    let mut out: Vec<TopoLink> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |l: TopoLink, out: &mut Vec<TopoLink>| {
        if l.a_port.is_empty() || l.b_port.is_empty() {
            return;
        }
        let mut k = [
            (l.a.to_lowercase(), canon_port(&l.a_port)),
            (l.b.to_lowercase(), canon_port(&l.b_port)),
        ];
        k.sort();
        if seen.insert(k) {
            out.push(l);
        }
    };
    for l in input.links {
        if input.now.contains_key(&l.a) && input.now.contains_key(&l.b) {
            add(l.clone(), &mut out);
        }
    }
    for (dev, t) in input.now {
        for n in rows(t, "neighbors") {
            let remote = get(n, "remote");
            if let Some(peer) = peer_named(input, remote) {
                if &peer != dev {
                    add(
                        TopoLink {
                            a: dev.clone(),
                            a_port: get(n, "local_port").into(),
                            b: peer,
                            b_port: get(n, "remote_port").into(),
                        },
                        &mut out,
                    );
                }
            }
        }
    }
    out
}

/// The reached device a neighbour table's name means: `SW2`,
/// `SW2.example.test`, `SW2(FDO123)`.
fn peer_named(input: &Input<'_>, remote: &str) -> Option<String> {
    let r = remote.trim().to_ascii_lowercase();
    let base = r.split(['.', '(']).next().unwrap_or("");
    input
        .now
        .keys()
        .find(|d| {
            let d = d.to_ascii_lowercase();
            !d.is_empty() && (d == r || d == base)
        })
        .cloned()
}

struct Out<'a> {
    specs: &'a Analyses,
    input: &'a Input<'a>,
    findings: Vec<Finding>,
    /// Analyses that ran (had something to compare) and found nothing.
    ran: BTreeSet<String>,
}

impl Out<'_> {
    fn ran(&mut self, id: &str) {
        self.ran.insert(id.to_string());
    }
    /// A finding of `id` on `device`, citing what `reads` were answered by.
    fn add(
        &mut self,
        id: &str,
        device: &str,
        fields: BTreeMap<String, String>,
        evidence: Vec<String>,
        reads: &[Read<'_>],
    ) {
        self.ran(id);
        let Some(mut f) = make(self.specs, id, device, fields, evidence) else {
            return;
        };
        f.cited(cites(self.input, device, reads));
        if !self.findings.iter().any(|x| x.id == f.id) {
            self.findings.push(f);
        }
    }
}

/// A finding of analysis `id`, worded as its spec says.
pub fn make(
    specs: &Analyses,
    id: &str,
    device: &str,
    fields: BTreeMap<String, String>,
    evidence: Vec<String>,
) -> Option<Finding> {
    let spec = specs.get(id)?;
    let mut ev: Vec<String> = spec
        .evidence
        .iter()
        .filter_map(|f| {
            fields
                .get(f)
                .filter(|v| !v.is_empty())
                .map(|v| format!("{f}: {v}"))
        })
        .collect();
    ev.extend(evidence);
    Some(Finding {
        id: finding_id(id, device, &spec.key, &fields),
        check: id.to_string(),
        title: spec.title.clone(),
        layer: spec.layer,
        severity: spec.severity,
        device: device.to_string(),
        says: fill(&spec.says, device, &fields),
        fields,
        evidence: ev,
        fix: spec.fix.clone(),
        command: String::new(),
        asked_ms: 0,
        cites: Vec::new(),
    })
}

/// The lines of a configuration that are configuration: blank lines,
/// comments, the banner the device prints around it, and what `ignore`
/// matches are not.
/// IOS's line above a saved configuration, "Using 5738 out of 2097152
/// bytes" (with ", uncompressed size = … bytes" when compressed): how much
/// of NVRAM it fills, not configuration.
fn is_nvram_size(t: &str) -> bool {
    t.starts_with("Using ") && t.contains(" out of ") && t.contains(" bytes")
}

fn config_lines(text: &str, ignore: &[regex::Regex]) -> Vec<String> {
    text.replace("\r\n", "\n")
        .lines()
        .map(str::trim_end)
        .filter(|l| {
            let t = l.trim();
            !t.is_empty()
                && t != "!"
                && !t.starts_with("Building configuration")
                && !t.starts_with("Current configuration")
                && !is_nvram_size(t)
                && !t.starts_with("!Time:")
                && !t.starts_with("!Command:")
                && t != "end"
                && !ignore.iter().any(|r| r.is_match(l))
        })
        .map(str::to_string)
        .collect()
}

/// What one configuration has that the other lacks: `('-', line)` for a
/// line only `from` has, `('+', line)` for one only `to` has. The lines are
/// returned bare, so whoever shows them can redact each as the
/// configuration line it is before marking it.
pub fn config_diff(from: &str, to: &str, ignore: &[regex::Regex]) -> Vec<(char, String)> {
    let a = config_lines(from, ignore);
    let b = config_lines(to, ignore);
    let sa: BTreeSet<&String> = a.iter().collect();
    let sb: BTreeSet<&String> = b.iter().collect();
    let mut out: Vec<(char, String)> = a
        .iter()
        .filter(|l| !sb.contains(l))
        .map(|l| ('-', l.clone()))
        .collect();
    out.extend(
        b.iter()
            .filter(|l| !sa.contains(l))
            .map(|l| ('+', l.clone())),
    );
    out
}

fn f(pairs: &[(&str, String)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn is_trunk(r: &BTreeMap<String, String>) -> bool {
    get(r, "mode").to_ascii_lowercase().contains("trunk")
}

fn vlans_on(t: &DeviceTables) -> BTreeSet<u16> {
    rows(t, "vlans")
        .iter()
        .filter(|r| !get(r, "status").to_ascii_lowercase().contains("suspend"))
        .filter_map(|r| get(r, "vlan").parse().ok())
        .collect()
}

/// Duplex as one word: `a-full` and `full` are both `full`.
fn duplex(s: &str) -> String {
    s.to_ascii_lowercase().trim_start_matches("a-").to_string()
}

fn hard_set(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    !l.starts_with("a-") && !l.starts_with("auto") && !l.is_empty()
}

fn up(status: &str) -> bool {
    matches!(status.to_ascii_lowercase().as_str(), "up" | "connected")
}

/// Every analysis, in a fixed order.
pub fn run<'a>(specs: &'a Analyses, input: &'a Input<'a>) -> (Vec<Finding>, BTreeSet<String>) {
    let mut out = Out {
        specs,
        input,
        findings: Vec::new(),
        ran: BTreeSet::new(),
    };
    let links = ends(input);
    link_checks(&mut out, input, &links);
    expected_up(&mut out, input, &links);
    spanning_tree(&mut out, input);
    gateways(&mut out, input);
    addresses(&mut out, input);
    drift(&mut out, input);
    ospf(&mut out, input);
    helpers(&mut out, input);
    route_targets(&mut out, input);
    nat_rules(&mut out, input);
    acl_order(&mut out, input);
    vpn_peers(&mut out, input);
    addressed_ports(&mut out, input);
    access_points(&mut out, input);
    let ran = out
        .ran
        .iter()
        .filter(|id| !out.findings.iter().any(|f| &&f.check == id))
        .cloned()
        .collect();
    (out.findings, ran)
}

fn link_checks(out: &mut Out<'_>, input: &Input<'_>, links: &[TopoLink]) {
    for l in links {
        let (ta, tb) = (&input.now[&l.a], &input.now[&l.b]);
        if let (Some(sa), Some(sb)) = (
            port_row(ta, "switchport", "port", &l.a_port),
            port_row(tb, "switchport", "port", &l.b_port),
        ) {
            if is_trunk(sa) && is_trunk(sb) {
                out.ran("x.trunk_vlan_mismatch");
                out.ran("x.native_vlan_mismatch");
                let (aa, ab) = (vlan_set(get(sa, "allowed")), vlan_set(get(sb, "allowed")));
                let both: BTreeSet<u16> =
                    vlans_on(ta).intersection(&vlans_on(tb)).copied().collect();
                for (dev, port, peer, peer_port, have, lack) in [
                    (&l.a, &l.a_port, &l.b, &l.b_port, &ab, &aa),
                    (&l.b, &l.b_port, &l.a, &l.a_port, &aa, &ab),
                ] {
                    for v in have.difference(lack).filter(|v| both.contains(v)) {
                        let allowed = if dev == &l.a {
                            get(sa, "allowed")
                        } else {
                            get(sb, "allowed")
                        };
                        out.add(
                            "x.trunk_vlan_mismatch",
                            dev,
                            f(&[
                                ("port", port.clone()),
                                ("vlan", v.to_string()),
                                ("peer", peer.clone()),
                                ("peer_port", peer_port.clone()),
                                ("allowed", allowed.to_string()),
                            ]),
                            vec![
                                format!("{dev} {port} allows: {allowed}"),
                                format!(
                                    "{peer} {peer_port} allows: {}",
                                    if dev == &l.a {
                                        get(sb, "allowed")
                                    } else {
                                        get(sa, "allowed")
                                    }
                                ),
                            ],
                            &[
                                row_of(&l.a, "switchport", sa),
                                row_of(&l.b, "switchport", sb),
                                whole(&l.a, "vlans"),
                                whole(&l.b, "vlans"),
                            ],
                        );
                    }
                }
                let (na, nb) = (get(sa, "native"), get(sb, "native"));
                if !na.is_empty() && !nb.is_empty() && na != nb {
                    out.add(
                        "x.native_vlan_mismatch",
                        &l.a,
                        f(&[
                            ("port", l.a_port.clone()),
                            ("native", na.into()),
                            ("peer", l.b.clone()),
                            ("peer_port", l.b_port.clone()),
                            ("peer_native", nb.into()),
                        ]),
                        Vec::new(),
                        &[
                            row_of(&l.a, "switchport", sa),
                            row_of(&l.b, "switchport", sb),
                        ],
                    );
                }
            }
        }
        if let (Some(ca), Some(cb)) = (
            port_row(ta, "counters", "port", &l.a_port),
            port_row(tb, "counters", "port", &l.b_port),
        ) {
            let (ma, mb) = (get(ca, "mtu"), get(cb, "mtu"));
            if !ma.is_empty() && !mb.is_empty() {
                out.ran("x.mtu_mismatch");
                if ma != mb {
                    // Said on the end that left the default, which is the one changed.
                    let a_changed = ma != "1500" || mb == "1500";
                    let (dev, port, peer, peer_port, mine, theirs) = if a_changed {
                        (&l.a, &l.a_port, &l.b, &l.b_port, ma, mb)
                    } else {
                        (&l.b, &l.b_port, &l.a, &l.a_port, mb, ma)
                    };
                    out.add(
                        "x.mtu_mismatch",
                        dev,
                        f(&[
                            ("port", port.clone()),
                            ("mtu", mine.into()),
                            ("peer", peer.clone()),
                            ("peer_port", peer_port.clone()),
                            ("peer_mtu", theirs.into()),
                        ]),
                        vec![
                            format!("{dev} {port}: MTU {mine} bytes"),
                            format!("{peer} {peer_port}: MTU {theirs} bytes"),
                        ],
                        &[row_of(&l.a, "counters", ca), row_of(&l.b, "counters", cb)],
                    );
                }
            }
        }
        if let (Some(ca), Some(cb)) = (
            port_row(ta, "counters", "port", &l.a_port),
            port_row(tb, "counters", "port", &l.b_port),
        ) {
            let crc = |r: &BTreeMap<String, String>| get(r, "crc").parse::<u64>().ok();
            if let (Some(xa), Some(xb)) = (crc(ca), crc(cb)) {
                out.ran("x.link_errors_both_ends");
                if xa > 0 && xb > 0 {
                    // Said on the end that counts more, where the damage shows most.
                    let (dev, port, peer, peer_port, mine, theirs) = if xa >= xb {
                        (&l.a, &l.a_port, &l.b, &l.b_port, xa, xb)
                    } else {
                        (&l.b, &l.b_port, &l.a, &l.a_port, xb, xa)
                    };
                    out.add(
                        "x.link_errors_both_ends",
                        dev,
                        f(&[
                            ("port", port.clone()),
                            ("crc", mine.to_string()),
                            ("peer", peer.clone()),
                            ("peer_port", peer_port.clone()),
                            ("peer_crc", theirs.to_string()),
                        ]),
                        vec![
                            format!("{dev} {port}: {mine} CRC errors"),
                            format!("{peer} {peer_port}: {theirs} CRC errors"),
                        ],
                        &[row_of(&l.a, "counters", ca), row_of(&l.b, "counters", cb)],
                    );
                }
            }
        }
        if let (Some(ia), Some(ib)) = (
            port_row(ta, "interfaces", "port", &l.a_port),
            port_row(tb, "interfaces", "port", &l.b_port),
        ) {
            if up(get(ia, "status")) && up(get(ib, "status")) {
                out.ran("x.duplex_mismatch");
                let (da, db) = (duplex(get(ia, "duplex")), duplex(get(ib, "duplex")));
                let (pa, pb) = (
                    get(ia, "speed")
                        .to_ascii_lowercase()
                        .trim_start_matches("a-")
                        .to_string(),
                    get(ib, "speed")
                        .to_ascii_lowercase()
                        .trim_start_matches("a-")
                        .to_string(),
                );
                let duplex_differs = !da.is_empty() && !db.is_empty() && da != db;
                let speed_differs = !pa.is_empty()
                    && !pb.is_empty()
                    && pa != pb
                    && !pa.starts_with("auto")
                    && !pb.starts_with("auto");
                if duplex_differs || speed_differs {
                    // The fix goes on the end that was set by hand (or the
                    // half-duplex one when both were).
                    let a_first = hard_set(get(ia, "duplex"))
                        && (!hard_set(get(ib, "duplex")) || da == "half");
                    let (dev, port, peer, peer_port, mine, theirs) = if a_first {
                        (&l.a, &l.a_port, &l.b, &l.b_port, ia, ib)
                    } else {
                        (&l.b, &l.b_port, &l.a, &l.a_port, ib, ia)
                    };
                    out.add(
                        "x.duplex_mismatch",
                        dev,
                        f(&[
                            ("port", port.clone()),
                            ("duplex", get(mine, "duplex").into()),
                            ("speed", get(mine, "speed").into()),
                            ("peer", peer.clone()),
                            ("peer_port", peer_port.clone()),
                            ("peer_duplex", get(theirs, "duplex").into()),
                            ("peer_speed", get(theirs, "speed").into()),
                        ]),
                        Vec::new(),
                        &[
                            row_of(&l.a, "interfaces", ia),
                            row_of(&l.b, "interfaces", ib),
                        ],
                    );
                }
            }
        }
    }
}

fn expected_up(out: &mut Out<'_>, input: &Input<'_>, links: &[TopoLink]) {
    // (device, port) → why it should be up, and what says so: the far end
    // of its link, or the port's own row in the previous run.
    let mut expected: BTreeMap<(String, String), (String, Vec<Read<'_>>)> = BTreeMap::new();
    for l in input.links.iter().chain(links) {
        for (d, p, peer, peer_port) in [
            (&l.a, &l.a_port, &l.b, &l.b_port),
            (&l.b, &l.b_port, &l.a, &l.a_port),
        ] {
            if !p.is_empty() {
                expected
                    .entry((d.clone(), canon_port(p)))
                    .or_insert_with(|| {
                        (
                            format!("it carries the link to {peer}"),
                            far_end(input, peer, peer_port, d),
                        )
                    });
            }
        }
    }
    if let Some(before) = input.before {
        for (d, t) in before {
            for r in rows(t, "interfaces") {
                if up(get(r, "status")) {
                    expected
                        .entry((d.clone(), canon_port(get(r, "port"))))
                        .or_insert_with(|| {
                            (
                                "it was up in the previous run".into(),
                                vec![earlier(d, "interfaces", r)],
                            )
                        });
                }
            }
        }
    }
    for ((dev, port), (why, because)) in &expected {
        let Some(t) = input.now.get(dev) else {
            continue;
        };
        let Some(r) = rows(t, "interfaces")
            .iter()
            .find(|r| &canon_port(get(r, "port")) == port)
        else {
            continue;
        };
        let status = get(r, "status").to_ascii_lowercase();
        out.ran("x.port_shut");
        out.ran("x.expected_up_down");
        let fields = f(&[
            ("port", get(r, "port").into()),
            ("status", status.clone()),
            ("why", why.clone()),
            ("description", get(r, "description").into()),
        ]);
        let mut reads = vec![row_of(dev, "interfaces", r)];
        reads.extend(because.iter().copied());
        match status.as_str() {
            "admin-down" | "disabled" => out.add("x.port_shut", dev, fields, Vec::new(), &reads),
            "down" | "notconnect" => out.add("x.expected_up_down", dev, fields, Vec::new(), &reads),
            _ => {}
        }
    }
}

/// The far end of a link, as its own device reported it: its port's row,
/// or else its neighbour rows that name `dev`.
fn far_end<'a>(input: &Input<'a>, peer: &str, peer_port: &str, dev: &str) -> Vec<Read<'a>> {
    let Some((name, t)) = input.now.get_key_value(peer) else {
        return Vec::new();
    };
    match port_row(t, "interfaces", "port", peer_port) {
        Some(r) if !peer_port.trim().is_empty() => vec![row_of(name, "interfaces", r)],
        _ => sees_back(input, peer, dev),
    }
}

/// `peer`'s neighbour rows that name `dev`.
fn sees_back<'a>(input: &Input<'a>, peer: &str, dev: &str) -> Vec<Read<'a>> {
    let Some((name, t)) = input.now.get_key_value(peer) else {
        return Vec::new();
    };
    rows(t, "neighbors")
        .iter()
        .filter(|n| peer_named(input, get(n, "remote")).as_deref() == Some(dev))
        .map(|n| row_of(name, "neighbors", n))
        .collect()
}

fn root_of<'t>(t: &'t DeviceTables, vlan: &str) -> Option<&'t TableRow> {
    rows(t, "stp_root").iter().find(|r| {
        get(r, "vlan")
            .trim_start_matches("VLAN")
            .trim_start_matches('0')
            == vlan.trim_start_matches('0')
    })
}

fn vlan_key(v: &str) -> String {
    v.to_ascii_uppercase()
        .trim_start_matches("VLAN")
        .trim_start_matches('0')
        .to_string()
}

/// No root port (IOS), or "This bridge is root" (NX-OS).
fn this_is_root(r: &BTreeMap<String, String>) -> bool {
    let p = get(r, "root_port").trim().to_ascii_lowercase();
    p.is_empty() || p.contains("this bridge") || p == "root"
}

fn spanning_tree(out: &mut Out<'_>, input: &Input<'_>) {
    // VLAN → (root bridge → the devices that say so, each with its row).
    type Saying<'t> = (&'t String, &'t TableRow);
    let mut roots: BTreeMap<String, BTreeMap<String, Vec<Saying<'_>>>> = BTreeMap::new();
    let mut is_root: BTreeMap<String, Saying<'_>> = BTreeMap::new();
    let mut priority: BTreeMap<String, String> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "stp_root") {
            let v = vlan_key(get(r, "vlan"));
            roots
                .entry(v.clone())
                .or_default()
                .entry(get(r, "root_id").to_ascii_lowercase())
                .or_default()
                .push((dev, r));
            if this_is_root(r) {
                is_root.insert(v.clone(), (dev, r));
            }
            priority
                .entry(v)
                .or_insert_with(|| get(r, "priority").to_string());
        }
    }
    for (vlan, by_root) in &roots {
        out.ran("x.stp_root_disagree");
        let says = |d: &String| by_root.values().flatten().any(|(x, _)| *x == d);
        if by_root.len() > 1 && input.links.iter().any(|l| says(&l.a) && says(&l.b)) {
            let first = by_root
                .values()
                .next()
                .and_then(|d| d.first())
                .map(|(d, _)| (*d).clone())
                .unwrap_or_default();
            let said: Vec<String> = by_root
                .iter()
                .map(|(root, devs)| {
                    format!(
                        "{} see root {root}",
                        devs.iter()
                            .map(|(d, _)| d.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })
                .collect();
            let reads: Vec<Read<'_>> = by_root
                .values()
                .flatten()
                .map(|(d, r)| row_of(d, "stp_root", r))
                .collect();
            out.add(
                "x.stp_root_disagree",
                &first,
                f(&[("vlan", vlan.clone()), ("roots", said.join("; "))]),
                said,
                &reads,
            );
        }
        if let Some((root_dev, root_row)) = is_root.get(vlan) {
            out.ran("x.stp_root_on_access");
            let role = input
                .roles
                .get(*root_dev)
                .map(|r| r.to_ascii_lowercase())
                .unwrap_or_default();
            // Only where a switch above access carries the VLAN and could be
            // its root: a branch's one switch, or a fabric leaf whose VLAN
            // stays on the leaf, is the root by design.
            let above: Vec<&Saying<'_>> = by_root
                .values()
                .flatten()
                .filter(|(d, _)| {
                    input
                        .roles
                        .get(*d)
                        .map(|r| r.to_ascii_lowercase())
                        .is_some_and(|r| r.contains("core") || r.contains("distribution"))
                })
                .collect();
            if !above.is_empty() && (role.contains("access") || role.contains("edge")) {
                let mut reads = vec![row_of(root_dev, "stp_root", root_row)];
                reads.extend(above.iter().map(|(d, r)| row_of(d, "stp_root", r)));
                out.add(
                    "x.stp_root_on_access",
                    root_dev,
                    f(&[("vlan", vlan.clone()), ("role", role)]),
                    Vec::new(),
                    &reads,
                );
            }
        }
    }
    let Some(before) = input.before else { return };
    for (dev, t) in before {
        for r in rows(t, "stp_root") {
            if !this_is_root(r) {
                continue;
            }
            // `dev` was the root of this VLAN last time.
            let vlan = vlan_key(get(r, "vlan"));
            let was = get(r, "root_id").to_ascii_lowercase();
            out.ran("x.stp_root_moved");
            let now_root = roots.get(&vlan).and_then(|m| m.keys().next().cloned());
            if let Some(now_root) = now_root.filter(|n| n != &was) {
                let new_dev = is_root
                    .get(&vlan)
                    .map(|(d, _)| (*d).clone())
                    .unwrap_or_else(|| "a device outside this scope".into());
                let mine = input.now.get(dev).and_then(|t| root_of(t, &vlan));
                let current_priority = mine
                    .map(|r| get(r, "priority").to_string())
                    .or_else(|| priority.get(&vlan).cloned())
                    .unwrap_or_default();
                let target = crate::parse::number(&current_priority)
                    .map(|p| (((p as i64 - 4096).max(0)) / 4096 * 4096).to_string())
                    .unwrap_or_default();
                // The previous run's root, and what this run says: the new
                // root's own row, or else a row that names it.
                let mut reads = vec![earlier(dev, "stp_root", r)];
                if let Some((d, nr)) = is_root.get(&vlan).or_else(|| {
                    roots
                        .get(&vlan)
                        .and_then(|m| m.get(&now_root))
                        .and_then(|v| v.first())
                }) {
                    reads.push(row_of(d, "stp_root", nr));
                }
                if let Some(m) = mine {
                    reads.push(row_of(dev, "stp_root", m));
                }
                out.add(
                    "x.stp_root_moved",
                    dev,
                    f(&[
                        ("vlan", vlan.clone()),
                        ("was", was.clone()),
                        ("now", now_root.clone()),
                        ("new_root", new_dev),
                        ("priority", target),
                    ]),
                    vec![
                        format!("previous run: {dev} was the root ({was})"),
                        format!("now: the root is {now_root}"),
                    ],
                    &reads,
                );
            }
        }
    }
}

fn gateways(out: &mut Out<'_>, input: &Input<'_>) {
    // Group → (device, state, the row).
    type Member<'t> = (&'t String, String, &'t TableRow);
    let mut groups: BTreeMap<String, Vec<Member<'_>>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "fhrp") {
            let key = if get(r, "vip").is_empty() {
                format!("{}/{}", canon_port(get(r, "interface")), get(r, "group"))
            } else {
                get(r, "vip").to_string()
            };
            groups
                .entry(key)
                .or_default()
                .push((dev, get(r, "state").to_ascii_lowercase(), r));
        }
    }
    for (vip, members) in &groups {
        out.ran("x.fhrp_split");
        out.ran("x.fhrp_no_active");
        let active: Vec<&Member<'_>> = members
            .iter()
            .filter(|(_, s, _)| s == "active" || s == "master")
            .collect();
        let first = members[0].2;
        let vlan = canon_port(get(first, "interface"))
            .trim_start_matches("vlan")
            .to_string();
        let fields = |devs: String| {
            f(&[
                ("vip", vip.clone()),
                ("group", get(first, "group").into()),
                ("interface", get(first, "interface").into()),
                ("vlan", vlan.clone()),
                ("devices", devs),
            ])
        };
        let reads: Vec<Read<'_>> = members
            .iter()
            .map(|(d, _, r)| row_of(d, "fhrp", r))
            .collect();
        if active.len() > 1 {
            out.add(
                "x.fhrp_split",
                active[0].0,
                fields(
                    active
                        .iter()
                        .map(|(d, _, _)| d.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                active.iter().map(|(d, s, _)| format!("{d}: {s}")).collect(),
                &reads,
            );
        } else if active.is_empty() && members.len() > 1 {
            out.add(
                "x.fhrp_no_active",
                members[0].0,
                fields(
                    members
                        .iter()
                        .map(|(d, _, _)| d.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                members
                    .iter()
                    .map(|(d, s, _)| format!("{d}: {s}"))
                    .collect(),
                &reads,
            );
        }
    }
}

/// Virtual router MACs (HSRP v1/v2, VRRP): an address answering from one
/// of these on two boxes is the gateway, not a duplicate.
fn virtual_mac(m: &str) -> bool {
    let m: String = m
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_hexdigit)
        .collect();
    m.starts_with("00000c07ac")
        || m.starts_with("00000c9ff")
        || m.starts_with("00005e0001")
        || m.starts_with("00005e0002")
}

fn addresses(out: &mut Out<'_>, input: &Input<'_>) {
    let vips: BTreeSet<String> = input
        .now
        .values()
        .flat_map(|t| rows(t, "fhrp").iter().map(|r| get(r, "vip").to_string()))
        .collect();
    let mut by_ip: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut seen_on: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // Address → the rows that put each of its MACs there.
    let mut read: BTreeMap<String, Vec<Read<'_>>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "arp") {
            let (ip, mac) = (get(r, "ip"), get(r, "mac").to_ascii_lowercase());
            if ip.is_empty()
                || mac.is_empty()
                || mac.contains("incomplete")
                || virtual_mac(&mac)
                || vips.contains(ip)
            {
                continue;
            }
            let mac: String = mac.chars().filter(char::is_ascii_hexdigit).collect();
            if by_ip.entry(ip.to_string()).or_default().insert(mac.clone()) {
                seen_on
                    .entry(ip.to_string())
                    .or_default()
                    .push(format!("{dev}: {ip} at {mac}"));
                read.entry(ip.to_string())
                    .or_default()
                    .push(row_of(dev, "arp", r));
            }
        }
    }
    if !by_ip.is_empty() {
        out.ran("x.duplicate_ip");
    }
    for (ip, macs) in &by_ip {
        if macs.len() > 1 {
            let first = seen_on[ip][0].split(':').next().unwrap_or("").to_string();
            out.add(
                "x.duplicate_ip",
                &first,
                f(&[
                    ("ip", ip.clone()),
                    ("macs", macs.iter().cloned().collect::<Vec<_>>().join(", ")),
                ]),
                seen_on[ip].clone(),
                &read[ip],
            );
        }
    }
    let mut configured: BTreeMap<String, Vec<(&String, &TableRow)>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "ip_interfaces") {
            let ip = get(r, "ip");
            if ip.is_empty() || ip.eq_ignore_ascii_case("unassigned") || vips.contains(ip) {
                continue;
            }
            configured.entry(ip.to_string()).or_default().push((dev, r));
        }
    }
    if !configured.is_empty() {
        out.ran("x.ip_on_two_devices");
    }
    for (ip, on) in configured {
        let devs: BTreeSet<&String> = on.iter().map(|(d, _)| *d).collect();
        if devs.len() > 1 {
            let reads: Vec<Read<'_>> = on
                .iter()
                .map(|(d, r)| row_of(d, "ip_interfaces", r))
                .collect();
            out.add(
                "x.ip_on_two_devices",
                on[0].0,
                f(&[
                    ("ip", ip.clone()),
                    (
                        "where",
                        on.iter()
                            .map(|(d, r)| format!("{d} {}", get(r, "interface")))
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                ]),
                on.iter()
                    .map(|(d, r)| format!("{d} {}: {ip}", get(r, "interface")))
                    .collect(),
                &reads,
            );
        }
    }
}

fn drift(out: &mut Out<'_>, input: &Input<'_>) {
    for l in input.links {
        let (Some(ta), Some(tb)) = (input.now.get(&l.a), input.now.get(&l.b)) else {
            continue;
        };
        if rows(ta, "neighbors").is_empty() && rows(tb, "neighbors").is_empty() {
            continue;
        }
        out.ran("x.link_not_seen");
        let sees = |t: &DeviceTables, other: &str| {
            rows(t, "neighbors")
                .iter()
                .any(|n| peer_named(input, get(n, "remote")).as_deref() == Some(other))
        };
        if !sees(ta, &l.b) && !sees(tb, &l.a) {
            out.add(
                "x.link_not_seen",
                &l.a,
                f(&[
                    ("port", l.a_port.clone()),
                    ("peer", l.b.clone()),
                    ("peer_port", l.b_port.clone()),
                ]),
                Vec::new(),
                &[whole(&l.a, "neighbors"), whole(&l.b, "neighbors")],
            );
        }
    }
    for (dev, t) in input.now {
        for n in rows(t, "neighbors") {
            let Some(peer) = peer_named(input, get(n, "remote")) else {
                continue;
            };
            out.ran("x.neighbor_not_drawn");
            let drawn = input
                .links
                .iter()
                .any(|l| (l.a == *dev && l.b == peer) || (l.b == *dev && l.a == peer));
            if !drawn && &peer != dev {
                // The peer's own rows that see this device back, where it has any.
                let mut reads = vec![row_of(dev, "neighbors", n)];
                reads.extend(sees_back(input, &peer, dev));
                out.add(
                    "x.neighbor_not_drawn",
                    dev,
                    f(&[
                        ("port", get(n, "local_port").into()),
                        ("peer", peer.clone()),
                        ("peer_port", get(n, "remote_port").into()),
                    ]),
                    Vec::new(),
                    &reads,
                );
            }
        }
    }
}

fn ospf(out: &mut Out<'_>, input: &Input<'_>) {
    let Some(before) = input.before else { return };
    for (dev, t) in before {
        let Some(now) = input.now.get(dev) else {
            continue;
        };
        for r in rows(t, "ospf") {
            if !get(r, "state").to_ascii_lowercase().starts_with("full") {
                continue;
            }
            out.ran("x.ospf_neighbor_lost");
            let id = get(r, "neighbor");
            let still = rows(now, "ospf").iter().any(|n| get(n, "neighbor") == id);
            if !still {
                out.add(
                    "x.ospf_neighbor_lost",
                    dev,
                    f(&[
                        ("neighbor", id.into()),
                        ("interface", get(r, "interface").into()),
                        ("address", get(r, "address").into()),
                    ]),
                    vec![format!(
                        "previous run: {id} FULL on {}",
                        get(r, "interface")
                    )],
                    &[earlier(dev, "ospf", r), whole(dev, "ospf")],
                );
            }
        }
    }
}

/// A VRF defined on three or more devices with explicit route targets: the
/// one whose targets differ from what most of the others use.
fn route_targets(out: &mut Out<'_>, input: &Input<'_>) {
    let mut by_vrf: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    let mut read: BTreeMap<String, Vec<Read<'_>>> = BTreeMap::new();
    for (dev, t) in input.now {
        for r in rows(t, "vrf_rt") {
            let (vrf, im, ex) = (get(r, "vrf"), get(r, "import"), get(r, "export"));
            if !vrf.is_empty() && (!im.is_empty() || !ex.is_empty()) {
                by_vrf.entry(vrf.to_string()).or_default().push((
                    dev.clone(),
                    im.to_string(),
                    ex.to_string(),
                ));
                read.entry(vrf.to_string())
                    .or_default()
                    .push(row_of(dev, "vrf_rt", r));
            }
        }
    }
    for (vrf, defs) in by_vrf {
        if defs.len() < 3 {
            continue;
        }
        out.ran("x.vrf_rt_differs");
        let mut counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for (_, im, ex) in &defs {
            *counts.entry((im.as_str(), ex.as_str())).or_default() += 1;
        }
        let Some((usual, n)) = counts
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(k, n)| (*k, *n))
        else {
            continue;
        };
        // Only a clear majority says which one is odd.
        if n * 2 <= defs.len() {
            continue;
        }
        for (dev, im, ex) in defs
            .iter()
            .filter(|(_, im, ex)| (im.as_str(), ex.as_str()) != usual)
        {
            out.add(
                "x.vrf_rt_differs",
                dev,
                f(&[
                    ("vrf", vrf.clone()),
                    ("rt_import", im.clone()),
                    ("rt_export", ex.clone()),
                    ("usual_import", usual.0.into()),
                    ("usual_export", usual.1.into()),
                    ("others", n.to_string()),
                ]),
                vec![
                    format!("{dev} vrf context {vrf}: route-target import {im}, export {ex}"),
                    format!("{n} other devices: import {}, export {}", usual.0, usual.1),
                ],
                &read[&vrf],
            );
        }
    }
}

/// An access list whose deny, with hits, matches exactly what a later
/// line permits: the permit never sees that traffic. Lines are compared as
/// the device expanded them (object groups as addresses), and only exactly
/// equal matches count, so nothing is guessed about overlaps.
fn acl_order(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        let entries = rows(t, "acl_entries");
        if entries.is_empty() {
            continue;
        }
        out.ran("x.acl_deny_before_permit");
        let num = |r: &BTreeMap<String, String>| get(r, "line").parse::<u32>().unwrap_or(0);
        for d in entries.iter().filter(|r| {
            get(r, "action") == "deny" && get(r, "hits").parse::<u64>().unwrap_or(0) > 0
        }) {
            let m = get(d, "match");
            if m.contains("object") || m.starts_with("ip any any") {
                continue;
            }
            if let Some(p) = entries.iter().find(|r| {
                get(r, "acl") == get(d, "acl")
                    && get(r, "action") == "permit"
                    && num(r) > num(d)
                    && get(r, "match") == m
            }) {
                out.add(
                    "x.acl_deny_before_permit",
                    dev,
                    f(&[
                        ("acl", get(d, "acl").into()),
                        ("deny_line", get(d, "line").into()),
                        ("permit_line", get(p, "line").into()),
                        ("match", m.into()),
                        ("hits", get(d, "hits").into()),
                    ]),
                    vec![
                        format!(
                            "{dev} access-list {} line {} deny {m} (hitcnt={})",
                            get(d, "acl"),
                            get(d, "line"),
                            get(d, "hits")
                        ),
                        format!(
                            "{dev} access-list {} line {} permit {m}",
                            get(p, "acl"),
                            get(p, "line")
                        ),
                    ],
                    &[row_of(dev, "acl_entries", d), row_of(dev, "acl_entries", p)],
                );
            }
        }
    }
}

/// `a.b.c.d/len` as its network and length.
fn ipv4_net(s: &str) -> Option<(u32, u32)> {
    let (ip, len) = s.trim().split_once('/')?;
    let ip: std::net::Ipv4Addr = ip.parse().ok()?;
    let len: u32 = len.parse().ok().filter(|l| *l <= 32)?;
    Some((u32::from(ip), len))
}

fn in_net(ip: u32, (net, len): (u32, u32)) -> bool {
    let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
    ip & mask == net & mask
}

/// A destination NAT rule whose original address is in none of its zone's
/// subnets: no packet arriving in that zone is addressed to it.
fn nat_rules(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        for r in rows(t, "nat_rules") {
            let (dst, zone, to_ip) = (
                get(r, "destination"),
                get(r, "to"),
                get(r, "translated_dst"),
            );
            let Ok(addr) = dst.trim().parse::<std::net::Ipv4Addr>() else {
                continue;
            };
            if to_ip.is_empty() || zone.is_empty() || zone == "any" {
                continue;
            }
            let in_zone: Vec<&TableRow> = rows(t, "interfaces")
                .iter()
                .filter(|i| get(i, "zone") == zone)
                .collect();
            let subnets: Vec<&str> = in_zone
                .iter()
                .flat_map(|i| get(i, "ip").split([' ', ',']))
                .filter(|s| s.contains('/'))
                .collect();
            let mut reads = vec![row_of(dev, "nat_rules", r)];
            reads.extend(in_zone.iter().map(|i| row_of(dev, "interfaces", i)));
            let nets: Vec<(u32, u32)> = subnets.iter().filter_map(|s| ipv4_net(s)).collect();
            if nets.is_empty() {
                continue;
            }
            out.ran("x.dnat_never_matches");
            // Traffic for the rule's port that arrives in its zone and leaves
            // by the same zone untranslated: the symptom, whatever the cause.
            let port = get(r, "port");
            if !port.is_empty() {
                let hairpin: Vec<&BTreeMap<String, String>> = rows(t, "fw_sessions")
                    .iter()
                    .filter(|s| {
                        get(s, "from") == zone
                            && get(s, "to") == zone
                            && get(s, "dport") == port
                            && get(s, "translated_dst") == get(s, "dst")
                    })
                    .collect();
                if !rows(t, "fw_sessions").is_empty() {
                    out.ran("x.service_not_translated");
                }
                if let Some(first) = hairpin.first() {
                    let mut seen = reads.clone();
                    seen.extend(
                        hairpin
                            .iter()
                            .take(3)
                            .map(|h| row_of(dev, "fw_sessions", h)),
                    );
                    out.add(
                        "x.service_not_translated",
                        dev,
                        f(&[
                            ("rule", get(r, "name").into()),
                            ("destination", dst.into()),
                            ("seen_dst", get(first, "dst").into()),
                            ("port", port.into()),
                            ("zone", zone.into()),
                            ("state", get(first, "state").into()),
                            ("count", hairpin.len().to_string()),
                            ("translated_dst", to_ip.into()),
                        ]),
                        hairpin
                            .iter()
                            .take(3)
                            .map(|s| {
                                format!(
                                    "{dev} session {}→{} to {}:{} {}",
                                    get(s, "from"),
                                    get(s, "to"),
                                    get(s, "dst"),
                                    get(s, "dport"),
                                    get(s, "state")
                                )
                            })
                            .collect(),
                        &seen,
                    );
                }
            }
            if !nets.iter().any(|n| in_net(u32::from(addr), *n)) {
                out.add(
                    "x.dnat_never_matches",
                    dev,
                    f(&[
                        ("rule", get(r, "name").into()),
                        ("destination", dst.into()),
                        ("zone", zone.into()),
                        ("subnets", subnets.join(", ")),
                        ("translated_dst", to_ip.into()),
                    ]),
                    vec![
                        format!(
                            "{dev} NAT rule {}: destination {dst} → {to_ip}, zone {zone}",
                            get(r, "name")
                        ),
                        format!("zone {zone} subnets: {}", subnets.join(", ")),
                    ],
                    &reads,
                );
            }
        }
    }
}

/// A site-to-site peer the configuration names (a tunnel group named by
/// the peer's address) with no IKE security association up: the tunnel is
/// down, whatever the reason. Judged only where the device answered both
/// the tunnel groups and its security associations.
fn vpn_peers(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        if !t.contains_key("vpn_peers") || !t.contains_key("vpn_sas") {
            continue;
        }
        let peers: BTreeSet<&str> = rows(t, "vpn_peers")
            .iter()
            .map(|r| get(r, "peer"))
            .filter(|p| p.parse::<std::net::Ipv4Addr>().is_ok())
            .collect();
        if peers.is_empty() {
            continue;
        }
        out.ran("x.vpn_peer_no_sa");
        let sas = rows(t, "vpn_sas");
        let ready = |s: &str| {
            matches!(
                s.to_ascii_uppercase().as_str(),
                "READY" | "MM_ACTIVE" | "AM_ACTIVE" | "UP-ACTIVE" | "ACTIVE"
            )
        };
        for peer in peers {
            let with: Vec<&BTreeMap<String, String>> =
                sas.iter().filter(|s| get(s, "remote") == peer).collect();
            if with.iter().any(|s| ready(get(s, "state"))) {
                continue;
            }
            let state = with
                .first()
                .map(|s| get(s, "state").to_string())
                .unwrap_or_default();
            let seen = if state.is_empty() {
                " (none at all)".to_string()
            } else {
                format!(" (one is stuck in {state})")
            };
            out.add(
                "x.vpn_peer_no_sa",
                dev,
                f(&[
                    ("peer", peer.to_string()),
                    ("state", state.clone()),
                    ("seen", seen),
                ]),
                vec![
                    format!("{dev}: tunnel-group {peer} type ipsec-l2l"),
                    format!(
                        "{dev}: IKE SAs up: {}",
                        sas.iter()
                            .filter(|s| ready(get(s, "state")))
                            .map(|s| get(s, "remote"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ],
                &[whole(dev, "vpn_peers"), whole(dev, "vpn_sas")],
            );
        }
    }
}

/// An interface with an address that has no link. A firewall lists its
/// address and its state on separate rows (PAN-OS's logical and hardware
/// sections) or on one (an ASA's brief), so the rows of one port are read
/// together; a port that is shut, or has no address, is not judged.
fn addressed_ports(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        // Port → its name, address, state and zone, and the rows they came from.
        type Port<'t> = (String, String, String, String, Vec<&'t TableRow>);
        let mut ports: BTreeMap<String, Port<'_>> = BTreeMap::new();
        for r in rows(t, "interfaces") {
            let e = ports.entry(canon_port(get(r, "port"))).or_insert_with(|| {
                (
                    get(r, "port").to_string(),
                    String::new(),
                    String::new(),
                    String::new(),
                    Vec::new(),
                )
            });
            e.4.push(r);
            let ip = get(r, "ip");
            if e.1.is_empty()
                && ip
                    .split('/')
                    .next()
                    .is_some_and(|a| a.parse::<std::net::Ipv4Addr>().is_ok())
            {
                e.1 = ip.to_string();
            }
            if e.2.is_empty() && !get(r, "status").is_empty() {
                e.2 = get(r, "status").to_ascii_lowercase();
            }
            if e.3.is_empty() && !get(r, "zone").is_empty() {
                e.3 = get(r, "zone").to_string();
            }
        }
        for (port, ip, status, zone, read) in ports.values() {
            if ip.is_empty() || status.is_empty() {
                continue;
            }
            out.ran("x.addressed_port_down");
            // `down`, or PAN-OS's `down(autoneg)`; not `admin-down`.
            if status.starts_with("down") {
                let reads: Vec<Read<'_>> =
                    read.iter().map(|r| row_of(dev, "interfaces", r)).collect();
                out.add(
                    "x.addressed_port_down",
                    dev,
                    f(&[
                        ("port", port.clone()),
                        ("ip", ip.clone()),
                        ("status", status.clone()),
                        ("zone", zone.clone()),
                    ]),
                    Vec::new(),
                    &reads,
                );
            }
        }
    }
}

/// A neighbour's platform that is a Cisco access point.
fn is_access_point(platform: &str) -> bool {
    let p = platform.to_ascii_uppercase();
    p.contains("AIR-") || (p.contains("C91") && p.contains("AX")) || p.contains("CW91")
}

/// An access point a switch sees over CDP that no controller in the run
/// has registered: it is powered and on the network, but serves no one.
/// Judged only where a controller answered its access point list.
fn access_points(out: &mut Out<'_>, input: &Input<'_>) {
    let controllers: Vec<(&String, &DeviceTables)> = input
        .now
        .iter()
        .filter(|(_, t)| !rows(t, "aps").is_empty())
        .collect();
    let Some((controller, _)) = controllers.first() else {
        return;
    };
    let registered = |ap: &str| {
        controllers.iter().find_map(|(c, t)| {
            rows(t, "aps")
                .iter()
                .find(|r| get(r, "name").eq_ignore_ascii_case(ap))
                .map(|r| (*c, r))
        })
    };
    for (dev, t) in input.now {
        for n in rows(t, "neighbors")
            .iter()
            .filter(|n| is_access_point(get(n, "platform")))
        {
            out.ran("x.ap_not_joined");
            let ap = get(n, "remote")
                .split(['.', '('])
                .next()
                .unwrap_or_default();
            let mut reads = vec![row_of(dev, "neighbors", n)];
            let state = match registered(ap) {
                Some((_, r)) if get(r, "state").eq_ignore_ascii_case("registered") => continue,
                Some((c, r)) => {
                    reads.push(row_of(c, "aps", r));
                    format!("in state {}", get(r, "state"))
                }
                None => {
                    // Every controller's list was read, and none has it.
                    reads.extend(controllers.iter().map(|(c, _)| whole(c, "aps")));
                    "not registered".to_string()
                }
            };
            out.add(
                "x.ap_not_joined",
                controller,
                f(&[
                    ("ap", ap.to_string()),
                    ("switch", dev.clone()),
                    ("port", get(n, "local_port").into()),
                    ("platform", get(n, "platform").into()),
                    ("state", state),
                ]),
                vec![format!(
                    "{dev} {}: CDP neighbour {ap} ({})",
                    get(n, "local_port"),
                    get(n, "platform")
                )],
                &reads,
            );
        }
    }
}

fn helpers(out: &mut Out<'_>, input: &Input<'_>) {
    for (dev, t) in input.now {
        let helped: BTreeMap<String, String> = rows(t, "helpers")
            .iter()
            .filter(|r| !get(r, "helper").is_empty())
            .map(|r| {
                (
                    canon_port(get(r, "interface")),
                    get(r, "helper").to_string(),
                )
            })
            .collect();
        if helped.is_empty() {
            continue;
        }
        out.ran("x.dhcp_helper_missing");
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for h in helped.values() {
            *counts
                .entry(h.split(',').next().unwrap_or(h).trim())
                .or_default() += 1;
        }
        let common = counts
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(h, _)| h.to_string())
            .unwrap_or_default();
        for r in rows(t, "ip_interfaces") {
            let name = canon_port(get(r, "interface"));
            let Some(vlan) = name.strip_prefix("vlan") else {
                continue;
            };
            if get(r, "ip").is_empty()
                || get(r, "ip").eq_ignore_ascii_case("unassigned")
                || helped.contains_key(&name)
                || !up(get(r, "status"))
            {
                continue;
            }
            // Only a VLAN with access ports up in it has clients asking.
            let clients: Vec<&TableRow> = rows(t, "interfaces")
                .iter()
                .filter(|i| get(i, "vlan") == vlan && up(get(i, "status")))
                .collect();
            if clients.is_empty() {
                continue;
            }
            let mut reads = vec![row_of(dev, "ip_interfaces", r), whole(dev, "helpers")];
            reads.extend(clients.iter().map(|i| row_of(dev, "interfaces", i)));
            out.add(
                "x.dhcp_helper_missing",
                dev,
                f(&[
                    ("interface", get(r, "interface").into()),
                    ("vlan", vlan.into()),
                    ("helper", common.clone()),
                    ("clients", clients.len().to_string()),
                ]),
                vec![format!("other SVIs on {dev} relay to {common}")],
                &reads,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_in_every_spelling_are_one() {
        assert_eq!(canon_port("GigabitEthernet1/0/1"), canon_port("Gi1/0/1"));
        assert_eq!(canon_port("Ethernet1/49"), canon_port("Eth1/49"));
        assert_eq!(canon_port("TenGigabitEthernet1/1/1"), "te1/1/1");
        assert_eq!(canon_port("Port-channel10"), canon_port("Po10"));
        assert_eq!(canon_port("Vlan10"), "vlan10");
        assert_ne!(canon_port("Gi1/0/1"), canon_port("Gi1/0/10"));
    }

    fn row(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn found(now: &BTreeMap<String, DeviceTables>, links: &[TopoLink], id: &str) -> Vec<Finding> {
        let lib = crate::Library::embedded();
        let roles = BTreeMap::new();
        let sources = BTreeMap::new();
        run(
            &lib.analyses,
            &Input {
                now,
                before: None,
                links,
                roles: &roles,
                sources: &sources,
                before_sources: None,
            },
        )
        .0
        .into_iter()
        .filter(|f| f.check == id)
        .collect()
    }

    fn tables(t: &[(&str, Vec<BTreeMap<String, String>>)]) -> DeviceTables {
        t.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    #[test]
    fn crc_errors_at_both_ends_of_a_link_are_the_cable() {
        let link = [TopoLink {
            a: "SW1".into(),
            a_port: "Gi1/0/2".into(),
            b: "SW2".into(),
            b_port: "ge-0/0/47".into(),
        }];
        let now = |a: &str, b: &str| -> BTreeMap<String, DeviceTables> {
            [
                (
                    "SW1".to_string(),
                    tables(&[(
                        "counters",
                        vec![row(&[("port", "GigabitEthernet1/0/2"), ("crc", a)])],
                    )]),
                ),
                (
                    "SW2".to_string(),
                    tables(&[("counters", vec![row(&[("port", "ge-0/0/47"), ("crc", b)])])]),
                ),
            ]
            .into()
        };
        let both = found(&now("120", "4310"), &link, "x.link_errors_both_ends");
        assert_eq!(both.len(), 1, "{both:?}");
        assert_eq!(
            (
                both[0].device.as_str(),
                both[0].fields["peer"].as_str(),
                both[0].fields["crc"].as_str()
            ),
            ("SW2", "SW1", "4310")
        );
        assert!(
            found(&now("0", "4310"), &link, "x.link_errors_both_ends").is_empty(),
            "one end only is that port, not the cable"
        );
    }

    #[test]
    fn a_site_to_site_peer_without_an_ike_sa_is_down() {
        let fw = |sas: Vec<BTreeMap<String, String>>| -> BTreeMap<String, DeviceTables> {
            [(
                "FW1".to_string(),
                tables(&[
                    (
                        "vpn_peers",
                        vec![
                            row(&[("peer", "192.0.2.20")]),
                            row(&[("peer", "DefaultL2LGroup")]),
                        ],
                    ),
                    ("vpn_sas", sas),
                ]),
            )]
            .into()
        };
        assert!(found(
            &fw(vec![row(&[("remote", "192.0.2.20"), ("state", "READY")])]),
            &[],
            "x.vpn_peer_no_sa"
        )
        .is_empty());
        let down = found(&fw(Vec::new()), &[], "x.vpn_peer_no_sa");
        assert_eq!(
            down.len(),
            1,
            "only the peer named by its address: {down:?}"
        );
        assert_eq!(down[0].fields["peer"], "192.0.2.20");
        let stuck = found(
            &fw(vec![row(&[
                ("remote", "192.0.2.20"),
                ("state", "MM_WAIT_MSG2"),
            ])]),
            &[],
            "x.vpn_peer_no_sa",
        );
        assert!(stuck[0].says.contains("MM_WAIT_MSG2"), "{stuck:?}");
        // Without the security associations answered, nothing is judged.
        let unasked: BTreeMap<String, DeviceTables> = [(
            "FW1".to_string(),
            tables(&[("vpn_peers", vec![row(&[("peer", "192.0.2.20")])])]),
        )]
        .into();
        assert!(found(&unasked, &[], "x.vpn_peer_no_sa").is_empty());
    }

    #[test]
    fn an_access_point_a_switch_sees_but_the_controller_lacks_is_not_joined() {
        let now = |state: Option<&str>| -> BTreeMap<String, DeviceTables> {
            let mut aps = vec![row(&[("name", "AP-1"), ("state", "Registered")])];
            if let Some(s) = state {
                aps.push(row(&[("name", "AP-2"), ("state", s)]));
            }
            [
                ("WLC1".to_string(), tables(&[("aps", aps)])),
                (
                    "SW1".to_string(),
                    tables(&[(
                        "neighbors",
                        vec![
                            row(&[
                                ("remote", "AP-1"),
                                ("local_port", "Gi1/0/1"),
                                ("platform", "cisco C9120AXI-B"),
                            ]),
                            row(&[
                                ("remote", "AP-2.example.test"),
                                ("local_port", "Gi1/0/2"),
                                ("platform", "cisco C9120AXI-E"),
                            ]),
                            row(&[
                                ("remote", "SW2"),
                                ("local_port", "Gi1/0/48"),
                                ("platform", "cisco C9300-48P"),
                            ]),
                        ],
                    )]),
                ),
            ]
            .into()
        };
        let missing = found(&now(None), &[], "x.ap_not_joined");
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert_eq!(
            (
                missing[0].device.as_str(),
                missing[0].fields["ap"].as_str(),
                missing[0].fields["switch"].as_str()
            ),
            ("WLC1", "AP-2", "SW1")
        );
        assert!(found(&now(Some("Registered")), &[], "x.ap_not_joined").is_empty());
        assert!(found(&now(Some("Downloading")), &[], "x.ap_not_joined")[0]
            .says
            .contains("Downloading"));
    }

    #[test]
    fn an_interface_with_an_address_and_no_link_is_down() {
        // PAN-OS: the state on the hardware row, the address on the logical one.
        let pa: BTreeMap<String, DeviceTables> = [(
            "FW1".to_string(),
            tables(&[(
                "interfaces",
                vec![
                    row(&[("port", "ethernet1/1"), ("status", "up")]),
                    row(&[("port", "ethernet1/3"), ("status", "down(autoneg)")]),
                    row(&[("port", "ethernet1/4"), ("status", "down(autoneg)")]),
                    row(&[
                        ("port", "ethernet1/1"),
                        ("zone", "untrust"),
                        ("ip", "203.0.113.10/29"),
                    ]),
                    row(&[
                        ("port", "ethernet1/3"),
                        ("zone", "dmz"),
                        ("ip", "172.20.60.1/24"),
                    ]),
                ],
            )]),
        )]
        .into();
        let down = found(&pa, &[], "x.addressed_port_down");
        assert_eq!(
            down.len(),
            1,
            "a port without an address is not judged: {down:?}"
        );
        assert_eq!(
            (
                down[0].fields["port"].as_str(),
                down[0].fields["zone"].as_str()
            ),
            ("ethernet1/3", "dmz")
        );
        // An ASA's brief: one row each; a shut port is not a fault.
        let asa: BTreeMap<String, DeviceTables> = [(
            "FW1".to_string(),
            tables(&[(
                "interfaces",
                vec![
                    row(&[
                        ("port", "GigabitEthernet1/3"),
                        ("status", "admin-down"),
                        ("ip", "172.20.50.1"),
                    ]),
                    row(&[
                        ("port", "GigabitEthernet1/4"),
                        ("status", "down"),
                        ("ip", "unassigned"),
                    ]),
                ],
            )]),
        )]
        .into();
        assert!(found(&asa, &[], "x.addressed_port_down").is_empty());
    }

    fn source(command: &str, asked_ms: i64, rows: std::ops::Range<usize>) -> crate::model::Source {
        crate::model::Source {
            command: command.into(),
            asked_ms,
            rows,
        }
    }

    fn sourced(t: &[(&str, Vec<crate::model::Source>)]) -> Sources {
        t.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    /// (device, table, command, time, run) of each cite.
    fn cited(f: &Finding) -> Vec<(&str, &str, &str, i64, &str)> {
        f.cites
            .iter()
            .map(|c| {
                (
                    c.device.as_str(),
                    c.table.as_str(),
                    c.command.as_str(),
                    c.at_ms,
                    c.run.as_str(),
                )
            })
            .collect()
    }

    /// A finding read across devices cites each device's answer: the
    /// command that filled the very row it compared, and every command that
    /// filled a table it read whole, each with when it was answered; the
    /// device it is on first.
    #[test]
    fn a_comparison_across_devices_cites_each_device_s_command_and_time() {
        let link = [TopoLink {
            a: "SW1".into(),
            a_port: "Gi1/0/2".into(),
            b: "SW2".into(),
            b_port: "Gi1/0/1".into(),
        }];
        let vlans = || {
            vec![
                row(&[("vlan", "10"), ("status", "active")]),
                row(&[("vlan", "30"), ("status", "active")]),
            ]
        };
        let now: BTreeMap<String, DeviceTables> = [
            (
                "SW1".to_string(),
                tables(&[
                    (
                        "switchport",
                        vec![
                            row(&[("port", "Gi1/0/1"), ("mode", "access")]),
                            row(&[
                                ("port", "GigabitEthernet1/0/2"),
                                ("mode", "trunk"),
                                ("allowed", "10"),
                            ]),
                        ],
                    ),
                    ("vlans", vlans()),
                ]),
            ),
            (
                "SW2".to_string(),
                tables(&[
                    (
                        "switchport",
                        vec![row(&[
                            ("port", "Gi1/0/1"),
                            ("mode", "trunk"),
                            ("allowed", "10,30"),
                        ])],
                    ),
                    ("vlans", vlans()),
                ]),
            ),
        ]
        .into();
        let sources: BTreeMap<String, Sources> = [
            (
                "SW1".to_string(),
                sourced(&[
                    (
                        "switchport",
                        vec![
                            source("show interfaces Gi1/0/1 switchport", 1_000, 0..1),
                            source("show interfaces Gi1/0/2 switchport", 2_000, 1..2),
                        ],
                    ),
                    ("vlans", vec![source("show vlan brief", 3_000, 0..2)]),
                ]),
            ),
            (
                "SW2".to_string(),
                sourced(&[
                    (
                        "switchport",
                        vec![source("show interfaces switchport", 4_000, 0..1)],
                    ),
                    ("vlans", vec![source("show vlan brief", 5_000, 0..2)]),
                ]),
            ),
        ]
        .into();
        let lib = crate::Library::embedded();
        let roles = BTreeMap::new();
        let input = Input {
            now: &now,
            before: None,
            links: &link,
            roles: &roles,
            sources: &sources,
            before_sources: None,
        };
        let (found, _) = run(&lib.analyses, &input);
        let f = found
            .iter()
            .find(|f| f.check == "x.trunk_vlan_mismatch")
            .unwrap_or_else(|| panic!("{found:?}"));
        assert_eq!(
            (f.device.as_str(), f.fields["peer"].as_str()),
            ("SW1", "SW2")
        );
        assert_eq!(
            cited(f),
            [
                (
                    "SW1",
                    "switchport",
                    "show interfaces Gi1/0/2 switchport",
                    2_000,
                    ""
                ),
                ("SW1", "vlans", "show vlan brief", 3_000, ""),
                ("SW2", "switchport", "show interfaces switchport", 4_000, ""),
                ("SW2", "vlans", "show vlan brief", 5_000, ""),
            ]
        );
        // Read from more than one answer, it names no single command.
        assert!(f.command.is_empty() && f.asked_ms == 0);
        // Without the answers, nothing is cited and nothing else changes.
        let bare = BTreeMap::new();
        let (plain, _) = run(
            &lib.analyses,
            &Input {
                sources: &bare,
                ..input
            },
        );
        let p = plain
            .iter()
            .find(|p| p.check == "x.trunk_vlan_mismatch")
            .unwrap();
        assert!(p.cites.is_empty());
        assert_eq!(
            (p.id.as_str(), p.says.as_str()),
            (f.id.as_str(), f.says.as_str())
        );
    }

    /// A comparison read from one answer names it as a finding read on one
    /// device does.
    #[test]
    fn a_comparison_on_one_answer_names_its_command() {
        let now: BTreeMap<String, DeviceTables> = [(
            "FW1".to_string(),
            tables(&[(
                "acl_entries",
                vec![
                    row(&[
                        ("acl", "OUTSIDE"),
                        ("line", "1"),
                        ("action", "deny"),
                        ("match", "tcp host 192.0.2.5 host 198.51.100.7 eq 443"),
                        ("hits", "12"),
                    ]),
                    row(&[
                        ("acl", "OUTSIDE"),
                        ("line", "2"),
                        ("action", "permit"),
                        ("match", "tcp host 192.0.2.5 host 198.51.100.7 eq 443"),
                        ("hits", "0"),
                    ]),
                ],
            )]),
        )]
        .into();
        let sources: BTreeMap<String, Sources> = [(
            "FW1".to_string(),
            sourced(&[("acl_entries", vec![source("show access-list", 7_000, 0..2)])]),
        )]
        .into();
        let lib = crate::Library::embedded();
        let roles = BTreeMap::new();
        let (found, _) = run(
            &lib.analyses,
            &Input {
                now: &now,
                before: None,
                links: &[],
                roles: &roles,
                sources: &sources,
                before_sources: None,
            },
        );
        let f = found
            .iter()
            .find(|f| f.check == "x.acl_deny_before_permit")
            .unwrap_or_else(|| panic!("{found:?}"));
        assert_eq!(
            cited(f),
            [("FW1", "acl_entries", "show access-list", 7_000, "")]
        );
        assert_eq!(
            (f.command.as_str(), f.asked_ms),
            ("show access-list", 7_000)
        );
    }

    /// What a comparison with the previous run read there is cited as that
    /// run's answer, beside this run's.
    #[test]
    fn a_comparison_with_the_previous_run_cites_both_runs() {
        let before: BTreeMap<String, DeviceTables> = [(
            "R1".to_string(),
            tables(&[(
                "ospf",
                vec![row(&[
                    ("neighbor", "192.0.2.2"),
                    ("state", "FULL/DR"),
                    ("interface", "Gi0/1"),
                ])],
            )]),
        )]
        .into();
        let now: BTreeMap<String, DeviceTables> =
            [("R1".to_string(), tables(&[("ospf", Vec::new())]))].into();
        let earlier: BTreeMap<String, Sources> = [(
            "R1".to_string(),
            sourced(&[("ospf", vec![source("show ip ospf neighbor", 1_000, 0..1)])]),
        )]
        .into();
        let sources: BTreeMap<String, Sources> = [(
            "R1".to_string(),
            sourced(&[("ospf", vec![source("show ip ospf neighbor", 9_000, 0..0)])]),
        )]
        .into();
        let lib = crate::Library::embedded();
        let roles = BTreeMap::new();
        let (found, _) = run(
            &lib.analyses,
            &Input {
                now: &now,
                before: Some(&before),
                links: &[],
                roles: &roles,
                sources: &sources,
                before_sources: Some(("d-previous", &earlier)),
            },
        );
        let f = found
            .iter()
            .find(|f| f.check == "x.ospf_neighbor_lost")
            .unwrap_or_else(|| panic!("{found:?}"));
        assert_eq!(
            cited(f),
            [
                ("R1", "ospf", "show ip ospf neighbor", 1_000, "d-previous"),
                ("R1", "ospf", "show ip ospf neighbor", 9_000, "")
            ]
        );
        assert!(
            f.command.is_empty(),
            "two answers, one of them the previous run's"
        );
    }

    #[test]
    fn vlan_lists() {
        assert_eq!(vlan_set("1-3,10"), [1, 2, 3, 10].into());
        assert_eq!(vlan_set("ALL").len(), 4094);
        assert!(vlan_set("none").is_empty());
        assert_eq!(vlan_set("10,20 30"), [10, 20, 30].into());
    }
}

#[cfg(test)]
mod startup_header_tests {
    use super::config_diff;

    #[test]
    fn the_startup_configuration_s_size_line_is_not_configuration() {
        // IOS prints how much of NVRAM the saved configuration uses above it;
        // the running configuration has no such line. Invented values.
        let running = "Building configuration...\n\nCurrent configuration : 5738 bytes\n!\nhostname SW-1\n!\nend\n";
        let startup = "Using 5738 out of 2097152 bytes, uncompressed size = 12001 bytes\n!\nhostname SW-1\n!\nend\n";
        assert!(
            config_diff(startup, running, &[]).is_empty(),
            "{:?}",
            config_diff(startup, running, &[])
        );
        let plain = "Using 5738 out of 2097152 bytes\n!\nhostname SW-1\nend\n";
        assert!(config_diff(plain, running, &[]).is_empty());
    }
}
