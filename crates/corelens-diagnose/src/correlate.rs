//! Findings into likely root causes.
//!
//! A cause is anchored on one finding and explains others that share a
//! device, a port or a VLAN with it — an HSRP pair both active because the
//! VLAN between them is not on the trunk is one problem, not two. Each
//! explained finding raises the confidence; a finding that points
//! elsewhere lowers it; a check that passed and rules something out is
//! said. The rules are data (`resources/diagnose/causes.yaml`); a symptom
//! the engineer gave raises the causes in the layers it is about.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::analyses::canon_port;
use crate::model::{Cause, Finding};
use crate::playbook::Layer;
use crate::rules::say;

/// `field in the other finding` → `field in the anchor`; `device` is the
/// finding's device.
pub type Join = BTreeMap<String, String>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Explains {
    pub check: String,
    #[serde(default)]
    pub join: Join,
    /// The other finding is on the port at the far end of the link on the
    /// anchor's port; both name their port `port`.
    #[serde(default)]
    pub across_link: bool,
    /// One of the two findings is an open ring, and these fields of the
    /// other name ports: one of them is where the ring's frames come in,
    /// on the ring itself or on the way to it.
    #[serde(default)]
    pub round_ring: Vec<String>,
}

/// How a finding names the other end of what it is about, where each end
/// reports the same fault.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BothEnds {
    /// The field with this end's port: the other end is the port its link
    /// goes to.
    #[serde(default)]
    pub port: Option<String>,
    /// The field with the far end's address: the other end is the device
    /// that holds it, whose own finding names an address of this one.
    #[serde(default)]
    pub address: Option<String>,
    /// Fields the two must have alike: ports disabled for different
    /// reasons are two faults.
    #[serde(default)]
    pub alike: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contradicts {
    pub check: String,
    #[serde(default)]
    pub join: Join,
    pub lowers: f64,
    pub says: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesOut {
    /// A check that ran on the anchor's device and found nothing.
    pub passed: String,
    pub says: String,
}

/// A finding every device has is the network's design rather than a fault:
/// a data-centre fabric's switches have no default route.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Everywhere {
    /// On at least this many devices, and passed on none.
    pub at_least: usize,
    pub lowers: f64,
    pub says: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CauseSpec {
    pub id: String,
    pub anchor: String,
    pub title: String,
    pub confidence: f64,
    pub why: String,
    #[serde(default)]
    pub explains: Vec<Explains>,
    #[serde(default)]
    pub contradicted_by: Vec<Contradicts>,
    #[serde(default)]
    pub rules_out: Vec<RulesOut>,
    #[serde(default)]
    pub everywhere: Option<Everywhere>,
    /// The fix; the anchor's own when not given. `none` for a cause that
    /// has no fix a command can make.
    #[serde(default)]
    pub fix: Option<String>,
    /// The anchor is about something the two members of an HA pair hold
    /// together (whether they are in sync, a tunnel the pair terminates),
    /// so each member reports it: the same finding on the other member is
    /// this cause seen twice, not a second cause.
    #[serde(default)]
    pub pair: bool,
    /// The check can say one thing several times (a finding for each kind
    /// of log line): its findings alike in these fields are this cause.
    #[serde(default)]
    pub once: Vec<String>,
    /// Each switch of a spanning tree reports it: the same finding for the
    /// VLAN on another switch that names the same root is this cause.
    #[serde(default)]
    pub same_tree: bool,
    /// Each end of a link, or of a session, reports it: the same finding
    /// at the other end is this cause seen from there.
    #[serde(default)]
    pub both_ends: Option<BothEnds>,
    /// What could be lost rather than what is broken
    /// ([`Cause::risk`]).
    #[serde(default)]
    pub risk: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Symptom {
    pub words: Vec<String>,
    pub layers: Vec<Layer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Causes {
    pub format: u32,
    pub version: u32,
    pub causes: Vec<CauseSpec>,
    #[serde(default)]
    pub symptoms: Vec<Symptom>,
}

fn value(f: &Finding, field: &str) -> String {
    let v = if field == "device" {
        f.device.clone()
    } else {
        f.fields.get(field).cloned().unwrap_or_default()
    };
    let l = v.to_ascii_lowercase();
    if field.contains("port") || field == "interface" {
        canon_port(&l)
    } else {
        l
    }
}

fn joined(join: &Join, other: &Finding, anchor: &Finding) -> bool {
    join.iter().all(|(theirs, ours)| {
        let a = value(anchor, ours);
        !a.is_empty() && value(other, theirs) == a
    })
}

/// The layers a symptom is about.
pub fn symptom_layers(causes: &Causes, symptom: Option<&str>) -> BTreeSet<Layer> {
    let Some(s) = symptom.map(str::to_lowercase) else {
        return BTreeSet::new();
    };
    causes
        .symptoms
        .iter()
        .filter(|x| x.words.iter().any(|w| s.contains(&w.to_lowercase())))
        .flat_map(|x| x.layers.iter().copied())
        .collect()
}

/// What tells one finding of a check on a device from another: its id
/// without the check and the device.
fn key_of(f: &Finding) -> &str {
    f.id.strip_prefix(&f.check)
        .and_then(|rest| rest.strip_prefix('|'))
        .and_then(|rest| rest.strip_prefix(&f.device.to_lowercase()))
        .unwrap_or(&f.id)
}

/// Device name → the other members of its HA pair that were reached.
pub type Pairs = BTreeMap<String, BTreeSet<String>>;

/// A port of a device: its name in lower case, the port as
/// [`crate::analyses::cable_end`] writes it.
pub type Port = (String, String);

/// What the run knows of how the devices it reached are joined.
#[derive(Debug, Clone, Default)]
pub struct Known {
    pub pairs: Pairs,
    /// Port → the port at the other end of its link. Only where each of
    /// the two has the other as its one far end.
    pub links: BTreeMap<Port, Port>,
    /// Address → the device reached that holds it, by its name; the two
    /// members of an HA pair hold theirs together.
    pub holders: BTreeMap<String, BTreeSet<String>>,
    /// (Check, device) → how many rows the check read there: of a device's
    /// sessions, whether every one is down or some of them.
    pub read: BTreeMap<(String, String), usize>,
    /// The finding of an open ring, by its id → every port its frames come
    /// in on.
    pub rings: BTreeMap<String, BTreeSet<Port>>,
    /// (Device, VLAN) → the spanning-tree root the device names for it.
    pub roots: BTreeMap<(String, String), String>,
}

impl Known {
    /// The links as each end's one far end. A port given two far ends (a
    /// drawing and a neighbour table that disagree, a hub) has none that
    /// is known.
    pub fn links_of(ends: impl IntoIterator<Item = (Port, Port)>) -> BTreeMap<Port, Port> {
        let mut seen: BTreeMap<Port, BTreeSet<Port>> = BTreeMap::new();
        for (a, b) in ends {
            seen.entry(a.clone()).or_default().insert(b.clone());
            seen.entry(b).or_default().insert(a);
        }
        let only = |p: &Port| {
            seen.get(p)
                .filter(|far| far.len() == 1)
                .and_then(|far| far.first())
        };
        seen.keys()
            .filter_map(|p| {
                let far = only(p)?;
                (only(far) == Some(p)).then(|| (p.clone(), far.clone()))
            })
            .collect()
    }

    /// Whether `b`'s port is the other end of the link on `a`'s, each
    /// named by the field given.
    fn across(&self, a: &Finding, a_field: &str, b: &Finding, b_field: &str) -> bool {
        let end = |f: &Finding, field: &str| {
            f.fields
                .get(field)
                .filter(|p| !p.trim().is_empty())
                .map(|p| crate::analyses::cable_end(&f.device, p))
        };
        match (end(a, a_field), end(b, b_field)) {
            (Some(a), Some(b)) => self.links.get(&a) == Some(&b),
            _ => false,
        }
    }

    /// Whether one of two findings is an open ring and the other's port,
    /// by one of the fields given, is one its frames come in on.
    fn round_ring(&self, a: &Finding, b: &Finding, fields: &[String]) -> bool {
        let (ports, f) = match (self.rings.get(&a.id), self.rings.get(&b.id)) {
            (Some(ports), _) => (ports, b),
            (_, Some(ports)) => (ports, a),
            _ => return false,
        };
        fields
            .iter()
            .filter_map(|k| f.fields.get(k))
            .any(|p| ports.contains(&crate::analyses::cable_end(&f.device, p)))
    }

    fn holds(&self, device: &str, address: Option<&String>) -> bool {
        address
            .and_then(|a| self.holders.get(a.trim()))
            .is_some_and(|on| on.iter().any(|d| d.eq_ignore_ascii_case(device)))
    }

    /// Whether two devices are the members of one HA pair.
    pub fn paired(&self, a: &str, b: &str) -> bool {
        self.pairs.get(a).is_some_and(|p| p.contains(b))
    }

    /// How much of what the check of `f` reads on its device is found
    /// wrong: all of it before part of it, then the more findings.
    fn hit(&self, f: &Finding, findings: &[Finding]) -> (bool, usize) {
        let found = findings
            .iter()
            .filter(|x| x.check == f.check && x.device == f.device)
            .count();
        let read = self.read.get(&(f.check.clone(), f.device.clone()));
        (read.is_some_and(|n| found >= *n), found)
    }

    fn same_root(&self, a: &Finding, b: &Finding) -> bool {
        let root = |f: &Finding| {
            self.roots
                .get(&(f.device.to_lowercase(), value(f, "vlan")))
                .filter(|r| !r.is_empty())
        };
        value(a, "vlan") == value(b, "vlan") && root(a).is_some() && root(a) == root(b)
    }

    /// The finding of the same check at the other end of what `f` is
    /// about: of its link, or of its session. None where the two are not
    /// known to be that one link or session, or where more than one could
    /// be the other end. The two members of an HA pair that a session ends
    /// on are one end, and each member's finding of it is given.
    fn other_end<'f>(
        &self,
        spec: &BothEnds,
        f: &Finding,
        findings: &'f [Finding],
    ) -> Vec<&'f Finding> {
        let same = |x: &&Finding| {
            x.check == f.check
                && !x.device.eq_ignore_ascii_case(&f.device)
                && spec.alike.iter().all(|k| value(x, k) == value(f, k))
        };
        if let Some(port) = &spec.port {
            return findings
                .iter()
                .filter(same)
                .find(|x| self.across(f, port, x, port))
                .into_iter()
                .collect();
        }
        let Some(field) = spec.address.as_ref() else {
            return Vec::new();
        };
        let session = |a: &Finding, b: &Finding| {
            self.holds(&b.device, a.fields.get(field)) && self.holds(&a.device, b.fields.get(field))
        };
        let far: Vec<&Finding> = findings
            .iter()
            .filter(same)
            .filter(|x| session(f, x))
            .collect();
        let Some((one, more)) = far.split_first() else {
            return Vec::new();
        };
        let one_end = more
            .iter()
            .all(|x| self.paired(&one.device, &x.device) && key_of(x) == key_of(one));
        // Two sessions between the same two devices: which end goes with
        // which is not known.
        let mine = findings
            .iter()
            .filter(|x| x.check == f.check && x.device == f.device && session(x, one))
            .count();
        if one_end && mine == 1 {
            far
        } else {
            Vec::new()
        }
    }
}

/// A cause with the fix id it takes, for the plan.
pub struct Ranked {
    pub cause: Cause,
    pub fix: Option<String>,
    pub anchor: Finding,
    /// The same finding at the other end, with the fix it takes there: a
    /// fault each end holds a part of is mended at each.
    pub far_ends: Vec<(Finding, Option<String>)>,
}

/// The causes these findings point to, most likely first.
/// `favoured`: the causes the complaint's symptom playbook considers first.
/// `known`: how the devices are joined, which says when two findings are
/// one fault seen from two places.
pub fn correlate(
    spec: &Causes,
    findings: &[Finding],
    passed: &BTreeMap<String, BTreeSet<String>>,
    symptom: Option<&str>,
    favoured: &BTreeSet<String>,
    known: &Known,
) -> Vec<Ranked> {
    let boost = symptom_layers(spec, symptom);
    let mut out: Vec<Ranked> = Vec::new();
    let mut explained: BTreeSet<String> = BTreeSet::new();
    for c in &spec.causes {
        let fix_for = |f: &Finding| match c.fix.as_deref() {
            Some("none") => None,
            Some(fix) => Some(fix.to_string()),
            None => f.fix.clone(),
        };
        let mut anchors: Vec<&Finding> = findings.iter().filter(|f| f.check == c.anchor).collect();
        // A cause that takes in all its check found on one device, and that
        // the other ends report too, is that device's: the one whose every
        // session is down before its peers, which each lost one. Taken in
        // the order of the names, a leaf took a broken spine's finding, and
        // the spine was named nowhere.
        if c.both_ends.is_some() && c.explains.iter().any(|e| e.check == c.anchor) {
            anchors.sort_by_key(|f| std::cmp::Reverse(known.hit(f, findings)));
        }
        for anchor in anchors {
            if explained.contains(&anchor.id)
                && out.iter().any(|r| r.cause.findings.contains(&anchor.id))
            {
                continue;
            }
            let mut confidence = c.confidence;
            let mut members = vec![anchor.id.clone()];
            let mut supporting: Vec<String> = anchor
                .evidence
                .iter()
                .map(|e| format!("{}: {e}", anchor.device))
                .collect();
            // What a pair holds together, its other member says too: one
            // observation made twice, so it adds no confidence.
            if c.pair {
                let peers = known.pairs.get(&anchor.device);
                for other in findings.iter().filter(|f| {
                    f.check == anchor.check
                        && f.id != anchor.id
                        && peers.is_some_and(|p| p.contains(&f.device))
                        && key_of(f) == key_of(anchor)
                }) {
                    if !members.contains(&other.id) {
                        members.push(other.id.clone());
                        supporting.push(format!(
                            "{}, the other member of the HA pair, reports the same — {}",
                            other.device, other.says
                        ));
                    }
                }
            }
            // What the check says more than once, and what each switch of
            // one spanning tree says: one observation, so no confidence.
            for other in findings
                .iter()
                .filter(|f| f.check == anchor.check && f.id != anchor.id)
            {
                let again = !c.once.is_empty()
                    && c.once.iter().all(|k| {
                        let v = value(anchor, k);
                        !v.is_empty() && v == value(other, k)
                    });
                if (again || (c.same_tree && known.same_root(anchor, other)))
                    && !members.contains(&other.id)
                {
                    members.push(other.id.clone());
                    supporting.push(format!("{} — {}", other.device, other.says));
                }
            }
            let mut explain = |of: &Finding, members: &mut Vec<String>, far: bool| {
                for e in &c.explains {
                    // What else this check found on the far end's device is
                    // not this fault: only the anchor's device can be the
                    // one everything of the kind comes from.
                    if far && e.check == c.anchor {
                        continue;
                    }
                    for other in findings.iter().filter(|f| {
                        f.check == e.check
                            && f.id != of.id
                            && joined(&e.join, f, of)
                            && (!e.across_link || known.across(of, "port", f, "port"))
                            && (e.round_ring.is_empty() || known.round_ring(of, f, &e.round_ring))
                    }) {
                        if !members.contains(&other.id) {
                            members.push(other.id.clone());
                            supporting.push(format!("{} — {}", other.device, other.says));
                            confidence += 0.05;
                        }
                    }
                }
            };
            explain(anchor, &mut members, false);
            // The same fault as the other end of the link or the session
            // reports it, and what follows from it there.
            let mut far_ends: Vec<&Finding> = Vec::new();
            if let Some(ends) = &c.both_ends {
                let mine: Vec<&Finding> = findings
                    .iter()
                    .filter(|f| f.check == anchor.check && members.contains(&f.id))
                    .collect();
                for far in mine
                    .into_iter()
                    .flat_map(|near| known.other_end(ends, near, findings))
                {
                    if members.contains(&far.id) {
                        continue;
                    }
                    members.push(far.id.clone());
                    far_ends.push(far);
                    explain(far, &mut members, true);
                }
            }
            for far in &far_ends {
                supporting.push(format!(
                    "{}, at the other end, reports the same — {}",
                    far.device, far.says
                ));
                supporting.extend(far.evidence.iter().map(|e| format!("{}: {e}", far.device)));
            }
            let mut ruling_out = Vec::new();
            for x in &c.contradicted_by {
                for other in findings
                    .iter()
                    .filter(|f| f.check == x.check && joined(&x.join, f, anchor))
                {
                    confidence -= x.lowers;
                    ruling_out.push(format!(
                        "Against: {} ({} — {})",
                        say(&x.says, &anchor.device, &anchor.fields),
                        other.device,
                        other.says
                    ));
                }
            }
            for r in &c.rules_out {
                if passed
                    .get(&anchor.device)
                    .is_some_and(|p| p.contains(&r.passed))
                {
                    ruling_out.push(say(&r.says, &anchor.device, &anchor.fields));
                }
            }
            let mut by_design = false;
            if let Some(ev) = &c.everywhere {
                let on: BTreeSet<&str> = findings
                    .iter()
                    .filter(|f| f.check == c.anchor)
                    .map(|f| f.device.as_str())
                    .collect();
                let passed_on = passed.values().filter(|p| p.contains(&c.anchor)).count();
                if on.len() >= ev.at_least && passed_on == 0 {
                    confidence -= ev.lowers;
                    ruling_out.push(say(&ev.says, &anchor.device, &anchor.fields));
                    by_design = true;
                }
            }
            if boost.contains(&anchor.layer) && !by_design {
                confidence += 0.05;
            }
            if favoured.contains(&c.id) && !by_design {
                confidence += 0.1;
            }
            let confidence = (confidence.clamp(0.05, 0.97) * 100.0).round() / 100.0;
            let severity = if by_design {
                crate::playbook::Severity::Info
            } else {
                members
                    .iter()
                    .filter_map(|id| findings.iter().find(|f| &f.id == id))
                    .map(|f| f.severity)
                    .max()
                    .unwrap_or(anchor.severity)
            };
            explained.extend(members.iter().cloned());
            out.push(Ranked {
                cause: Cause {
                    id: format!("{}|{}", c.id, anchor.id),
                    title: say(&c.title, &anchor.device, &anchor.fields),
                    severity,
                    confidence,
                    why: say(&c.why, &anchor.device, &anchor.fields),
                    findings: members,
                    supporting,
                    ruling_out,
                    risk: c.risk,
                },
                fix: fix_for(anchor),
                anchor: anchor.clone(),
                far_ends: far_ends
                    .into_iter()
                    .map(|f| (f.clone(), fix_for(f)))
                    .collect(),
            });
        }
    }
    // A finding explained by a stronger cause is not also the anchor of a
    // weaker one of its own.
    out.sort_by(|a, b| {
        (b.cause.severity.cmp(&a.cause.severity))
            .then(a.cause.risk.cmp(&b.cause.risk))
            .then(
                b.cause
                    .confidence
                    .partial_cmp(&a.cause.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    let mut kept: Vec<Ranked> = Vec::new();
    for r in out {
        if kept.iter().any(|k| k.cause.findings.contains(&r.anchor.id)) {
            continue;
        }
        kept.push(r);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playbook::Severity;

    fn finding(check: &str, device: &str, key: &[(&str, &str)]) -> Finding {
        let fields: BTreeMap<String, String> = key
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let keys: Vec<String> = key.iter().map(|(k, _)| k.to_string()).collect();
        Finding {
            id: crate::rules::finding_id(check, device, &keys, &fields),
            check: check.into(),
            title: String::new(),
            layer: Layer::Firewall,
            severity: Severity::Critical,
            device: device.into(),
            says: format!("{check} on {device}"),
            fields,
            evidence: Vec::new(),
            fix: None,
            command: String::new(),
            asked_ms: 0,
            cites: Vec::new(),
        }
    }

    fn causes(findings: &[Finding], pairs: &Pairs) -> Vec<Ranked> {
        let known = Known {
            pairs: pairs.clone(),
            ..Default::default()
        };
        causes_where(findings, &known)
    }

    fn causes_where(findings: &[Finding], known: &Known) -> Vec<Ranked> {
        correlate(
            &crate::Library::embedded().causes,
            findings,
            &BTreeMap::new(),
            None,
            &BTreeSet::new(),
            known,
        )
    }

    fn pair(a: &str, b: &str) -> Pairs {
        [
            (a.to_string(), [b.to_string()].into()),
            (b.to_string(), [a.to_string()].into()),
        ]
        .into()
    }

    // Both members of a firewall pair said the pair was out of sync, and
    // each was listed as a root cause of its own.
    #[test]
    fn what_both_members_of_an_ha_pair_report_is_one_cause() {
        let unsynced = |device: &str, serial: &str| {
            finding("fw.ha_config_unsynced", device, &[("serial", serial)])
        };
        let both = [unsynced("FW-A", "FAKE0002"), unsynced("FW-B", "FAKE0002")];
        let one = causes(&both, &pair("FW-A", "FW-B"));
        assert_eq!(one.len(), 1, "one pair, one cause");
        assert_eq!(
            one[0].cause.findings,
            [both[0].id.clone(), both[1].id.clone()]
        );
        assert!(
            one[0]
                .cause
                .supporting
                .iter()
                .any(|s| s.starts_with("FW-B, the other member of the HA pair, reports the same")),
            "{:?}",
            one[0].cause.supporting
        );
        // Said twice it is no likelier than said once.
        let alone = causes(&both[..1], &pair("FW-A", "FW-B"));
        assert_eq!(one[0].cause.confidence, alone[0].cause.confidence);
        // Two firewalls that are not a pair each have their own.
        assert_eq!(causes(&both, &Pairs::new()).len(), 2);
        // A pair's members each out of sync with a different unit do too.
        let apart = [unsynced("FW-A", "FAKE0002"), unsynced("FW-B", "FAKE0009")];
        assert_eq!(causes(&apart, &pair("FW-A", "FW-B")).len(), 2);
        // What each member has of its own stays its own: a failed fan in
        // each of the two is two fans.
        let fans = [
            finding("health.fan_fault", "FW-A", &[("fan", "1")]),
            finding("health.fan_fault", "FW-B", &[("fan", "1")]),
        ];
        assert_eq!(causes(&fans, &pair("FW-A", "FW-B")).len(), 2);
    }

    fn port(device: &str, port: &str) -> Port {
        (device.to_lowercase(), canon_port(port))
    }

    /// One link, SW-A Gi1/0/1 to SW-B Gi1/0/24.
    fn linked() -> Known {
        Known {
            links: Known::links_of([(port("SW-A", "Gi1/0/1"), port("SW-B", "Gi1/0/24"))]),
            ..Default::default()
        }
    }

    // A cable that lost its light was a cause on each of the two switches
    // it joins.
    #[test]
    fn one_fault_seen_from_both_ends_of_a_link_is_one_cause_naming_both() {
        for (check, field) in [
            ("x.expected_up_down", "port"),
            ("l1.flapping", "port"),
            ("l1.crc_errors", "port"),
            ("l1.optic_rx_low", "port"),
            ("l1.half_duplex", "port"),
            ("l2.bundle_member_out", "member"),
        ] {
            // Each device writes its port's name its own way.
            let a = finding(check, "SW-A", &[(field, "GigabitEthernet1/0/1")]);
            let b = finding(check, "SW-B", &[(field, "Gi1/0/24")]);
            let both = [a.clone(), b.clone()];
            let one = causes_where(&both, &linked());
            assert_eq!(one.len(), 1, "{check}: one link, one cause");
            assert_eq!(one[0].cause.findings, [a.id.clone(), b.id.clone()]);
            assert!(
                one[0]
                    .cause
                    .supporting
                    .iter()
                    .any(|s| s.starts_with("SW-B, at the other end, reports the same")),
                "{check}: {:?}",
                one[0].cause.supporting
            );
            // Said from both ends it is no likelier than said from one.
            let alone = causes_where(&both[..1], &linked());
            assert_eq!(one[0].cause.confidence, alone[0].cause.confidence);
            // Not known to be one link, they are two faults: no link, a
            // link between other ports, a port given two far ends.
            assert_eq!(causes_where(&both, &Known::default()).len(), 2, "{check}");
            let elsewhere = finding(check, "SW-B", &[(field, "Gi1/0/2")]);
            assert_eq!(causes_where(&[a.clone(), elsewhere], &linked()).len(), 2);
            let unsure = Known {
                links: Known::links_of([
                    (port("SW-A", "Gi1/0/1"), port("SW-B", "Gi1/0/24")),
                    (port("SW-A", "Gi1/0/1"), port("SW-C", "Gi1/0/3")),
                ]),
                ..Default::default()
            };
            assert_eq!(causes_where(&both, &unsure).len(), 2, "{check}");
        }
    }

    // The far end of a port that was shut, or that a switch disabled, was
    // a cause of its own: a port down for no reason known.
    #[test]
    fn a_port_shut_at_one_end_explains_the_other_end_being_down() {
        for (check, fields) in [
            ("x.port_shut", vec![("port", "Gi1/0/1")]),
            (
                "l2.err_disabled",
                vec![("port", "Gi1/0/1"), ("reason", "bpduguard")],
            ),
        ] {
            let shut = finding(check, "SW-A", &fields);
            let down = finding("x.expected_up_down", "SW-B", &[("port", "Gi1/0/24")]);
            let other = finding("x.expected_up_down", "SW-B", &[("port", "Gi1/0/9")]);
            let all = [shut.clone(), down.clone(), other.clone()];
            let ranked = causes_where(&all, &linked());
            assert_eq!(ranked.len(), 2, "{check}");
            assert_eq!(ranked[0].cause.findings, [shut.id.clone(), down.id.clone()]);
            assert_eq!(ranked[1].cause.findings, vec![other.id.clone()]);
        }
    }

    // Two ends disabled for one reason are one fault, mended at each end;
    // for two reasons, two.
    #[test]
    fn a_fault_mended_at_both_ends_has_a_fix_at_each() {
        let off = |device: &str, port: &str, reason: &str| {
            let mut f = finding(
                "l2.err_disabled",
                device,
                &[("port", port), ("reason", reason)],
            );
            f.fix = Some("err_disabled_recover".into());
            f
        };
        let a = off("SW-A", "Gi1/0/1", "udld");
        let one = causes_where(&[a.clone(), off("SW-B", "Gi1/0/24", "udld")], &linked());
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].fix.as_deref(), Some("err_disabled_recover"));
        let steps = crate::plan::build(&one, &|_| crate::Library::embedded().playbook("cisco_ios"));
        let on: Vec<(&str, &str)> = steps
            .iter()
            .map(|s| (s.device.as_str(), s.cause.as_str()))
            .collect();
        let id = one[0].cause.id.as_str();
        assert_eq!(on, [("SW-A", id), ("SW-B", id)], "a step at each end");
        // The cause is named for SW-A: SW-B's step says what was found there.
        assert_eq!(steps[0].at_this_end, "");
        assert_eq!(steps[1].at_this_end, "l2.err_disabled on SW-B");
        assert_eq!(
            causes_where(&[a, off("SW-B", "Gi1/0/24", "bpduguard")], &linked()).len(),
            2
        );
    }

    fn held(by: &[(&str, &[&str])]) -> BTreeMap<String, BTreeSet<String>> {
        by.iter()
            .map(|(a, on)| (a.to_string(), on.iter().map(|d| d.to_string()).collect()))
            .collect()
    }

    // Three leaves and two spines: every session of the broken device is
    // down, and each of its peers lost the one they share. The first device
    // by its name took each session as its own cause, and the broken one
    // was named only where its name came first.
    #[test]
    fn the_device_whose_every_session_is_down_is_the_cause_whatever_its_name() {
        // Each device's address, and the two tiers.
        let fabric = |leaves: [&'static str; 3], spines: [&'static str; 2]| {
            let all: Vec<&'static str> = leaves.into_iter().chain(spines).collect();
            let address = move |d: &str| {
                let at = all.iter().position(|x| *x == d).unwrap();
                format!("192.0.2.{}", at + 1)
            };
            let peers = move |d: &str| -> Vec<&'static str> {
                if leaves.contains(&d) {
                    spines.to_vec()
                } else {
                    leaves.to_vec()
                }
            };
            (address, peers)
        };
        for (leaves, spines) in [
            (["LEAF-1", "LEAF-2", "LEAF-3"], ["SPINE-1", "SPINE-2"]),
            (["LEAF-1", "LEAF-2", "LEAF-3"], ["CORE-1", "CORE-2"]),
        ] {
            let (address, peers) = fabric(leaves, spines);
            let all: Vec<&str> = leaves.into_iter().chain(spines).collect();
            let run = |broken: &[&str]| {
                // As a report orders them: by device.
                let mut sorted = all.clone();
                sorted.sort_unstable();
                let findings: Vec<Finding> = sorted
                    .iter()
                    .flat_map(|d| peers(d).into_iter().map(move |p| (*d, p)))
                    .filter(|(d, p)| broken.contains(d) || broken.contains(p))
                    .map(|(d, p)| finding("l3.evpn_bgp_down", d, &[("bgp_neigh", &address(p))]))
                    .collect();
                let known = Known {
                    holders: all
                        .iter()
                        .map(|d| (address(d), [d.to_string()].into()))
                        .collect(),
                    read: all
                        .iter()
                        .map(|d| {
                            (
                                ("l3.evpn_bgp_down".to_string(), d.to_string()),
                                peers(d).len(),
                            )
                        })
                        .collect(),
                    ..Default::default()
                };
                let ranked = causes_where(&findings, &known);
                let named: BTreeSet<String> =
                    ranked.iter().map(|r| r.anchor.device.clone()).collect();
                assert_eq!(named.len(), ranked.len(), "one cause for each device");
                let said: BTreeSet<&String> =
                    ranked.iter().flat_map(|r| &r.cause.findings).collect();
                assert_eq!(said.len(), findings.len(), "no finding is lost");
                named.into_iter().collect::<Vec<_>>()
            };
            for one in &all {
                assert_eq!(run(&[one]), [*one], "{all:?}");
            }
            // Two leaves broken: a spine has two sessions down as each leaf
            // has, and one still up.
            assert_eq!(run(&["LEAF-1", "LEAF-3"]), ["LEAF-1", "LEAF-3"]);
        }
    }

    // A tunnel that ends on a firewall pair is reported by the firewall at
    // the far end and by both members, which hold its address together.
    #[test]
    fn a_tunnel_between_a_firewall_pair_and_another_firewall_is_one_cause() {
        // The far firewall's name before the pair's, and after it.
        for branch in ["BR-FW", "FGT-B"] {
            let down = |device: &str, tunnel: &str, peer: &str| {
                finding("fw.vpn_down", device, &[("tunnel", tunnel), ("peer", peer)])
            };
            let mut all = vec![
                down(branch, "TO-HQ", "203.0.113.1"),
                down("FGT-1", "TO-BRANCH", "198.51.100.1"),
                down("FGT-2", "TO-BRANCH", "198.51.100.1"),
            ];
            all.sort_by(|a, b| a.device.cmp(&b.device));
            let known = Known {
                pairs: pair("FGT-1", "FGT-2"),
                holders: held(&[
                    ("203.0.113.1", &["FGT-1", "FGT-2"]),
                    ("198.51.100.1", &[branch]),
                ]),
                ..Default::default()
            };
            let one = causes_where(&all, &known);
            assert_eq!(one.len(), 1, "{branch}");
            assert_eq!(one[0].cause.findings.len(), 3, "{branch}");
            // The key of these findings holds the peer: another tunnel of
            // the pair is another cause.
            let other = down("FGT-1", "TO-LAB", "192.0.2.77");
            let two = causes_where(&[&all[..], &[other]].concat(), &known);
            assert_eq!(two.len(), 2, "{branch}");
            // Not a pair: which of the two holds the address is not known.
            let apart = Known {
                holders: held(&[("198.51.100.1", &[branch])]),
                ..Default::default()
            };
            assert_eq!(causes_where(&all, &apart).len(), 3, "{branch}");
        }
    }

    // A session that is down is down at both its ends.
    #[test]
    fn one_session_seen_from_both_routers_is_one_cause() {
        let known = Known {
            holders: held(&[
                ("192.0.2.1", &["R-A"]),
                ("192.0.2.2", &["R-B"]),
                ("198.51.100.1", &["R-A"]),
                ("198.51.100.2", &["R-B"]),
            ]),
            ..Default::default()
        };
        let down = |device: &str, neighbour: &str| {
            finding("l3.bgp_down", device, &[("bgp_neighbor", neighbour)])
        };
        let (a, b) = (down("R-A", "192.0.2.2"), down("R-B", "192.0.2.1"));
        let one = causes_where(&[a.clone(), b.clone()], &known);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].cause.findings, [a.id.clone(), b.id.clone()]);
        // A neighbour no device of the run holds, and a run that does not
        // know who holds what, say nothing about the other end.
        let outside = down("R-B", "203.0.113.9");
        assert_eq!(causes_where(&[a.clone(), outside], &known).len(), 2);
        assert_eq!(
            causes_where(&[a.clone(), b.clone()], &Known::default()).len(),
            2
        );
        // Two sessions between the same routers: which end is which
        // session's is not known, so none is taken for another's.
        let four = [
            a,
            b,
            down("R-A", "198.51.100.2"),
            down("R-B", "198.51.100.1"),
        ];
        assert_eq!(causes_where(&four, &known).len(), 4);
    }

    // A switch that logged two kinds of error was listed twice, under one
    // title.
    #[test]
    fn what_one_check_says_several_times_is_one_cause() {
        let log = |device: &str, mnemonic: &str| {
            finding(
                "health.severe_logs",
                device,
                &[("facility", "LINK"), ("mnemonic", mnemonic)],
            )
        };
        let all = [
            log("SW-A", "ERR_ONE"),
            log("SW-A", "ERR_TWO"),
            log("SW-B", "ERR_ONE"),
        ];
        let ranked = causes(&all, &Pairs::new());
        assert_eq!(ranked.len(), 2, "one for each switch");
        assert_eq!(
            ranked[0].cause.findings,
            [all[0].id.clone(), all[1].id.clone()]
        );
        let alone = causes(&all[2..], &Pairs::new());
        assert_eq!(ranked[0].cause.confidence, alone[0].cause.confidence);
    }

    // One topology change was a cause on every switch of the tree.
    #[test]
    fn a_topology_change_is_one_cause_for_the_switches_of_one_tree() {
        let changed = |device: &str| finding("l2.stp_recent_change", device, &[("vlan", "10")]);
        let all = [changed("SW-A"), changed("SW-B"), changed("SW-C")];
        let root = |device: &str, root: &str| {
            ((device.to_lowercase(), "10".to_string()), root.to_string())
        };
        let known = Known {
            roots: [
                root("SW-A", "0000.5e00.5301"),
                root("SW-B", "0000.5e00.5301"),
                root("SW-C", "0000.5e00.5302"),
            ]
            .into(),
            ..Default::default()
        };
        let ranked = causes_where(&all, &known);
        assert_eq!(ranked.len(), 2);
        assert_eq!(
            ranked[0].cause.findings,
            [all[0].id.clone(), all[1].id.clone()]
        );
        assert_eq!(causes_where(&all, &Known::default()).len(), 3);
    }

    /// A storm or addresses moving on the ring, or on a port that leads to
    /// it, are the ring's; on any other port they are a cause of their own,
    /// on whatever switch, and so are they in a network the ring is no part
    /// of.
    #[test]
    fn an_open_ring_explains_only_what_comes_in_from_it() {
        let ring = finding("x.bridging_loop", "DIST-1", &[("port", "Gi1/0/1")]);
        let port = |d: &str, p: &str| crate::analyses::cable_end(d, p);
        let known = Known {
            rings: [(
                ring.id.clone(),
                [
                    port("DIST-1", "Gi1/0/1"),
                    port("ACC-3", "Gi1/1/1"),
                    port("ACC-4", "Gi1/1/1"),
                ]
                .into(),
            )]
            .into(),
            ..Default::default()
        };
        let storm =
            |d: &str, p: &str| finding("l2.storm", d, &[("port", p), ("kind", "Broadcast")]);
        let moving =
            |d: &str, p: &str, o: &str| finding("l2.mac_flapping", d, &[("port", p), ("other", o)]);
        let all = [
            ring.clone(),
            storm("ACC-3", "GigabitEthernet1/1/1"),
            moving("ACC-4", "Gi1/0/5", "Gi1/1/1"),
            // Behind a port of the ring's own switch, and at another site.
            storm("ACC-3", "Gi1/0/7"),
            storm("BR-SW", "Gi1/0/7"),
            moving("BR-SW-2", "Gi1/0/3", "Gi1/0/4"),
        ];
        let ranked = causes_where(&all, &known);
        let titles: Vec<&str> = ranked.iter().map(|r| r.cause.id.as_str()).collect();
        assert_eq!(ranked.len(), 4, "{titles:?}");
        let of = |id: &str| {
            ranked
                .iter()
                .find(|r| r.anchor.id == id)
                .unwrap_or_else(|| panic!("{id} is no cause: {titles:?}"))
        };
        assert_eq!(of(&ring.id).cause.findings.len(), 3);
        for own in [&all[3], &all[4], &all[5]] {
            assert_eq!(of(&own.id).cause.findings, vec![own.id.clone()]);
        }
    }
}
