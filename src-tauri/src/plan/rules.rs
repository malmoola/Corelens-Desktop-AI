//! What a plan may hold, and how far a repair may go.
//!
//! The engineer approves the exact lines, so these rules are not what makes
//! a change right. They keep out what must never be on a card to be
//! approved by mistake: a delete, the account that is the way back in, the
//! way the device is managed, and anything whose text does not show what
//! it sets. And they hold what the assistant writes *after*
//! the approval to what was approved.

use std::collections::BTreeSet;

use crate::mcp::changes::secret_lines::SLOT;

use super::model::{Step, StepKind};

/// The most steps one plan holds, and the most repairs one approval covers.
pub const MOST_STEPS: usize = 60;
pub const MOST_REPAIRS: usize = 5;

/// Why a line for a network device is not one a plan may hold: a delete, the
/// local admin account, the way the device is managed. What else it can do
/// is judged by the change it is made as. `in_table`: the line stands inside
/// a FortiOS `config` block, where `edit` names an entry.
pub fn network_refusal(text: &str, in_table: bool) -> Option<String> {
    let bare = text.to_ascii_lowercase().replace(['"', '\''], "");
    let w: Vec<&str> = bare.split_whitespace().collect();
    let first = w.first().copied().unwrap_or_default();
    let deletes = matches!(
        first,
        "delete" | "erase" | "format" | "purge" | "unset" | "default"
    ) || (matches!(first, "no" | "undo") && w.get(1) != Some(&"shutdown"));
    if deletes {
        return Some("a plan deletes nothing: disable the rule or leave the object unused, and let the engineer delete it by hand".into());
    }
    // Where `edit` moves to a branch, the lines after it no longer say
    // what they set. FortiOS's `edit` names an entry of its table.
    if matches!(first, "up" | "top") || (first == "edit" && !in_table) {
        return Some("it moves to another branch of the configuration, so the lines after it would not show what they set: write each line whole".into());
    }
    let follows =
        |a: &[&str], b: &[&str]| w.windows(2).any(|p| a.contains(&p[0]) && b.contains(&p[1]));
    if follows(&["users", "username", "user", "edit"], &["admin"]) {
        return Some("it touches the local admin account, which is the way back in".into());
    }
    let has = |a: &str| w.contains(&a);
    let system = follows(&["deviceconfig"], &["system"]);
    if system
        && [
            "permitted-ip",
            "service",
            "ip-address",
            "netmask",
            "default-gateway",
            "type",
        ]
        .iter()
        .any(|x| has(x))
    {
        return Some("it touches the way the firewall is managed: its address, its services or who may reach them".into());
    }
    let managed = has("interface-management-profile")
        || first == "management-access"
        || follows(
            &["set"],
            &["allowaccess", "trusthost1", "admin-sport", "admin-ssh-port"],
        )
        || (first == "ip" && matches!(w.get(1), Some(&"ssh" | &"http")))
        || (first == "line" && matches!(w.get(1), Some(&"vty" | &"con")))
        || first == "transport";
    managed
        .then(|| "it touches the way the device is managed: the engineer does that by hand".into())
}

/// What a plan with a step for a Windows server is answered.
pub const NO_WINDOWS: &str = "This version of Corelens does not work on Windows servers, and this plan has a step for one. Nothing was proposed. Tell the engineer that those steps are done by hand, and propose the steps for the network devices as a plan of their own if the engineer wants that.";

/// Whether the steps as they were given, before they are read, hold one for
/// a Windows server: such a plan is refused whole, never run without it.
pub fn for_windows(steps: Option<&serde_json::Value>) -> bool {
    steps
        .and_then(serde_json::Value::as_array)
        .is_some_and(|all| {
            all.iter().any(|s| {
                s.get("kind")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|k| k.trim().eq_ignore_ascii_case("windows"))
            })
        })
}

/// Whether a line is for a Windows server: a cmdlet, or a program that only
/// Windows has.
pub fn for_a_windows_server(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or_default();
    let cmdlet = first.split_once('-').is_some_and(|(verb, noun)| {
        verb.len() > 2
            && verb.starts_with(|c: char| c.is_ascii_uppercase())
            && noun.starts_with(|c: char| c.is_ascii_uppercase())
            && [verb, noun]
                .iter()
                .all(|w| w.chars().all(|c| c.is_ascii_alphanumeric()))
    });
    cmdlet
        || matches!(
            first.to_ascii_lowercase().as_str(),
            "certutil" | "certreq" | "gpupdate" | "gpresult" | "netsh" | "w32tm"
        )
}

/// Whether a step is one for a Windows server whatever kind it is given
/// as: a line of it, or of its check, is one only such a server takes.
pub fn step_for_windows(s: &Step) -> bool {
    s.commands
        .iter()
        .chain(&s.check)
        .any(|l| for_a_windows_server(l))
}

/// The most mistakes told at once.
const MOST_TOLD: usize = 12;

/// Checks a plan's steps. What is wrong is said by its step, and of every
/// step at once: a model on the engineer's own computer takes a minute and
/// more for each time it is asked to correct one.
///
/// `earlier` are the steps already done, for a repair: what they kept is
/// there to be used.
pub fn check(steps: &[Step], earlier: &[Step]) -> Result<(), String> {
    if steps.is_empty() {
        return Err("a plan needs at least one step".into());
    }
    // Refused whole and in the same words as a step named for one: the
    // steps for the network devices are not proposed without it.
    if steps.iter().any(step_for_windows) {
        return Err(NO_WINDOWS.into());
    }
    if steps.len() > MOST_STEPS {
        return Err(format!(
            "{} steps is more than one plan holds ({MOST_STEPS}): split the job",
            steps.len()
        ));
    }
    let mut saved: BTreeSet<&str> = earlier
        .iter()
        .map(|s| s.save_as.trim())
        .filter(|n| !n.is_empty())
        .collect();
    let mut wrong: Vec<String> = Vec::new();
    for (n, s) in steps.iter().enumerate() {
        if let Err(why) = check_step(n, s, &mut saved) {
            wrong.push(why);
        }
    }
    told_together(wrong)
}

/// Whether a repair can stand for a failed step whose own check could not
/// tell: one with no check, or with nothing it has to show. Only where the
/// repair holds that very step again, on that device; never by reading, or
/// by another step that passes.
pub(super) fn puts_right(failed: &Step, repair: &[Step]) -> Result<(), String> {
    let tells = !failed.check.is_empty() && failed.expect.iter().any(|e| !e.trim().is_empty());
    let again = repair.iter().any(|s| {
        s.kind == failed.kind
            && s.device.trim().eq_ignore_ascii_case(failed.device.trim())
            && s.commands == failed.commands
            && s.save_as == failed.save_as
    });
    if tells || again || failed.kind == StepKind::Check {
        return Ok(());
    }
    Err(format!("the failed step ({}) has no check that says what it must show, so the repair has to hold that step again, line for line, after what puts its cause right; where that line can never pass, propose a new plan for what is left", failed.title.trim()))
}

/// Every mistake in one answer, or none.
pub(super) fn told_together(mut wrong: Vec<String>) -> Result<(), String> {
    let more = wrong.len().saturating_sub(MOST_TOLD);
    wrong.truncate(MOST_TOLD);
    match (wrong.as_slice(), more) {
        ([], _) => Ok(()),
        ([one], 0) => Err(one.clone()),
        (all, 0) => Err(all.join("; and ")),
        (all, more) => Err(format!("{}; and {more} more", all.join("; and "))),
    }
}

fn check_step<'a>(n: usize, s: &'a Step, saved: &mut BTreeSet<&'a str>) -> Result<(), String> {
    let at = |why: String| format!("step {} ({}): {why}", n + 1, s.title.trim());
    for (what, text) in [
        ("target, the device,", &s.device),
        ("title", &s.title),
        ("source, the document and section it comes from,", &s.source),
    ] {
        if text.trim().is_empty() {
            return Err(at(format!("give its {what} as well")));
        }
    }
    if s.kind == StepKind::Check {
        if !s.commands.is_empty() {
            return Err(at(
                "a check changes nothing: put its commands in check".into()
            ));
        }
        if s.check.is_empty() {
            return Err(at("a check needs the commands that read".into()));
        }
    } else if s.commands.iter().all(|c| c.trim().is_empty()) {
        return Err(at("it has no commands".into()));
    }
    if s.commands.iter().any(|c| c.contains('\n')) {
        return Err(at("give one command per entry, each on one line".into()));
    }
    match s.kind {
        StepKind::Config | StepKind::Command => {
            if s.kind == StepKind::Config
                && (s.check.is_empty() || s.expect.iter().all(|e| e.trim().is_empty()))
            {
                return Err(at("give check, a command that shows the change, and expect, the text it then prints".into()));
            }
            let mut tables = 0usize;
            for c in &s.commands {
                if let Some(why) = network_refusal(c, tables > 0) {
                    return Err(at(format!("`{}` was refused: {why}", c.trim())));
                }
                match c.split_whitespace().next() {
                    Some("config") => tables += 1,
                    Some("end") => tables = tables.saturating_sub(1),
                    _ => {}
                }
            }
        }
        StepKind::Certificate => {
            let [line] = s.commands.as_slice() else {
                return Err(at("a certificate step is one line".into()));
            };
            let act = super::certificate::read(line).map_err(at)?;
            let asks = matches!(act, super::certificate::Act::Request { .. });
            if asks == s.save_as.trim().is_empty() {
                return Err(at("a step that makes a request keeps it with save_as, for the authority to sign; one that imports keeps nothing".into()));
            }
        }
        StepKind::Check => {}
    }
    if s.commands
        .iter()
        .flat_map(|c| secrets(c))
        .any(|n| !is_name(n))
    {
        return Err(at("name each secret, <secret-typed-at-approval:NAME>: the same name wherever the same secret goes".into()));
    }
    if s.check.iter().any(|c| !secrets(c).is_empty()) {
        return Err(at(
            "a secret is typed for the step's own lines, not for its check".into(),
        ));
    }
    if matches!(s.kind, StepKind::Config | StepKind::Command)
        && s.commands.iter().any(|c| !handed(c).is_empty())
    {
        return Err(at("a firewall takes a certificate in a step of kind certificate: import certificate NAME from <from:SAVED>".into()));
    }
    for c in &s.commands {
        for name in handed(c) {
            if !saved.contains(name) {
                return Err(at(format!(
                    "it uses <from:{name}>, and no step before it saves that: give the step that prints the certificate save_as {name:?}"
                )));
            }
        }
    }
    let name = s.save_as.trim();
    if !name.is_empty() {
        if !is_name(name) {
            return Err(at(
                "save_as is a short name of letters, digits and hyphens".into()
            ));
        }
        saved.insert(name);
    }
    Ok(())
}

pub(super) fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// The names between `open` and `>` in a line.
fn marked<'a>(line: &'a str, open: &str) -> Vec<&'a str> {
    line.match_indices(open)
        .filter_map(|(at, _)| {
            let rest = &line[at + open.len()..];
            rest.find('>').map(|end| rest[..end].trim())
        })
        .collect()
}

/// The certificates a line takes from earlier steps (`<from:NAME>`).
pub fn handed(line: &str) -> Vec<&str> {
    marked(line, "<from:")
}

/// The secrets a line waits for: each one's name, empty for a slot that
/// has none (`<secret-typed-at-approval>`, `<secret-typed-at-approval:NAME>`).
pub fn secrets(line: &str) -> Vec<&str> {
    let open = SLOT.trim_end_matches('>');
    marked(line, open)
        .into_iter()
        .map(|n| n.trim_start_matches(':').trim())
        .collect()
}

/// Whether a repair written after the approval is covered by it: it only
/// reads, or it is a step of the plan again, line for line, on the same
/// device.
///
/// The engineer saw the plan and would not see the repair before it runs. A
/// line that differs in a word can mean something else altogether, and no
/// rule here can tell which: such a repair waits on the plan's card for the
/// engineer's approval, which is one click.
pub fn covered(approved: &[Step], repair: &Step) -> bool {
    let same = |a: &[String], b: &[String]| {
        let lines = |l: &[String]| -> Vec<String> {
            l.iter()
                .map(|x| x.trim_end().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        };
        lines(a) == lines(b)
    };
    // It would replace what another step takes.
    let name = repair.save_as.trim();
    if !name.is_empty() && approved.iter().any(|s| s.save_as.trim() == name) {
        return false;
    }
    let mut on = approved
        .iter()
        .filter(|s| s.device.eq_ignore_ascii_case(&repair.device));
    if repair.kind == StepKind::Check {
        return on.next().is_some();
    }
    on.any(|s| s.kind == repair.kind && same(&s.commands, &repair.commands))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(kind: StepKind, device: &str, commands: &[&str]) -> Step {
        Step {
            device: device.into(),
            title: "A step".into(),
            part: String::new(),
            kind,
            commands: commands.iter().map(|c| c.to_string()).collect(),
            check: match kind {
                StepKind::Config => vec!["show config running".into()],
                _ => Vec::new(),
            },
            expect: vec!["a text".into()],
            source: "guide.md, Step 1".into(),
            save_as: String::new(),
        }
    }

    #[test]
    fn what_must_never_be_approved_by_mistake_is_refused() {
        assert!(network_refusal("delete shared admin-role x", false).is_some());
        assert!(network_refusal("set shared admin-role x", false).is_none());
        for line in [
            "set mgt-config users admin password x",
            "set deviceconfig system permitted-ip 192.0.2.0/24",
            "set deviceconfig system service disable-ssh yes",
            "edit mgt-config users",
            "edit deviceconfig",
            "top",
            "no ip access-list extended X",
            "default interface Gi1/0/1",
            "line vty 0 4",
            "set allowaccess ping",
        ] {
            assert!(network_refusal(line, false).is_some(), "{line}");
        }
        for line in [
            "set mgt-config users netadmin permissions role-based superuser yes",
            "set deviceconfig system authentication-profile AD-Admins",
            " no shutdown",
            "edit 5",
            "edit \"Allow LDAPS\"",
        ] {
            assert!(network_refusal(line, true).is_none(), "{line}");
        }
    }

    /// A step for a Windows server is told by its lines, whatever kind it
    /// is given as, and no line of a network device is taken for one.
    #[test]
    fn a_step_for_a_windows_server_is_told_by_its_lines() {
        for line in [
            "Get-Example -Name x",
            "certutil -dump",
            "netsh example show",
        ] {
            assert!(for_a_windows_server(line), "{line}");
            for kind in [StepKind::Command, StepKind::Config] {
                let s = step(kind, "SRV-1", &[line]);
                assert_eq!(check(&[s], &[]), Err(NO_WINDOWS.to_string()), "{line}");
            }
            let mut read = step(StepKind::Check, "SRV-1", &[]);
            read.check = vec![line.into()];
            let network = step(
                StepKind::Config,
                "FW-1",
                &["set address x ip-netmask 192.0.2.1"],
            );
            assert_eq!(check(&[network, read], &[]), Err(NO_WINDOWS.to_string()));
        }
        for line in [
            "show version",
            "show config running",
            "show interfaces status",
            "set address x ip-netmask 192.0.2.1",
            "set shared admin-role fw-admins description x",
            "set shared server-profile ldap AD-Servers base x",
            "interface Gi1/0/24",
            "interface Port-channel1",
            " description E2E-FIXTURE",
            " no shutdown",
            "get system status",
            "edit \"Allow-LDAPS\"",
            "request license fetch",
            "request certificate Fwd-Trust common-name \"Example Trust CA\" ca",
            "import certificate Fwd-Trust from <from:signed>",
            "username bob secret <secret-typed-at-approval:x>",
            "snmp-server community example RO",
            "systemctl restart example",
            "uname -a",
        ] {
            assert!(!for_a_windows_server(line), "{line}");
        }
    }

    #[test]
    fn a_plan_is_checked_step_by_step() {
        let good = step(
            StepKind::Config,
            "FW-1",
            &["set address x ip-netmask 192.0.2.1"],
        );
        assert_eq!(check(std::slice::from_ref(&good), &[]), Ok(()));
        assert!(check(&[], &[]).is_err());
        let mut no_check = good.clone();
        no_check.check.clear();
        assert!(check(&[no_check.clone()], &[])
            .unwrap_err()
            .contains("give check"));
        // Every step's mistake at once.
        let mut second = no_check.clone();
        second.title = "Another".into();
        let both = check(&[no_check, second], &[]).unwrap_err();
        assert!(
            both.contains("step 1") && both.contains("step 2 (Another)"),
            "{both}"
        );
        let mut no_source = good.clone();
        no_source.source = " ".into();
        assert!(check(&[no_source], &[]).unwrap_err().contains("source"));
        // A certificate is used after the step that saves it, not before.
        let mut uses = step(
            StepKind::Certificate,
            "FW-1",
            &["import certificate A from <from:signed>"],
        );
        uses.check.clear();
        let mut saves = step(StepKind::Check, "FW-2", &[]);
        saves.check = vec!["show config running".into()];
        saves.save_as = "signed".into();
        assert!(check(&[uses.clone(), saves.clone()], &[])
            .unwrap_err()
            .contains("save_as"));
        assert_eq!(check(&[saves, uses], &[]), Ok(()));
    }

    #[test]
    fn a_line_names_the_secrets_and_certificates_it_waits_for() {
        assert_eq!(secrets("x <secret-typed-at-approval> y"), [""]);
        assert_eq!(
            secrets("a <secret-typed-at-approval:ldap> b <secret-typed-at-approval:radius>"),
            ["ldap", "radius"]
        );
        assert!(secrets("nothing").is_empty());
        assert_eq!(handed("public-key <from:signed>"), ["signed"]);
    }

    /// After the approval only what was approved runs without asking: a step
    /// again as it was, or a read. One word else is a new approval.
    #[test]
    fn a_repair_is_covered_only_line_for_line() {
        let add = "set shared admin-role fw-admins description x";
        let ports = [
            "interface Gi1/0/1",
            "shutdown",
            "interface Gi1/0/2",
            "description uplink",
        ];
        let approved = [
            step(StepKind::Config, "FW-1", &[add]),
            step(StepKind::Config, "RTR-1", &ports),
        ];
        let fw = |l: &str| step(StepKind::Config, "FW-1", &[l]);
        assert!(covered(&approved, &fw(add)));
        assert!(covered(&approved, &step(StepKind::Config, "rtr-1", &ports)));
        assert!(covered(&approved, &step(StepKind::Check, "FW-1", &[])));
        for no in [
            fw("set shared admin-role superuser description x"),
            fw("set shared admin-role fw-admins description y"),
            fw("set shared admin-role fw-admins description x y"),
            step(StepKind::Config, "FW-2", &[add]),
            step(
                StepKind::Config,
                "RTR-1",
                &["interface Gi1/0/2", "shutdown"],
            ),
            step(StepKind::Command, "RTR-1", &ports),
            step(StepKind::Check, "FW-9", &[]),
        ] {
            assert!(!covered(&approved, &no), "{no:?}");
        }
    }

    #[test]
    fn a_failed_step_with_no_check_is_not_put_right_by_reading() {
        let mut put = step(
            StepKind::Certificate,
            "FW-1",
            &["import certificate A from <from:signed>"],
        );
        put.check.clear();
        let mut look = step(StepKind::Check, "FW-1", &[]);
        look.check = vec!["show jobs all".into()];
        assert!(puts_right(&put, std::slice::from_ref(&look)).is_err());
        assert_eq!(puts_right(&put, &[look.clone(), put.clone()]), Ok(()));
        let mut restart = step(StepKind::Command, "FW-1", &["request license fetch"]);
        restart.check.clear();
        assert!(puts_right(&restart, std::slice::from_ref(&look)).is_err());
        // Another step that passes says nothing of it, nor does the same
        // line on another firewall.
        let mut other = step(StepKind::Config, "FW-1", &["set address x fqdn a.example"]);
        other.check = vec!["show config running".into()];
        assert!(puts_right(&restart, std::slice::from_ref(&other)).is_err());
        let mut elsewhere = restart.clone();
        elsewhere.device = "FW-2".into();
        assert!(puts_right(&restart, &[elsewhere]).is_err());
        assert_eq!(puts_right(&restart, std::slice::from_ref(&restart)), Ok(()));
        // A check with nothing it has to show passes whatever it reads.
        let mut vague = put.clone();
        vague.check = vec!["show clock".into()];
        vague.expect.clear();
        assert!(puts_right(&vague, std::slice::from_ref(&look)).is_err());
        vague.expect = vec!["A".into()];
        assert_eq!(puts_right(&vague, std::slice::from_ref(&look)), Ok(()));
        // What an earlier step kept is there for a repair.
        let mut uses = put.clone();
        uses.check.clear();
        let mut kept = look.clone();
        kept.save_as = "signed".into();
        assert!(check(std::slice::from_ref(&uses), &[]).is_err());
        assert_eq!(check(&[uses], &[kept]), Ok(()));
    }
}
