//! One device's part of a diagnosis: log in, identify, ask the playbook's
//! commands in order, keep what each one said.
//!
//! Every command goes through the same checks as `run_show_command`'s
//! (the collector's read-only allowlist and the refusals every platform
//! shares) and must be one of the playbook's own, which are read-only by
//! the playbook's validation. A command the device refuses is kept as its
//! answer: the playbook says whether that means "not checked". When the
//! session drops partway, what was asked is kept and the rest is said to be
//! unasked, with why.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_diagnose::model::Output;
use corelens_diagnose::playbook::{Depth, PathValues, Playbook};
use corelens_discover::dialect::{family_of, Family, VersionProbe};
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{connect_first_accepted, Credentials, SshOptions};
use corelens_discover::types::DeviceClass;

use crate::mcp::show;

pub const CONNECT: Duration = Duration::from_secs(10);
/// A ping or a traceroute takes longer than a show.
pub const COMMAND: Duration = Duration::from_secs(60);

/// The ntc platform a family's playbook is filed under.
pub fn ntc_platform(f: Family) -> Option<&'static str> {
    Some(match f {
        Family::CiscoIos => "cisco_ios",
        Family::CiscoNxOs => "cisco_nxos",
        Family::ArubaOsCx => "aruba_aoscx",
        Family::FortiOs => "fortinet",
        Family::PanOs => "paloalto_panos",
        Family::Junos => "juniper_junos",
        Family::CiscoAsa => "cisco_asa",
        _ => return None,
    })
}

/// The family a playbook's platform is: `ntc_platform` the other way.
pub fn family_for(platform: &str) -> Option<Family> {
    Some(match platform {
        "cisco_ios" => Family::CiscoIos,
        "cisco_nxos" => Family::CiscoNxOs,
        "aruba_aoscx" => Family::ArubaOsCx,
        "fortinet" => Family::FortiOs,
        "paloalto_panos" => Family::PanOs,
        "juniper_junos" => Family::Junos,
        "cisco_asa" => Family::CiscoAsa,
        _ => return None,
    })
}

/// What a device is, as an investigation limits its commands: a firewall by
/// its family, otherwise by the model its version banner names (only that
/// line: a switch's banner can name a wireless licence).
pub fn class_of(family: Family, version: &str) -> String {
    if matches!(family, Family::FortiOs | Family::PanOs | Family::CiscoAsa) {
        return "firewall".into();
    }
    let model = corelens_discover::crawl::platform_from_version(version);
    match corelens_discover::classify::classify(model.as_deref(), &[], None) {
        DeviceClass::Router => "router",
        DeviceClass::Switch => "switch",
        DeviceClass::Firewall => "firewall",
        DeviceClass::WirelessController => "wireless_controller",
        _ => "",
    }
    .into()
}

/// What one device came to.
#[derive(Debug, Default)]
pub struct Collected {
    pub platform: String,
    pub outputs: Vec<Output>,
    /// Why nothing was asked.
    pub unreachable: Option<String>,
    /// What the device is (`switch`, `router`, `firewall`,
    /// `wireless_controller`), when it was identified here; empty otherwise.
    pub class: String,
    /// What it was read through, where not its own command line.
    pub via: Option<String>,
}

/// Asks one device everything its playbook has for this depth.
#[allow(clippy::too_many_arguments)]
pub async fn collect(
    label: &str,
    address: &str,
    port: u16,
    logins: &[Credentials],
    store: Arc<Mutex<HostKeyStore>>,
    depth: Depth,
    path: Option<&PathValues>,
    // Commands already answered in an earlier stage of the run: not asked again.
    asked_before: &BTreeSet<String>,
    // The most commands this device may be asked over the whole run.
    budget: Option<usize>,
    // Only these commands of the depth's, by id, when given.
    only: Option<&BTreeSet<String>>,
    // The platform an earlier stage identified: not identified again.
    known: Option<&str>,
    // The specialists the run is focused on: only their commands are asked.
    specialists: Option<&[String]>,
    progress: &(dyn Fn(usize, usize, &str) + Send + Sync),
) -> Collected {
    let lib = corelens_diagnose::Library::embedded();
    let options = SshOptions {
        port,
        connect_timeout: CONNECT,
        command_timeout: COMMAND,
        prompt_wait: Some(show::PROMPT),
        ..SshOptions::default()
    };
    progress(0, 0, "logging in");
    let (mut session, which) =
        match connect_first_accepted(address, logins, options, store, None).await {
            Ok(s) => s,
            Err(e) => {
                return Collected {
                    unreachable: Some(show::explain(address, port, &e)),
                    ..Default::default()
                }
            }
        };
    // The answer that identified the device, and the spelling it answered.
    let mut version = String::new();
    let mut identified_by = "";
    let mut identified_ms = 0;
    let family = match known.and_then(family_for) {
        Some(f) => f,
        None => {
            // One spelling at a time, and only those worth asking of
            // what has answered so far.
            let mut probe = VersionProbe::new();
            while let Some(spelling) = probe.next_command() {
                probe.answered(session.run(spelling).await.unwrap_or_default());
            }
            if let Some(spelling) = probe.command() {
                identified_by = spelling;
                identified_ms = super::now_ms();
            }
            version = probe.into_banner();
            family_of(&version)
        }
    };
    let Some(platform) = ntc_platform(family) else {
        session.close().await;
        return Collected { unreachable: Some(format!("{label} ({address}) answered, but its platform is not one Corelens has a diagnose playbook for.")), ..Default::default() };
    };
    let class = if version.is_empty() {
        String::new()
    } else {
        class_of(family, &version)
    };
    let Some(pb) = lib.playbook(platform) else {
        session.close().await;
        return Collected {
            platform: platform.into(),
            unreachable: Some(format!("Corelens has no diagnose playbook for {platform}.")),
            ..Default::default()
        };
    };
    // The configuration commands need privilege where a platform has enable.
    if matches!(
        family,
        Family::CiscoIos | Family::CiscoNxOs | Family::CiscoAsa
    ) && !session.prompt.enabled
    {
        let enable = logins.get(which).and_then(|c| c.enable_password.clone());
        let _ = session.enable(enable.as_ref()).await;
    }
    let narrowed = specialists.map(|ids| lib.commands_for_specialists(pb, ids));
    let plan: Vec<(String, String)> =
        narrow(plan(pb, depth, path), asked_before, only, narrowed.as_ref());
    let (plan, over) = within_budget(plan, asked_before.len(), budget);
    let total = plan.len();
    let mut outputs = Vec::new();
    // A command two checks read is asked once; its answer keeps the time
    // it came.
    let mut asked: BTreeMap<String, (Result<String, String>, i64)> = BTreeMap::new();
    let mut ended: Option<String> = None;
    for (i, (id, line)) in plan.into_iter().enumerate() {
        progress(i, total, &line);
        let (answer, at_ms) = if let Some(why) = &ended {
            (
                Err(format!("not asked: the session ended before it ({why})")),
                0,
            )
        } else if let Some(a) = asked.get(&line) {
            a.clone()
        } else if !version.is_empty() && line.eq_ignore_ascii_case(identified_by) {
            // The answer that identified the device is this command's.
            (Ok(version.clone()), identified_ms)
        } else if let Err(why) = show::precheck(&line) {
            (Err(why), 0)
        } else {
            let a = session
                .run(&line)
                .await
                .map_err(|e| show::explain(address, port, &e));
            if let Err(e) = &a {
                ended = Some(e.clone());
            }
            let at_ms = if a.is_ok() { super::now_ms() } else { 0 };
            asked.insert(line.clone(), (a.clone(), at_ms));
            (a, at_ms)
        };
        let (text, error) = match answer {
            Ok(t) => (Some(t.replace("\r\n", "\n")), None),
            Err(e) => (None, Some(e)),
        };
        outputs.push(Output {
            command_id: id,
            command: line,
            text,
            error,
            at_ms,
        });
    }
    for (id, line) in over {
        outputs.push(Output {
            command_id: id,
            command: line,
            text: None,
            error: Some(format!(
                "not asked: over this run's budget of {} commands per device",
                budget.unwrap_or_default()
            )),
            at_ms: 0,
        });
    }
    progress(total, total, "done");
    session.close().await;
    Collected {
        platform: platform.into(),
        outputs,
        unreachable: None,
        class,
        via: None,
    }
}

/// The plan a stage sends: not what was answered before, and only the ids
/// asked for and the focused specialists' commands, in the playbook's order.
pub fn narrow(
    plan: Planned,
    asked_before: &BTreeSet<String>,
    only: Option<&BTreeSet<String>>,
    specialists: Option<&BTreeSet<String>>,
) -> Planned {
    plan.into_iter()
        .filter(|(id, line)| {
            !asked_before.contains(line)
                && only.is_none_or(|o| o.contains(id))
                && specialists.is_none_or(|n| n.contains(id))
        })
        .collect()
}

/// Commands as (check id, line), in the order they are sent.
pub type Planned = Vec<(String, String)>;

/// The commands that fit what is left of a device's budget, in the
/// playbook's order, and the ones that do not. A command two checks read
/// counts once.
pub fn within_budget(
    plan: Vec<(String, String)>,
    already: usize,
    budget: Option<usize>,
) -> (Planned, Planned) {
    let Some(budget) = budget else {
        return (plan, Vec::new());
    };
    let mut left = budget.saturating_sub(already);
    let mut lines: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let (mut keep, mut over) = (Vec::new(), Vec::new());
    for (id, line) in plan {
        if lines.contains(&line) {
            keep.push((id, line));
        } else if left > 0 {
            left -= 1;
            lines.insert(line.clone());
            keep.push((id, line));
        } else {
            over.push((id, line));
        }
    }
    (keep, over)
}

/// The commands, in order, as they are sent; a path command whose values
/// it cannot take is left out.
pub fn plan(pb: &Playbook, depth: Depth, path: Option<&PathValues>) -> Vec<(String, String)> {
    pb.commands_for(depth, path.is_some())
        .filter_map(|c| c.line(path).map(|l| (c.id.clone(), l)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn a_budget_keeps_the_playbook_s_first_commands_and_counts_a_shared_one_once() {
        let plan = p(&[
            ("a", "show one"),
            ("b", "show two"),
            ("b2", "show two"),
            ("c", "show three"),
            ("d", "show four"),
        ]);
        let (keep, over) = within_budget(plan.clone(), 0, Some(2));
        assert_eq!(
            keep,
            p(&[("a", "show one"), ("b", "show two"), ("b2", "show two")])
        );
        assert_eq!(over, p(&[("c", "show three"), ("d", "show four")]));
        // A later stage counts what the device already answered.
        let (keep, over) = within_budget(plan.clone(), 3, Some(4));
        assert_eq!(keep.len(), 1);
        assert_eq!(over.len(), 4);
        assert_eq!(
            within_budget(plan.clone(), 9, None).0,
            plan,
            "no budget, no limit"
        );
    }

    /// A stage asked for some ids sends those, in the playbook's order, and
    /// a budget still counts a line two of them share once.
    #[test]
    fn only_the_ids_asked_for_are_sent_in_the_playbook_s_order() {
        let lib = corelens_diagnose::Library::embedded();
        let ios = lib.playbook("cisco_ios").unwrap();
        let only: BTreeSet<String> = ["poe_budget", "aaa", "poe"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let none = BTreeSet::new();
        let planned = narrow(plan(ios, Depth::Full, None), &none, Some(&only), None);
        let ids: Vec<&str> = planned.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["poe", "poe_budget", "aaa"]);
        let (keep, over) = within_budget(planned.clone(), 0, Some(2));
        assert_eq!(
            (keep.len(), over.len()),
            (3, 0),
            "show power inline counts once"
        );
        let (keep, over) = within_budget(planned, 1, Some(2));
        assert_eq!((keep.len(), over), (2, p(&[("aaa", "show aaa servers")])));
        // An answered line is not asked again.
        let asked: BTreeSet<String> = ["show aaa servers".to_string()].into();
        assert_eq!(
            narrow(plan(ios, Depth::Full, None), &asked, Some(&only), None).len(),
            2
        );
    }

    /// Every family with a playbook is the family its platform names.
    #[test]
    fn a_platform_names_its_family_back() {
        let lib = corelens_diagnose::Library::embedded();
        for pb in lib.playbooks.iter().filter(|p| !p.reads_over_api()) {
            let f =
                family_for(&pb.platform).unwrap_or_else(|| panic!("{} has no family", pb.platform));
            assert_eq!(ntc_platform(f), Some(pb.platform.as_str()));
        }
        assert!(family_for("arista_eos").is_none());
    }

    /// The class comes from the model line, not the whole banner; a
    /// firewall from its family.
    #[test]
    fn a_device_s_class_comes_from_its_model() {
        let wlc = "Cisco IOS XE Software, Version 17.09.04a\ncisco C9800-40-K9 (X86) processor with 1234K bytes of memory.\n";
        assert_eq!(class_of(Family::CiscoIos, wlc), "wireless_controller");
        let switch = "Cisco IOS XE Software, Version 17.09.04a\nAIR License Level: AIR DNA Advantage\ncisco C9300-48P (X86) processor with 1234K bytes of memory.\n";
        assert_eq!(class_of(Family::CiscoIos, switch), "switch");
        assert_eq!(class_of(Family::FortiOs, ""), "firewall");
        assert_eq!(class_of(Family::CiscoIos, "nothing that names a model"), "");
    }
}
