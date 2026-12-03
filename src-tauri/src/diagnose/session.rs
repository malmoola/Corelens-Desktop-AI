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

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_diagnose::model::Output;
use corelens_diagnose::playbook::{Depth, PathValues, Playbook};
use corelens_discover::dialect::{family_of, identifies, Family, VERSION_COMMANDS};
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{connect_first_accepted, Credentials, SshOptions};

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

/// What one device came to.
#[derive(Debug, Default)]
pub struct Collected {
    pub platform: String,
    pub outputs: Vec<Output>,
    /// Why nothing was asked.
    pub unreachable: Option<String>,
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
    asked_before: &std::collections::BTreeSet<String>,
    // The most commands this device may be asked over the whole run.
    budget: Option<usize>,
    // The causes still open: only the commands that bear on them are asked.
    focus: Option<&[String]>,
    // The specialists the run is focused on: only their commands are asked.
    specialists: Option<&[String]>,
    progress: &(dyn Fn(usize, usize, &str) + Send + Sync),
) -> Collected {
    let lib = corelens_diagnose::Library::embedded();
    let options = SshOptions { port, connect_timeout: CONNECT, command_timeout: COMMAND, ..SshOptions::default() };
    progress(0, 0, "logging in");
    let (mut session, which) = match connect_first_accepted(address, logins, options, store, None).await {
        Ok(s) => s,
        Err(e) => return Collected { unreachable: Some(show::explain(address, port, &e)), ..Default::default() },
    };
    let mut version = String::new();
    for spelling in VERSION_COMMANDS {
        let out = session.run(spelling).await.unwrap_or_default();
        if identifies(&out) {
            version = out;
            break;
        }
    }
    let family = family_of(&version);
    let Some(platform) = ntc_platform(family) else {
        session.close().await;
        return Collected { unreachable: Some(format!("{label} ({address}) answered, but its platform is not one Corelens has a diagnose playbook for.")), ..Default::default() };
    };
    let Some(pb) = lib.playbook(platform) else {
        session.close().await;
        return Collected { platform: platform.into(), unreachable: Some(format!("Corelens has no diagnose playbook for {platform}.")), ..Default::default() };
    };
    // The configuration commands need privilege where a platform has enable.
    if matches!(family, Family::CiscoIos | Family::CiscoNxOs | Family::CiscoAsa) && !session.prompt.enabled {
        let enable = logins.get(which).and_then(|c| c.enable_password.clone());
        let _ = session.enable(enable.as_ref()).await;
    }
    let wanted = focus.map(|causes| lib.commands_for_causes(pb, causes));
    let narrowed = specialists.map(|ids| lib.commands_for_specialists(pb, ids));
    let plan: Vec<(String, String)> = plan(pb, depth, path)
        .into_iter()
        .filter(|(id, line)| !asked_before.contains(line) && wanted.as_ref().is_none_or(|w| w.contains(id)) && narrowed.as_ref().is_none_or(|n| n.contains(id)))
        .collect();
    let (plan, over) = within_budget(plan, asked_before.len(), budget);
    let total = plan.len();
    let mut outputs = Vec::new();
    // A command two checks read is asked once.
    let mut asked: BTreeMap<String, Result<String, String>> = BTreeMap::new();
    let mut ended: Option<String> = None;
    for (i, (id, line)) in plan.into_iter().enumerate() {
        progress(i, total, &line);
        let answer = if let Some(why) = &ended {
            Err(format!("not asked: the session ended before it ({why})"))
        } else if let Some(a) = asked.get(&line) {
            a.clone()
        } else if line.eq_ignore_ascii_case("show version") && !version.is_empty() {
            Ok(version.clone())
        } else if let Err(why) = show::precheck(&line) {
            Err(why)
        } else {
            let a = session.run(&line).await.map_err(|e| show::explain(address, port, &e));
            if let Err(e) = &a {
                ended = Some(e.clone());
            }
            asked.insert(line.clone(), a.clone());
            a
        };
        let (text, error) = match answer {
            Ok(t) => (Some(t.replace("\r\n", "\n")), None),
            Err(e) => (None, Some(e)),
        };
        outputs.push(Output { command_id: id, command: line, text, error });
    }
    for (id, line) in over {
        outputs.push(Output { command_id: id, command: line, text: None, error: Some(format!("not asked: over this run's budget of {} commands per device", budget.unwrap_or_default())) });
    }
    progress(total, total, "done");
    session.close().await;
    Collected { platform: platform.into(), outputs, unreachable: None }
}

/// Commands as (check id, line), in the order they are sent.
pub type Planned = Vec<(String, String)>;

/// The commands that fit what is left of a device's budget, in the
/// playbook's order, and the ones that do not. A command two checks read
/// counts once.
pub fn within_budget(plan: Vec<(String, String)>, already: usize, budget: Option<usize>) -> (Planned, Planned) {
    let Some(budget) = budget else { return (plan, Vec::new()) };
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
    pb.commands_for(depth, path.is_some()).filter_map(|c| c.line(path).map(|l| (c.id.clone(), l))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn a_budget_keeps_the_playbook_s_first_commands_and_counts_a_shared_one_once() {
        let plan = p(&[("a", "show one"), ("b", "show two"), ("b2", "show two"), ("c", "show three"), ("d", "show four")]);
        let (keep, over) = within_budget(plan.clone(), 0, Some(2));
        assert_eq!(keep, p(&[("a", "show one"), ("b", "show two"), ("b2", "show two")]));
        assert_eq!(over, p(&[("c", "show three"), ("d", "show four")]));
        // A later stage counts what the device already answered.
        let (keep, over) = within_budget(plan.clone(), 3, Some(4));
        assert_eq!(keep.len(), 1);
        assert_eq!(over.len(), 4);
        assert_eq!(within_budget(plan.clone(), 9, None).0, plan, "no budget, no limit");
    }
}
