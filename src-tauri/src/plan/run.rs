//! Carrying an approved plan out: its steps in order, one at a time, with
//! no question on the way.
//!
//! A network step is made as an ordinary change, proposed and decided here
//! under the plan's approval: its snapshot, checks, rollback and record are
//! the ones every change has. It is let through only where the lines the
//! change would type are the plan's own, and nothing about them could cut
//! the device off that the card did not show. A Windows step reads its
//! check, runs its lines, and reads its check again. The first step that
//! fails stops the plan.

use crate::windows::way::{Over, Way};
use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{json, Value};
use zeroize::Zeroizing;

use super::model::{Plan, PlanStatus, Slot, Step, StepKind, StepRecord, StepStatus};
use super::{certificate, fill, keep, rules, PlanHub};
use crate::mcp::changes::decide::Extras;
use crate::mcp::changes::rollback;
use crate::mcp::changes::secret_lines::SLOT;
use crate::mcp::changes::{self, Change, SlotValue, TargetStatus};
use crate::mcp::{self, ledger, redact, Host, Source};
use crate::vault_commands::db_err;

/// How long one command of a Windows step may take.
const WINDOWS_COMMAND: Duration = Duration::from_secs(600);

pub type Typed = BTreeMap<String, Zeroizing<String>>;

/// The secrets the engineer types for these steps, each once.
pub fn slots(steps: &[&Step]) -> Vec<Slot> {
    let mut out: Vec<Slot> = Vec::new();
    for (n, s) in steps.iter().enumerate() {
        for line in &s.commands {
            for name in rules::secrets(line) {
                let name = name.to_string();
                match out.iter_mut().find(|o| o.name == name) {
                    Some(o) if !o.steps.contains(&(n + 1)) => o.steps.push(n + 1),
                    Some(_) => {}
                    None => out.push(Slot {
                        name,
                        steps: vec![n + 1],
                        label: line.trim().to_string(),
                    }),
                }
            }
        }
    }
    out
}

/// Whether the reads of a step on `device` are PowerShell: a step of the
/// plan changes it as a Windows server, or the login saved on it is one
/// for Windows servers. How a device is drawn says nothing of it: a server
/// reached over SSH is drawn the same.
fn on_windows(p: &Plan, device: &str, line: &str) -> bool {
    let steps: Vec<&Step> = p.steps.iter().map(|s| &s.step).collect();
    reads_powershell(&steps, device, line)
}

/// [`on_windows`] for steps that are no plan yet: a check `line` for
/// `device` is PowerShell where a step of the plan changes that device as
/// a Windows server, or where the line itself is one only a Windows server
/// takes. Neither how the device is drawn nor how its login is written
/// says so: a Linux server and a firewall can have a domain account.
pub fn reads_powershell(steps: &[&Step], device: &str, line: &str) -> bool {
    steps
        .iter()
        .any(|s| s.kind == StepKind::Windows && s.device.trim().eq_ignore_ascii_case(device.trim()))
        || rules::for_a_windows_server(line)
}

/// Between two tries.
const PAUSE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

/// What a step ends with where the engineer stopped the plan before
/// anything of it was sent.
const STOPPED: &str = "Stopped by the engineer before the next step.";

/// Whether a device is only away for now: it took the login and was too
/// busy to show a prompt, or it answers nothing after this plan has sent it
/// something. Only where it has one login: with several, a try can begin
/// with one the device refuses, and trying again would lock that account.
fn away(host: &Host<'_>, p: &Plan, device: &str, why: &str) -> bool {
    let touched = || {
        p.steps
            .iter()
            .any(|s| s.sent && s.step.device.trim().eq_ignore_ascii_case(device.trim()))
    };
    (mcp::show::no_prompt_came(why) || (mcp::show::nothing_answered(why) && touched()))
        && mcp::login_for(host.state, &p.project_id, device, host.ssh_port)
            .is_ok_and(|l| l.chain.len() == 1)
}

/// A read of a network device, asked again while nothing answers there,
/// where it is [`away`].
pub(super) async fn shown(
    host: &Host<'_>,
    hub: &PlanHub,
    p: &Plan,
    device: &str,
    args: &Value,
) -> Result<String, String> {
    let until = tokio::time::Instant::now() + crate::device_wait::away();
    loop {
        let said = Box::pin(mcp::run_show(host, &p.project_id, args))
            .await
            .result;
        match &said {
            Err(why)
                if away(host, p, device, why)
                    && !hub.stopping(&p.id)
                    && tokio::time::Instant::now() < until =>
            {
                tokio::time::sleep(PAUSE).await;
            }
            _ => return said,
        }
    }
}

/// The SSH port the plan's approval holds a step for the Windows server
/// `device` to: the one its card showed. A plan recorded before servers
/// were reached over SSH names another way in on its steps, and one
/// recorded since names the port: a step that was approved for anything
/// else is not sent over SSH on the strength of that approval.
fn approved_way(p: &Plan, device: &str) -> Result<Way, String> {
    let to_server = |r: &&StepRecord| {
        r.step.device.trim().eq_ignore_ascii_case(device.trim())
            && (r.step.kind == StepKind::Windows || !r.transport.is_empty())
    };
    let mut way: Option<Way> = None;
    for r in p.steps.iter().filter(to_server) {
        let Some(over) = Over::of(&r.transport) else {
            return Err(format!(
                "Nothing was sent to {}. This plan was approved for another way of reaching the server ({}): the approval does not cover how it is reached now. Propose the plan again and approve the new card.",
                device.trim(),
                if r.transport.is_empty() { "none was recorded" } else { r.transport.as_str() }
            ));
        };
        let this = Way {
            over,
            port: r.ssh_port,
        };
        if r.ssh_port == 0 || way.is_some_and(|w| w != this) {
            return Err(format!(
                "Nothing was sent to {}. This plan's card did not show one SSH port for the server, so its approval does not say where its steps go. Propose the plan again and approve the new card.",
                device.trim()
            ));
        }
        way = Some(this);
    }
    way.ok_or_else(|| {
        format!(
            "Nothing was sent to {}. No step of this plan was approved as one for a Windows server. Propose the plan again and approve the new card.",
            device.trim()
        )
    })
}

/// Runs the step's checks and gives back what they printed, each under its
/// command.
async fn read(host: &Host<'_>, hub: &PlanHub, p: &Plan, s: &Step) -> Result<String, String> {
    let mut out = String::new();
    for command in &s.check {
        let mut args = json!({ "target": s.device, "command": command });
        let said = if on_windows(p, &s.device, command) {
            if !s.login.trim().is_empty() {
                args["login"] = json!(s.login.trim());
            }
            match approved_way(p, &s.device) {
                Ok(way) => {
                    crate::windows::read_at(host, &p.project_id, &args, Some(way))
                        .await
                        .result
                }
                Err(why) => Err(why),
            }
        } else {
            shown(host, hub, p, &s.device, &args).await
        };
        let said =
            said.map_err(|e| format!("the check `{}` did not answer: {e}", command.trim()))?;
        out.push_str(&format!("> {}\n{}\n", command.trim(), said.trim_end()));
    }
    Ok(out)
}

/// What the checks of steps made as one change printed, by device, login and
/// commands: one state, read once, since a login to a small firewall can
/// take minutes.
type Seen = BTreeMap<(String, String, Vec<String>), Result<String, String>>;

/// [`read`], or what the same checks have printed for the same state.
async fn read_once(
    host: &Host<'_>,
    hub: &PlanHub,
    p: &Plan,
    s: &Step,
    seen: &mut Seen,
) -> Result<String, String> {
    let key = (
        s.device.trim().to_lowercase(),
        s.login.trim().to_string(),
        s.check.clone(),
    );
    if let Some(said) = seen.get(&key) {
        return said.clone();
    }
    let said = read(host, hub, p, s).await;
    seen.insert(key, said.clone());
    said
}

fn plain(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The texts of `expect` that `printed` does not hold, spacing and case
/// aside. The commands themselves, which hold what they ask for, are not
/// looked at.
pub fn missing<'a>(expect: &'a [String], printed: &str) -> Vec<&'a str> {
    let answers: String = printed
        .lines()
        .filter(|l| !l.starts_with("> "))
        .collect::<Vec<_>>()
        .join("\n");
    let answers = plain(&answers);
    expect
        .iter()
        .map(|e| e.trim())
        .filter(|e| !e.is_empty() && !answers.contains(&plain(e)))
        .collect()
}

/// Whether every line a change would type is one of the plan's own, in the
/// plan's order.
pub fn as_approved(typed: &[String], approved: &[String]) -> bool {
    let mut left = approved.iter().map(|a| a.trim());
    typed.iter().all(|t| left.any(|a| a == t.trim()))
}

/// Decides, under the plan's approval, the change made for step `n`.
fn approve(
    host: &Host<'_>,
    hub: &changes::ChangeHub,
    id: &str,
    lines: &[String],
    warned: &[String],
    names: &[String],
    typed: &Typed,
) -> Result<(), String> {
    let c = change(host, id)?;
    let [t] = c.targets.as_slice() else {
        return Err("the change is not for one device".into());
    };
    if !as_approved(&t.commands, lines) {
        return Err("the lines Corelens would type are not the ones approved".into());
    }
    if let Some(b) = t
        .assessment
        .hard_blocks
        .iter()
        .find(|b| !warned.iter().any(|w| w.trim() == b.command.trim()))
    {
        return Err(format!(
            "`{}` {}, which the plan's card did not show. It needs an approval of its own: propose it with propose_config_change",
            b.command.trim(),
            b.risk
        ));
    }
    if t.irreversible() {
        return Err("Corelens cannot undo this change on this device, which the plan's card did not say. It needs an approval of its own: propose it with propose_config_change".into());
    }
    if t.secret_slots.len() != names.len() {
        return Err("the lines that wait for a secret are not the ones approved".into());
    }
    let values = t
        .secret_slots
        .iter()
        .zip(names)
        .map(|(line, name)| {
            typed
                .get(name)
                .map(|v| SlotValue {
                    seq: t.seq,
                    line: *line,
                    value: v.clone(),
                })
                .ok_or_else(|| format!("the secret {name} is no longer held"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    changes::decide_with_request(
        host.state,
        hub,
        id,
        vec![t.seq],
        std::slice::from_ref(&t.device),
        Some(format!("Approved with {}", host.source.describe())),
        None,
        Extras {
            values,
            accepted: Vec::new(),
        },
    )
}

fn change(host: &Host<'_>, id: &str) -> Result<Change, String> {
    let conn = host.state.db.lock().map_err(db_err)?;
    changes::store::get(&conn, id)
        .map_err(db_err)?
        .ok_or_else(|| "the change was not kept".to_string())
}

/// Waits for `proposing` to end, deciding the change `id` as soon as it
/// waits for a decision. What stopped the decision, if anything did.
async fn decided<T>(
    hub: &changes::ChangeHub,
    id: &str,
    proposing: impl std::future::Future<Output = T>,
    decide: impl Fn() -> Result<(), String>,
) -> (T, Option<String>) {
    tokio::pin!(proposing);
    let mut asked = false;
    let mut refused = None;
    loop {
        tokio::select! {
            done = &mut proposing => return (done, refused),
            _ = tokio::time::sleep(Duration::from_millis(40)), if !asked => {
                if hub.is_waiting(id) {
                    asked = true;
                    if let Err(why) = decide() {
                        let _ = hub.decide(id, changes::Decision::Deny(why.clone()));
                        refused = Some(why);
                    }
                }
            }
        }
    }
}

/// Makes network steps `at` (one after another on one device) as one
/// change, under `id`: what it said, and whether every line took.
async fn as_change(
    host: &Host<'_>,
    p: &Plan,
    at: &[usize],
    typed: &Typed,
    id: &str,
) -> Result<String, String> {
    let hub = host.changes.ok_or("changes are not available from here")?;
    let first = &p.steps[at[0]].step;
    let mut lines: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut warned: Vec<String> = Vec::new();
    for n in at {
        let s = &p.steps[*n];
        warned.extend(s.warnings.iter().map(|b| unnamed(&b.command)));
        for line in &s.step.commands {
            names.extend(rules::secrets(line).into_iter().map(str::to_string));
            lines.push(unnamed(line));
        }
    }
    let titles: Vec<&str> = at.iter().map(|n| p.steps[*n].step.title.trim()).collect();
    let reason = format!(
        "{}: {} (from {})",
        p.title.trim(),
        titles.join("; "),
        first.source.trim()
    );
    let mut args = json!({ "target": first.device, "commands": lines, "reason": reason });
    let decide = || approve(host, hub, id, &lines, &warned, &names, typed);
    let (raw, refused) = if first.kind == StepKind::Command {
        decided(
            hub,
            id,
            Box::pin(changes::propose_command_as(
                host,
                &p.project_id,
                &args,
                id.to_string(),
            )),
            decide,
        )
        .await
    } else {
        // The step's own check is read by the plan, after the change and
        // against what the document expects; here Corelens plans its own.
        args["verify_commands"] = json!([]);
        decided(
            hub,
            id,
            Box::pin(changes::propose_as(
                host,
                &p.project_id,
                &args,
                id.to_string(),
            )),
            decide,
        )
        .await
    };
    if let Some(why) = refused {
        return Err(format!("nothing was sent: {why}"));
    }
    let made = change(host, id)
        .ok()
        .and_then(|c| c.targets.into_iter().next());
    let mut done = made
        .as_ref()
        .is_some_and(|t| matches!(t.status, TargetStatus::Verified | TargetStatus::CommandSent));
    // Every line took effect and it is held only because Corelens has
    // nothing of its own to compare for such lines. What the document
    // expects its check to print then decides, where every step says it.
    let held_for_want_of_a_check = made.as_ref().is_some_and(changes::held_unchecked);
    let says = |n: &usize| {
        let s = &p.steps[*n].step;
        !s.check.is_empty() && s.expect.iter().any(|e| !e.trim().is_empty())
    };
    if held_for_want_of_a_check && at.iter().all(says) {
        // The plan's check decides, and Take it all back still rolls it back.
        rollback::withdraw_open(host, id, 0, None, "The plan's own check decides.");
        done = true;
    }
    match raw.result {
        Ok(text) if done => Ok(text),
        Ok(text) | Err(text) => Err(text),
    }
}

/// A line with its named secrets as the plain slot a change takes.
fn unnamed(line: &str) -> String {
    let open = SLOT.trim_end_matches('>');
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(open) {
        out.push_str(&rest[..at]);
        out.push_str(SLOT);
        rest = rest[at..].find('>').map_or("", |end| &rest[at + end + 1..]);
    }
    out.push_str(rest);
    out
}

/// What it takes to reach a step's Windows server, taken out of the plan
/// so that the plan can be written to while the server is talked to.
struct Reach {
    project_id: String,
    device: String,
    login: String,
    certificates: BTreeMap<String, String>,
    /// The SSH port the approval holds the step to, or why it holds it to
    /// none.
    way: Result<Way, String>,
}

impl Reach {
    fn of(p: &Plan, n: usize) -> Reach {
        let s = &p.steps[n].step;
        Reach {
            project_id: p.project_id.clone(),
            device: s.device.clone(),
            login: s.login.trim().to_string(),
            certificates: p.certificates.clone(),
            way: approved_way(p, &s.device),
        }
    }
}

/// Runs `lines` on the step's Windows server, in order, each once; the
/// first that fails ends it. `sent` is told `true` when the server has
/// taken the login for a line, before the line goes, and `false` after
/// that where no line of these was run at all.
async fn on_server(
    host: &Host<'_>,
    there: &Reach,
    lines: &[String],
    typed: &Typed,
    sent: &mut (dyn FnMut(bool) + Send),
) -> Result<String, String> {
    let mut out = String::new();
    // Approved for another way in, or for another port: nothing is sent.
    let way = match &there.way {
        Ok(way) => *way,
        Err(why) => {
            sent(false);
            return Err(why.clone());
        }
    };
    // Whether a line before this one ran: what did is not unsaid by one
    // after it that did not.
    let mut ran_one = false;
    for line in lines {
        let script = fill::powershell(line, typed, &there.certificates)?;
        let (mut signed_in, mut never_ran) = (false, false);
        let said = crate::windows::change(
            host,
            &there.project_id,
            &there.device,
            Some(there.login.as_str()).filter(|l| !l.is_empty()),
            way,
            &script.line,
            script.secrets,
            WINDOWS_COMMAND,
            &mut |reached| {
                if reached {
                    signed_in = true;
                    sent(true);
                } else {
                    never_ran = true;
                    if !ran_one {
                        sent(false);
                    }
                }
            },
        )
        .await;
        ran_one |= signed_in && !never_ran;
        let said = said.map_err(|e| format!("`{}`: {e}", line.trim()))?;
        out.push_str(&format!("> {}\n{}\n", line.trim(), said.trim_end()));
    }
    Ok(out)
}

/// `text` with every secret out of it: the vault's, and those typed for
/// this plan, which a device or a server can print back.
fn gate(host: &Host<'_>, typed: &Typed, text: &str) -> String {
    let vault = mcp::vault_secrets(host.state);
    let all = redact::Secrets::new(
        vault
            .values()
            .map(str::to_string)
            .chain(typed.values().map(|v| v.to_string()))
            .collect(),
    );
    redact::gate(text, &all).unwrap_or_else(|_| redact::WITHHELD.to_string())
}

fn set(p: &mut Plan, at: &[usize], status: StepStatus) {
    for n in at {
        let s = &mut p.steps[*n];
        s.status = status;
        match status {
            StepStatus::Running => s.started_ms = Some(mcp::now_ms()),
            _ => s.ended_ms = Some(mcp::now_ms()),
        }
    }
}

/// The steps to make next: the first that waits, with those after it that
/// go into the same change (a commit can take ten minutes, so the lines a
/// part has for one device are committed once).
pub fn next(p: &Plan) -> Vec<usize> {
    let Some(first) = p.steps.iter().position(|s| s.status == StepStatus::Pending) else {
        return Vec::new();
    };
    let a = &p.steps[first];
    if a.step.kind != StepKind::Config || a.recheck {
        return vec![first];
    }
    p.steps
        .iter()
        .enumerate()
        .skip(first)
        .take_while(|(n, s)| {
            s.status == StepStatus::Pending
                && !s.recheck
                && s.step.kind == StepKind::Config
                && s.part_no == a.part_no
                && s.step.device.eq_ignore_ascii_case(&a.step.device)
                // What it hands on is needed before the next.
                && (*n == first || p.steps[n - 1].step.save_as.trim().is_empty())
        })
        .map(|(n, _)| n)
        .collect()
}

/// Carries `p` on from where it stands: to its end, to the end of a part
/// where the engineer reviews each, or to the first step that fails.
pub async fn carry_on(host: &Host<'_>, hub: &PlanHub, p: &mut Plan) {
    let typed = hub.typed(&p.id);
    p.status = PlanStatus::Running;
    p.note.clear();
    keep(host, hub, p);
    loop {
        let at = next(p);
        let Some(first) = at.first().copied() else {
            // Nothing waits: done only where nothing was left behind.
            let whole = p.steps.iter().all(|s| {
                s.status == StepStatus::Done
                    // A repair the engineer turned down.
                    || (s.repair && s.status == StepStatus::NotRun)
            });
            p.status = if whole {
                PlanStatus::Done
            } else {
                PlanStatus::Stopped
            };
            break;
        };
        if hub.stopped(&p.id) {
            p.status = PlanStatus::Stopped;
            p.note = STOPPED.into();
            break;
        }
        if first > 0 && p.pause && p.steps[first].part_no != p.steps[first - 1].part_no {
            // Reviewed when the engineer has continued it from here.
            if !hub.reviewed(&p.id, p.steps[first].part_no) {
                p.status = PlanStatus::Review;
                break;
            }
        }
        set(p, &at, StepStatus::Running);
        keep(host, hub, p);
        let failed = step(host, hub, p, &at, &typed).await.err();
        if failed.as_ref().is_some_and(|(_, why)| why == STOPPED) {
            // Nothing of it was sent: it waits as before, and is no failure
            // that a repair could send again without asking.
            hub.stopped(&p.id);
            set(p, &at, StepStatus::Pending);
            for i in &at {
                p.steps[*i].ended_ms = None;
            }
            p.status = PlanStatus::Stopped;
            p.note = STOPPED.into();
            break;
        }
        match &failed {
            None => set(p, &at, StepStatus::Done),
            Some((n, why)) => {
                // Those before it in the same change passed their checks.
                for i in &at {
                    p.steps[*i].status = if i < n {
                        StepStatus::Done
                    } else {
                        StepStatus::Failed
                    };
                    p.steps[*i].ended_ms = Some(mcp::now_ms());
                }
                p.steps[*n].message = gate(host, &typed, why);
                p.status = PlanStatus::Stopped;
            }
        }
        let done = &p.steps[first];
        ledger::note_logged(
            host.state,
            &mcp::vault_secrets(host.state),
            Some(&p.project_id),
            "plan.step",
            &host.source.describe(),
            json!({
                "plan": p.id, "steps": at.iter().map(|n| n + 1).collect::<Vec<_>>(),
                "device": done.step.device, "change": done.change_id,
                "transport": done.transport,
                "ok": failed.is_none(), "why": failed.as_ref().map(|f| gate(host, &typed, &f.1)),
            }),
        );
        keep(host, hub, p);
        if failed.is_some() {
            break;
        }
    }
    if matches!(p.status, PlanStatus::Done) {
        hub.forget(&p.id);
    }
    keep(host, hub, p);
}

/// One step, or several made as one change, and their checks. The step that
/// failed and why.
async fn step(
    host: &Host<'_>,
    hub: &PlanHub,
    p: &mut Plan,
    at: &[usize],
    typed: &Typed,
) -> Result<(), (usize, String)> {
    let first = at[0];
    if p.steps[first].recheck {
        return check(host, hub, p, first, typed, &mut Seen::new())
            .await
            .map_err(|e| (first, e));
    }
    let mut before = Seen::new();
    for n in at {
        if !p.steps[*n].step.check.is_empty() && p.steps[*n].step.kind != StepKind::Check {
            // The state before. What a step is about to make is not there
            // yet, and the read of it fails: that is the state before.
            let was = match read_once(host, hub, p, &p.steps[*n].step.clone(), &mut before).await {
                Ok(printed) => printed,
                Err(why) => format!("Not there, or not to be read: {why}"),
            };
            p.steps[*n].before = gate(host, typed, &was);
        }
    }
    // The reads can wait minutes for a device: a stop meanwhile holds.
    if hub.stopping(&p.id) {
        return Err((first, STOPPED.into()));
    }
    match p.steps[first].step.kind {
        StepKind::Check => {}
        StepKind::Windows => {
            let lines = p.steps[first].step.commands.clone();
            keep(host, hub, p);
            // Sent once the server has taken the login, and kept then,
            // before the line goes: were Corelens to end now, what was
            // sent is still known to have been. A step whose server was
            // never signed in to, or whose line PowerShell never came to,
            // was not sent, and there is nothing of it to take back.
            let there = Reach::of(p, first);
            let said = on_server(host, &there, &lines, typed, &mut |sent| {
                p.steps[first].sent = sent;
                keep(host, hub, p);
            })
            .await
            .map_err(|e| (first, e))?;
            p.steps[first].output = gate(host, typed, &said);
        }
        StepKind::Certificate => {
            let s = p.steps[first].step.clone();
            let act = certificate::read(&s.commands[0]).map_err(|e| (first, e))?;
            let pem = match &act {
                certificate::Act::Import { from, .. } => p.certificates.get(from).cloned(),
                _ => None,
            };
            let (project, id) = (p.project_id.clone(), p.id.clone());
            let done = certificate::carry_out(
                host,
                &project,
                &s.device,
                &act,
                pem.as_deref(),
                &id,
                &mut || {
                    p.steps[first].sent = true;
                    keep(host, hub, p);
                },
            )
            .await
            .map_err(|e| (first, e))?;
            let pem = fill::certificate_in(&done.pem).map_err(|e| (first, e))?;
            p.steps[first].output = format!("{}\n{pem}\n", gate(host, typed, &done.told));
            if !s.save_as.trim().is_empty() {
                p.certificates.insert(s.save_as.trim().to_string(), pem);
            }
        }
        StepKind::Config | StepKind::Command => {
            let id = changes::fresh_id();
            for n in at {
                p.steps[*n].change_id = id.clone();
            }
            keep(host, hub, p);
            let device = p.steps[first].step.device.clone();
            let until = tokio::time::Instant::now() + crate::device_wait::away();
            let (said, made) = loop {
                let said = as_change(host, p, at, typed, &id).await;
                // Where no change was ever made nothing was sent, and there
                // is none to take back.
                let made = change(host, &id).is_ok();
                match &said {
                    Err(why)
                        if !made
                            && away(host, p, &device, why)
                            && tokio::time::Instant::now() < until =>
                    {
                        tokio::time::sleep(PAUSE).await;
                        if hub.stopping(&p.id) {
                            return Err((first, STOPPED.into()));
                        }
                    }
                    _ => break (said, made),
                }
            };
            for n in at {
                p.steps[*n].sent = made;
            }
            let said = said.map_err(|e| (first, e))?;
            p.steps[first].output = gate(host, typed, &said);
        }
    }
    let mut after = Seen::new();
    for n in at {
        check(host, hub, p, *n, typed, &mut after)
            .await
            .map_err(|e| (*n, e))?;
    }
    settle(host, &p.steps[first].change_id);
    Ok(())
}

/// A change held for want of a check of Corelens's own, whose step then
/// passed the plan's: its record says it was kept, and on what.
fn settle(host: &Host<'_>, id: &str) {
    if id.is_empty() {
        return;
    }
    let Ok(mut c) = change(host, id) else { return };
    let Some(t) = c.targets.first_mut() else {
        return;
    };
    if t.status != TargetStatus::VerifyFailed {
        return;
    }
    t.status = TargetStatus::Kept;
    t.message = format!(
        "Kept: Corelens had nothing of its own to compare for these lines, and the check of {} passed.",
        host.source.describe().to_lowercase()
    );
    c.status = changes::ChangeStatus::Done;
    if let Ok(conn) = host.state.db.lock() {
        let _ = changes::store::put(&conn, &c);
    }
    (host.emit_change)(&c);
}

/// Reads a step's check and holds it to what the document expects; keeps
/// the certificate it prints where a later step takes it.
async fn check(
    host: &Host<'_>,
    hub: &PlanHub,
    p: &mut Plan,
    n: usize,
    typed: &Typed,
    seen: &mut Seen,
) -> Result<(), String> {
    let s = p.steps[n].step.clone();
    if s.check.is_empty() {
        return Ok(());
    }
    let printed = read_once(host, hub, p, &s, seen).await?;
    let shown = gate(host, typed, &printed);
    let r = &mut p.steps[n];
    r.output = format!("{}{}", r.output, shown);
    let not_there = missing(&s.expect, &printed);
    if !not_there.is_empty() {
        return Err(format!(
            "its check did not show {}",
            not_there
                .iter()
                .map(|m| format!("\"{m}\""))
                .collect::<Vec<_>>()
                .join(" or ")
        ));
    }
    if !s.save_as.trim().is_empty() && s.kind != StepKind::Certificate {
        let pem = fill::certificate_in(&printed)?;
        p.certificates.insert(s.save_as.trim().to_string(), pem);
    }
    Ok(())
}

/// Takes back what a plan did, last step first: a Windows step by its undo,
/// a network step by the rollback of its change. Only what was sent, and
/// again what could not be taken back before. Goes on past one that cannot
/// be, and says which.
pub async fn undo(host: &Host<'_>, hub: &PlanHub, p: &mut Plan) {
    let typed = hub.typed(&p.id);
    // A change several steps were part of ends one way for all of them.
    let mut rolled: BTreeMap<String, Result<String, String>> = BTreeMap::new();
    for n in (0..p.steps.len()).rev() {
        let s = p.steps[n].clone();
        let ran = s.sent
            && matches!(
                s.status,
                StepStatus::Done | StepStatus::Failed | StepStatus::UndoFailed
            );
        if !ran || s.step.kind == StepKind::Check {
            continue;
        }
        let outcome = match s.step.kind {
            StepKind::Windows if s.step.undo.is_empty() => {
                Ok(format!("left as it is: {}", s.step.undo_note.trim()))
            }
            StepKind::Windows => on_server(
                host,
                &Reach::of(p, n),
                &s.step.undo,
                &Typed::new(),
                &mut |_| {},
            )
            .await
            .map(|_| String::new()),
            StepKind::Command => Ok("a command that was sent cannot be taken back".into()),
            StepKind::Certificate => match certificate::read(&s.step.commands[0]) {
                Ok(act) => certificate::take_back(host, &p.project_id, &s.step.device, &act).await,
                Err(e) => Err(e),
            },
            StepKind::Check => continue,
            StepKind::Config => match rolled.get(&s.change_id) {
                Some(ended) => ended.clone(),
                None => {
                    let ended = roll_back(host, &s.change_id).await;
                    rolled.insert(s.change_id.clone(), ended.clone());
                    ended
                }
            },
        };
        let r = &mut p.steps[n];
        match outcome {
            Ok(note) => {
                r.status = StepStatus::Undone;
                r.message = note;
            }
            Err(why) => {
                r.status = StepStatus::UndoFailed;
                r.message = gate(host, &typed, &why);
            }
        }
        keep(host, hub, p);
    }
    // Whatever is left of it runs no more, a repair least of all.
    p.status = PlanStatus::TakenBack;
    for s in &mut p.steps {
        if s.status == StepStatus::Pending {
            s.status = StepStatus::NotRun;
        }
    }
}

async fn roll_back(host: &Host<'_>, change_id: &str) -> Result<String, String> {
    let hub = host.changes.ok_or("changes are not available from here")?;
    let nothing_there = change(host, change_id)?.targets.first().is_none_or(|t| {
        matches!(
            t.status,
            TargetStatus::PushFailed | TargetStatus::Denied | TargetStatus::RolledBack
        )
    });
    if nothing_there {
        return Ok("nothing of it stayed on the device".into());
    }
    // One it raised by itself is closed: this one is decided here.
    rollback::withdraw_open(host, change_id, 0, None, "The plan is taken back.");
    let planned = rollback::plan(host, rollback::Ask::clicked(change_id, 0))?;
    let decide = || {
        changes::decide_with_request(
            host.state,
            hub,
            &planned.id,
            planned.targets.iter().map(|t| t.seq).collect(),
            &planned
                .targets
                .iter()
                .map(|t| t.device.clone())
                .collect::<Vec<_>>(),
            Some("Take the plan back".into()),
            None,
            Extras {
                values: Vec::new(),
                accepted: planned.targets.iter().map(|t| t.seq).collect(),
            },
        )
    };
    let (ended, refused) = decided(
        hub,
        &planned.id,
        Box::pin(rollback::settle(host, &planned.id)),
        decide,
    )
    .await;
    if let Some(why) = refused {
        return Err(why);
    }
    match ended?.targets.first() {
        Some(t) if matches!(t.status, TargetStatus::RolledBack | TargetStatus::Verified) => {
            Ok(String::new())
        }
        Some(t) => Err(format!("the rollback did not end well: {}", t.message)),
        None => Err("the rollback names no device".into()),
    }
}

/// A host like `host` whose changes are the plan's.
pub fn as_plan<'a>(host: &'a Host<'a>, id: &str) -> Host<'a> {
    Host {
        state: host.state,
        templates: host.templates.clone(),
        ssh_port: host.ssh_port,
        emit: host.emit,
        changes: host.changes,
        emit_change: host.emit_change,
        source: Source::Plan { id: id.to_string() },
        app: host.app.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_held_to_what_is_expected_and_the_command_is_no_answer() {
        let printed = "> Get-ADGroup 'Firewall-Admins'\nGroupCategory :   Security\n";
        assert!(missing(&["groupcategory : security".into()], printed).is_empty());
        assert_eq!(
            missing(&["Firewall-Admins".into()], printed),
            ["Firewall-Admins"]
        );
    }

    #[test]
    fn only_the_plan_s_own_lines_are_let_through() {
        let approved: Vec<String> = ["configure", "set a 1", "set b 2", "commit"]
            .map(String::from)
            .into();
        let typed = |l: &[&str]| l.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(as_approved(&typed(&["set a 1", "set b 2"]), &approved));
        assert!(!as_approved(&typed(&["set b 2", "set a 1"]), &approved));
        assert!(!as_approved(&typed(&["set a 1", "set c 3"]), &approved));
    }

    #[test]
    fn a_named_secret_is_the_plain_slot_to_a_change() {
        assert_eq!(
            unnamed("set x bind-password <secret-typed-at-approval:ldap> y"),
            format!("set x bind-password {SLOT} y")
        );
        assert_eq!(unnamed("no slot"), "no slot");
    }
}
