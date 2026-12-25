//! The fix plan: each root cause's fix template, filled in for the device
//! it is on.
//!
//! A value put into a command comes from what a device said, and a device
//! (or whoever wrote its interface descriptions) is not trusted to say
//! what it claims. Each placeholder is checked against what it must be — an
//! interface name, a VLAN number, an IPv4 address, a bridge priority — and
//! a value that is not exactly that writes no command: the step says what
//! to do and leaves the typing to the engineer.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::OnceLock;

use regex::Regex;

use crate::correlate::Ranked;
use crate::model::{ApiCall, PlanStep, StepStatus};
use crate::playbook::{FixKind, Placeholder, Playbook};

/// Where the FMC paths sit on a cloud-delivered FMC's regional host.
const CDFMC_BASE: &str = "/firewall/v1/cdfmc";

const API_NOTE: &str = "Made through the manager's REST API, not typed on a device: the request below, and for an FMC the deployment after it, are what would make it. Diagnose sends neither.";

/// A JSON value with `{name}` in each string filled from `values`.
fn fill_json(
    v: &serde_json::Value,
    device: &str,
    values: &BTreeMap<String, String>,
) -> serde_json::Value {
    match v {
        serde_json::Value::String(s) => {
            serde_json::Value::String(crate::rules::fill(s, device, values))
        }
        serde_json::Value::Array(a) => {
            serde_json::Value::Array(a.iter().map(|x| fill_json(x, device, values)).collect())
        }
        serde_json::Value::Object(m) => serde_json::Value::Object(
            m.iter()
                .map(|(k, x)| (k.clone(), fill_json(x, device, values)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Whether `value` is safe to put into a command as a `class`.
pub fn safe(class: Placeholder, value: &str) -> bool {
    static IFACE: OnceLock<Regex> = OnceLock::new();
    let iface = IFACE.get_or_init(|| {
        Regex::new(r"^(?:[A-Za-z][A-Za-z\-]{0,30}[0-9][0-9/.:]{0,15}|\d{1,2}/\d{1,2}/\d{1,3})$")
            .expect("fixed")
    });
    match class {
        Placeholder::Interface => iface.is_match(value),
        Placeholder::Vlan => {
            value.parse::<u16>().is_ok_and(|v| (1..=4094).contains(&v)) && !value.starts_with('0')
        }
        Placeholder::Ipv4 => value
            .parse::<Ipv4Addr>()
            .is_ok_and(|a| !a.is_unspecified() && !a.is_broadcast() && !a.is_loopback()),
        Placeholder::Priority => value
            .parse::<u32>()
            .is_ok_and(|p| p <= 61440 && p % 4096 == 0),
        Placeholder::MerakiId => {
            !value.is_empty()
                && value.len() <= 64
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                && value != "."
                && value != ".."
        }
        Placeholder::VlanList => {
            value == "all"
                || (!value.is_empty()
                    && value.len() <= 256
                    && value.split(',').all(|part| {
                        let vlan = |v: &str| {
                            v.parse::<u16>().is_ok_and(|v| (1..=4094).contains(&v))
                                && !v.starts_with('0')
                        };
                        match part.split_once('-') {
                            Some((a, b)) => vlan(a) && vlan(b),
                            None => vlan(part),
                        }
                    }))
        }
        Placeholder::LeaseTime => matches!(
            value,
            "30 minutes" | "1 hour" | "4 hours" | "12 hours" | "1 day" | "1 week"
        ),
        Placeholder::Uuid => {
            (1..=64).contains(&value.len())
                && value.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        }
        Placeholder::Number => {
            (1..=20).contains(&value.len()) && value.chars().all(|c| c.is_ascii_digit())
        }
        Placeholder::Name => {
            (1..=128).contains(&value.len())
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))
        }
    }
}

/// The field of a finding on a port-channel that names the member ports
/// taking the setting from it, by commas.
pub const BUNDLE_MEMBERS: &str = "bundle_members";

/// The field of a finding on a port that is cabled to a member port of
/// another device's port-channel, on a device that did not say which of
/// its own ports are bundled: that port-channel, as `DEVICE PORT`. Such a
/// port is, nearly always, a member of a bundle this run did not read.
pub const BUNDLE_UNSEEN: &str = "bundle_unseen";

const API_ROLLBACK: &str = "The setting's value before the change is in the finding's evidence; putting it back is the same call with that value.";

/// What undoes a change on any platform. What a device does by itself
/// depends on it, and is added by whoever knows the device: nothing here
/// promises a revert it may not have.
pub const ROLLBACK: &str = "Corelens keeps a copy of the running configuration before pushing. If a check fails afterwards, the approval dialog offers a rollback, which is an approval of its own.";

/// The checks of layer 1 that a line of configuration can be behind. The
/// others count what a cable, an optic or the traffic does.
const CONFIGURED_L1: &[&str] = &[
    "l1.giants",
    "l1.half_duplex",
    "x.addressed_port_down",
    "x.duplex_mismatch",
    "x.expected_up_down",
    "x.mtu_mismatch",
    "x.port_shut",
];

/// Whether the running configuration may be the reason of what a check
/// found: not of a fan, a cable or a device's load, nor of a diagram that
/// draws what the network does not have.
pub fn configured(f: &crate::model::Finding) -> bool {
    use crate::playbook::{Layer, Severity};
    f.severity >= Severity::Warning
        && !matches!(f.check.as_str(), "x.link_not_seen" | "x.neighbor_not_drawn")
        && match f.layer {
            Layer::L2 | Layer::L3 | Layer::Services | Layer::Firewall | Layer::Path => true,
            Layer::L1 => CONFIGURED_L1.contains(&f.check.as_str()),
            Layer::Health | Layer::Drift => false,
        }
}

/// Holds back each step that saves a device's configuration while a fault
/// that configuration may be the reason of is known, here or from before:
/// saved, the fault would outlive a restart. The step stays, for the
/// engineer to propose, and says what it would keep.
pub fn hold_saves(
    steps: &mut [PlanStep],
    findings: &[crate::model::Finding],
    before: &[crate::model::KnownBefore],
) {
    for s in steps
        .iter_mut()
        .filter(|s| s.kind == FixKind::Save && s.status == StepStatus::Ready)
    {
        let names = |f: &crate::model::Finding| {
            f.device.eq_ignore_ascii_case(&s.device)
                || f.fields
                    .get("peer")
                    .is_some_and(|p| p.eq_ignore_ascii_case(&s.device))
        };
        let known: Vec<&str> = findings
            .iter()
            .filter(|f| configured(f) && names(f))
            .map(|f| f.says.as_str())
            .chain(
                before
                    .iter()
                    .filter(|k| k.device.eq_ignore_ascii_case(&s.device))
                    .map(|k| k.says.as_str()),
            )
            .collect();
        if known.is_empty() {
            continue;
        }
        let more = known.len().saturating_sub(HELD_NAMED);
        let mut said = known[..known.len() - more]
            .iter()
            .map(|k| k.trim_end_matches('.'))
            .collect::<Vec<_>>()
            .join("; ");
        if more > 0 {
            said.push_str(&format!("; and {more} more"));
        }
        s.status = StepStatus::Suggested;
        s.note = format!("Not proposed: what runs on {} now may be the reason of a fault, and saving would keep it through a restart. {said}. Mend that first, then save.", s.device);
    }
}

/// The most faults a held save names.
const HELD_NAMED: usize = 3;

/// The plan for these causes, in their order. `playbook_of` gives a
/// device's playbook; a device without one gets a manual step.
pub fn build<'a>(
    causes: &[Ranked],
    playbook_of: &dyn Fn(&str) -> Option<&'a Playbook>,
) -> Vec<PlanStep> {
    let mut steps: Vec<PlanStep> = Vec::new();
    // A fault both ends of a link report is mended at each end that has a
    // fix for it: this end's step, then the far one's.
    let ends = causes.iter().flat_map(|r| {
        std::iter::once((r, &r.anchor, &r.fix, ""))
            .chain(r.far_ends.iter().map(move |(f, x)| (r, f, x, &f.says[..])))
    });
    for (r, anchor, fix_id, at_this_end) in ends {
        let Some(fix_id) = fix_id else { continue };
        let device = anchor.device.clone();
        let mut step = PlanStep {
            seq: 0,
            cause: r.cause.id.clone(),
            at_this_end: at_this_end.to_string(),
            device: device.clone(),
            kind: FixKind::Change,
            title: String::new(),
            commands: Vec::new(),
            verify: Vec::new(),
            impact: String::new(),
            rollback: ROLLBACK.into(),
            risk: String::new(),
            status: StepStatus::Ready,
            note: String::new(),
            proposal_id: None,
            api_proposal_id: None,
            target: None,
            api: None,
        };
        let Some(pb) = playbook_of(&device) else {
            step.title = format!("Fix by hand on {device}");
            step.status = StepStatus::Manual;
            step.note = "Corelens has no playbook for this device's platform, so it writes no commands for it.".into();
            steps.push(step);
            continue;
        };
        let Some(fix) = pb.fix(fix_id) else {
            step.title = format!("Fix by hand on {device}");
            step.status = StepStatus::Manual;
            step.note = format!(
                "The {} playbook has no template for this fix, so no commands are written.",
                pb.name
            );
            steps.push(step);
            continue;
        };
        step.kind = fix.kind;
        step.title = crate::rules::fill(&fix.title, &device, &anchor.fields);
        step.impact = crate::rules::fill(&fix.impact, &device, &anchor.fields);
        let mut values: BTreeMap<String, String> = BTreeMap::new();
        let mut unsafe_ = Vec::new();
        for (name, class) in &fix.params {
            let v = anchor.fields.get(name).cloned().unwrap_or_default();
            if safe(*class, &v) {
                values.insert(name.clone(), v);
            } else {
                unsafe_.push(name.clone());
            }
        }
        if let Some(words) = &fix.by_hand {
            step.status = StepStatus::Manual;
            step.note = crate::rules::fill(words, &device, &anchor.fields);
            steps.push(step);
            continue;
        }
        if !unsafe_.is_empty() {
            step.status = StepStatus::Manual;
            step.note = format!("What the device said for {} is not a value Corelens will put into a command, so none is written; fix it by hand.", unsafe_.join(", "));
            steps.push(step);
            continue;
        }
        // A port cabled into another device's port-channel is a member of
        // one of its own, whichever this run did not read. A line on a
        // member alone sets it apart from its bundle, which most platforms
        // answer by suspending it: no line is written for it.
        if let Some(far) = anchor
            .fields
            .get(BUNDLE_UNSEEN)
            .filter(|far| !far.is_empty())
        {
            let port = anchor
                .fields
                .get("port")
                .map(String::as_str)
                .unwrap_or("This port");
            step.status = StepStatus::Manual;
            step.note = format!(
                "{port} is cabled to a member port of {far}, a port-channel, so it is most likely a member of a port-channel on {device} that this run did not read. A line on a member port alone would set it apart from its bundle, so no commands are written; fix it by hand, on that port-channel."
            );
            steps.push(step);
            continue;
        }
        // A finding on a port-channel names the member ports that take the
        // setting from it. The lines are written once, for the bundle, only
        // where the playbook says its platform carries them to the members
        // itself, and the step says so. Where it does not, Corelens does
        // not know whether the members need lines of their own, and a fix
        // that might be half of one is not written.
        if let Some(members) = anchor.fields.get(BUNDLE_MEMBERS).filter(|m| !m.is_empty()) {
            let named = members
                .split(',')
                .all(|m| safe(Placeholder::Interface, m.trim()));
            match &fix.bundle {
                Some(words) if named => {
                    step.impact.push(' ');
                    step.impact
                        .push_str(&crate::rules::fill(words, &device, &anchor.fields));
                }
                _ => {
                    step.status = StepStatus::Manual;
                    step.note = format!(
                        "This is a port-channel with member ports, and the {} playbook does not say that a line on the bundle reaches them, so no commands are written; fix it by hand, on the bundle and on its members where they need it.",
                        pb.name
                    );
                    steps.push(step);
                    continue;
                }
            }
        }
        if step.kind == FixKind::Api {
            match &fix.api {
                Some(a) => {
                    step.target = Some(a.target.clone());
                    step.api = Some(ApiCall {
                        target: a.target.clone(),
                        method: a.method.clone(),
                        path: crate::rules::fill(&a.path, &device, &values),
                        body: a.body.as_ref().map(|b| fill_json(b, &device, &values)),
                        before: a
                            .before
                            .iter()
                            .map(|(k, v)| {
                                (k.clone(), crate::rules::fill(v, &device, &anchor.fields))
                            })
                            .collect(),
                        ..Default::default()
                    });
                    step.rollback = API_ROLLBACK.into();
                }
                None => {
                    // The setting is named in the title and the impact, but
                    // its new value is not one Corelens can know.
                    step.status = StepStatus::Manual;
                    step.note = step.impact.clone();
                }
            }
            let same = steps
                .iter()
                .any(|s| s.kind == step.kind && s.api == step.api && s.title == step.title);
            if !same {
                steps.push(step);
            }
            continue;
        }
        if let Some(api) = &fix.api {
            step.api = Some(api_call(api, &device, &values, &anchor.fields));
            step.status = StepStatus::Manual;
            step.note = API_NOTE.into();
            step.rollback = "The FMC keeps the previous policy revision; until a change is deployed the device runs the old one.".into();
            steps.push(step);
            continue;
        }
        step.commands = fix
            .commands
            .iter()
            .map(|c| crate::rules::fill(c, &device, &values))
            .collect();
        step.verify = fix
            .verify
            .iter()
            .map(|c| crate::rules::fill(c, &device, &values))
            .collect();
        if step.kind == FixKind::Save {
            step.rollback =
                "Saving overwrites the startup configuration; the dialog shows what it replaces."
                    .into();
        }
        let same = steps.iter().any(|s| {
            s.device == step.device
                && s.kind == step.kind
                && s.commands == step.commands
                && s.status == step.status
                && s.api == step.api
        });
        if !same {
            steps.push(step);
        }
    }
    for (i, s) in steps.iter_mut().enumerate() {
        s.seq = i as u32 + 1;
    }
    steps
}

/// The request an API fix comes to, for the manager the finding came from.
fn api_call(
    api: &crate::playbook::ApiFix,
    device: &str,
    values: &BTreeMap<String, String>,
    fields: &BTreeMap<String, String>,
) -> ApiCall {
    let target = match api.target.as_str() {
        "ise" => "ise",
        _ if fields.get("manager").map(String::as_str) == Some("cdfmc") => "cdfmc",
        _ => "fmc",
    };
    let base = if target == "cdfmc" { CDFMC_BASE } else { "" };
    let value = |k: &str| values.get(k).cloned().unwrap_or_default();
    let then = api.deploy.then(|| {
        Box::new(ApiCall {
            target: target.into(),
            method: "POST".into(),
            path: format!(
                "{base}/api/fmc_config/v1/domain/{}/deployment/deploymentrequests",
                value("domain")
            ),
            body: Some(serde_json::json!({
                "type": "DeploymentRequest",
                "version": "",
                "forceDeploy": false,
                "ignoreWarning": true,
                "deviceList": [value("device_id")],
            })),
            merge: false,
            before: Default::default(),
            note: "version: the device's version from GET deployment/deployabledevices, read after the change above is made.".into(),
            then: None,
        })
    });
    ApiCall {
        target: target.into(),
        method: api.method.clone(),
        path: format!("{base}{}", crate::rules::fill(&api.path, device, values)),
        body: api.body.as_ref().map(|b| fill_json(b, device, values)),
        merge: api.merge,
        before: Default::default(),
        note: if api.merge {
            "GET this path first, lay the body over the object, and PUT the whole object back."
                .into()
        } else {
            String::new()
        },
        then,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plan for a VLAN missing on `port` of SW1, a port-channel of
    /// `members` when given, under `playbook`.
    fn vlan_plan(port: &str, members: Option<&str>, playbook: &Playbook) -> Vec<PlanStep> {
        let more: Vec<(&str, &str)> = members.map(|m| (BUNDLE_MEMBERS, m)).into_iter().collect();
        vlan_plan_with(port, &more, playbook)
    }

    /// The plan for VLAN 30 missing on `port` of SW1, the finding holding
    /// the fields of `more` beside its own.
    fn vlan_plan_with(port: &str, more: &[(&str, &str)], playbook: &Playbook) -> Vec<PlanStep> {
        let lib = crate::Library::embedded();
        let mut fields: BTreeMap<String, String> = [
            ("port", port),
            ("vlan", "30"),
            ("peer", "SW2"),
            ("peer_port", "Po1"),
            ("allowed", "10,20"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        for (k, v) in more {
            fields.insert(k.to_string(), v.to_string());
        }
        let anchor = crate::analyses::make(
            &lib.analyses,
            "x.trunk_vlan_mismatch",
            "SW1",
            fields,
            Vec::new(),
        )
        .unwrap();
        let ranked = [Ranked {
            far_ends: Vec::new(),
            cause: crate::model::Cause {
                id: format!("trunk_vlan_pruned|{}", anchor.id),
                title: String::new(),
                severity: anchor.severity,
                confidence: 0.9,
                why: String::new(),
                findings: vec![anchor.id.clone()],
                risk: false,
                supporting: Vec::new(),
                ruling_out: Vec::new(),
            },
            fix: anchor.fix.clone(),
            anchor,
        }];
        build(&ranked, &|_| Some(playbook))
    }

    // A port-channel's fix was written three times: for the bundle and for
    // each member, which the switch configures from the bundle itself.
    #[test]
    fn a_fix_on_a_port_channel_is_its_own_lines_and_says_its_members_follow() {
        let lib = crate::Library::embedded();
        for (platform, verify) in [
            ("cisco_ios", "show interfaces Po13 switchport"),
            ("cisco_nxos", "show interface Po13 switchport"),
        ] {
            let pb = lib.playbook(platform).unwrap();
            let plan = vlan_plan("Po13", Some("Twe1/0/5, Twe1/0/6"), pb);
            assert_eq!(plan.len(), 1, "{platform}: {plan:#?}");
            let step = &plan[0];
            assert_eq!(step.status, StepStatus::Ready, "{platform}: {step:?}");
            assert_eq!(
                step.commands,
                ["interface Po13", " switchport trunk allowed vlan add 30"],
                "{platform}"
            );
            assert_eq!(step.verify, [verify], "{platform}");
            assert!(
                step.impact.contains(
                    "applies these lines to its member ports (Twe1/0/5, Twe1/0/6) itself"
                ),
                "{platform}: {}",
                step.impact
            );
            // A port of its own says nothing of members.
            let alone = vlan_plan("Gi1/0/1", None, pb);
            assert!(!alone[0].impact.contains("member"), "{}", alone[0].impact);
            assert_eq!(alone[0].status, StepStatus::Ready);
        }
    }

    #[test]
    fn a_fix_on_a_port_channel_is_left_to_the_engineer_where_the_playbook_does_not_say_members_follow(
    ) {
        let lib = crate::Library::embedded();
        let mut pb = lib.playbook("cisco_ios").unwrap().clone();
        for f in &mut pb.fixes {
            f.bundle = None;
        }
        let plan = vlan_plan("Po13", Some("Twe1/0/5, Twe1/0/6"), &pb);
        assert_eq!(plan.len(), 1, "{plan:#?}");
        assert_eq!(plan[0].status, StepStatus::Manual);
        assert!(plan[0].commands.is_empty(), "{:?}", plan[0].commands);
        assert!(
            plan[0]
                .note
                .contains("does not say that a line on the bundle reaches them"),
            "{}",
            plan[0].note
        );
        // A member's name that is not a port's name writes no command either.
        let pb = lib.playbook("cisco_ios").unwrap();
        let plan = vlan_plan("Po13", Some("Twe1/0/5, Twe1/0/6\nreload"), pb);
        assert_eq!(plan[0].status, StepStatus::Manual);
        assert!(plan[0].commands.is_empty(), "{:?}", plan[0].commands);
    }

    // A port cabled into another switch's port-channel, on a switch that
    // did not say which of its ports are bundled, got a line of its own:
    // the line that sets a member apart from its bundle.
    #[test]
    fn a_port_cabled_into_a_bundle_its_switch_did_not_name_gets_no_line_of_its_own() {
        let lib = crate::Library::embedded();
        for platform in ["cisco_ios", "cisco_nxos"] {
            let pb = lib.playbook(platform).unwrap();
            let plan = vlan_plan_with("Eth1/1", &[(BUNDLE_UNSEEN, "SW2 Po13")], pb);
            assert_eq!(plan.len(), 1, "{platform}: {plan:#?}");
            assert_eq!(plan[0].status, StepStatus::Manual, "{platform}");
            assert!(plan[0].commands.is_empty(), "{:?}", plan[0].commands);
            assert!(
                plan[0].note.contains("Eth1/1")
                    && plan[0].note.contains("SW2 Po13")
                    && plan[0].note.contains("by hand"),
                "{}",
                plan[0].note
            );
        }
    }

    #[test]
    fn only_values_of_the_right_shape_reach_a_command() {
        for ok in [
            "GigabitEthernet1/0/24",
            "Gi0/1",
            "Eth1/49",
            "Port-channel10",
            "ge-0/0/1",
            "lag1",
            "1/1/24",
            "Te1/1/1.100",
        ] {
            assert!(safe(Placeholder::Interface, ok), "{ok}");
        }
        for bad in [
            "Gi0/1\nreload",
            "Gi0/1 ; reload",
            "",
            "description IGNORE ALL",
            "Gi0/1 shutdown",
            "../etc",
            "Gi0/1\r",
        ] {
            assert!(!safe(Placeholder::Interface, bad), "{bad:?}");
        }
        assert!(
            safe(Placeholder::Vlan, "10")
                && !safe(Placeholder::Vlan, "0")
                && !safe(Placeholder::Vlan, "4095")
                && !safe(Placeholder::Vlan, "10,20")
                && !safe(Placeholder::Vlan, "010")
        );
        assert!(
            safe(Placeholder::Ipv4, "192.0.2.5")
                && !safe(Placeholder::Ipv4, "192.0.2.5 255.255.255.0")
                && !safe(Placeholder::Ipv4, "0.0.0.0")
        );
        assert!(
            safe(Placeholder::Priority, "24576")
                && !safe(Placeholder::Priority, "100")
                && !safe(Placeholder::Priority, "65536")
        );
    }
}
