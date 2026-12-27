//! `propose_device_command`: commands that act on a device without being
//! configuration, such as `clear counters`, `debug`, `reload` or killing a
//! process. The engineer is shown the exact commands and nothing is sent
//! until they approve; then those commands and no others are typed, in
//! order, in one session.
//!
//! There is no snapshot, no check and no rollback: a command cannot be
//! taken back, and the dialog says so. Configuration, saving it and
//! another session opened from the device's are not sent from here: the
//! first two have proposals of their own, and what is typed in the third
//! is judged by nothing.

use super::show::chat;
use super::*;

/// The most commands one proposal takes.
const MOST: usize = 10;
/// How long one command is given to end.
const EACH: Duration = Duration::from_secs(60);
/// The longest a debug's output is read for, in seconds.
const MOST_WATCHED: u64 = 60;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandArgs {
    target: String,
    commands: Vec<String>,
    reason: String,
    #[serde(default)]
    watch_seconds: u64,
}

/// Whether `word`, as typed, is `full` or a shortened form of it of at
/// least `least` letters.
fn is(word: &str, full: &str, least: usize) -> bool {
    word.len() >= least && full.starts_with(word)
}

fn words(command: &str) -> Vec<String> {
    command
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Whether the command turns debugging off.
fn debug_off(w: &[String]) -> bool {
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    is(at(0), "undebug", 1)
        || (at(0) == "no" && is(at(1), "debug", 3))
        || (is(at(0), "diagnose", 4)
            && is(at(1), "debug", 3)
            && (is(at(2), "reset", 3) || is(at(2), "disable", 3)))
}

/// Whether the command turns debugging on, or starts it printing.
fn debug_on(w: &[String]) -> bool {
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    !debug_off(w) && (is(at(0), "debug", 3) || (is(at(0), "diagnose", 4) && is(at(1), "debug", 3)))
}

/// Why a command is not one this proposal sends, or `None`.
fn refusal(command: &str) -> Option<String> {
    if let Some(what) = show::not_text(command) {
        return Some(format!("it carries {what}, which a device's line editor acts on rather than taking as text. Give one command per entry, in printable ASCII"));
    }
    if command.contains(';') {
        return Some(
            "it chains a second command after `;`: give each command as an entry of its own".into(),
        );
    }
    if command.contains('?') {
        return Some("a device's line editor takes `?` as a request for help, so the command it ran would not be the one shown".into());
    }
    let w = words(command);
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    let first = at(0);
    let last = w.last().map_or("", String::as_str);
    const SAVES: &str = "it saves the configuration: call propose_save_config";
    const CONFIGURES: &str = "it is configuration, or opens configuration mode: call propose_config_change with the lines themselves";
    let startup =
        |x: &str| is(x, "startup-config", 5) || x == "start" || x.starts_with("nvram:startup");
    let running = |x: &str| is(x, "running-config", 3) || x.starts_with("system:running");
    // Saving, whichever way it is spelled; `write erase` is not a save.
    if is(first, "write", 2) && !is(at(1), "erase", 2) {
        return Some(SAVES.into());
    }
    if is(first, "copy", 3) && startup(last) && running(at(1)) {
        return Some(SAVES.into());
    }
    if first == "save" || (is(first, "execute", 3) && at(1) == "cfg" && at(2) == "save") {
        return Some(SAVES.into());
    }
    let configures = first.starts_with("conf")
        || matches!(
            first,
            "set"
                | "unset"
                | "edit"
                | "load"
                | "commit"
                | "rollback"
                | "revert"
                | "do"
                | "system-view"
        )
        || (first == "checkpoint" && at(1) == "rollback")
        || (first == "no" && !debug_off(&w))
        || (is(first, "copy", 3) && (startup(last) || running(last)))
        || (is(first, "execute", 3) && at(1) == "restore" && at(2).starts_with("conf"));
    if configures {
        return Some(CONFIGURES.into());
    }
    // A session inside the session: what is typed there is another
    // device's, or a shell's, and no rule here reads it.
    const SESSIONS: &[&str] = &[
        "ssh",
        "telnet",
        "slogin",
        "connect",
        "session",
        "attach",
        "bash",
        "shell",
        "tclsh",
        "python",
        "python3",
        "guestshell",
        "sudo",
        "su",
        "vsh",
        "admin",
        "run",
        "expert",
    ];
    if SESSIONS.contains(&first)
        || (is(first, "start", 3) && at(1) == "shell")
        || (first == "system" && at(1) == "support")
        || (is(first, "execute", 3) && matches!(at(1), "ssh" | "telnet"))
        || (first == "request" && w.iter().any(|x| x == "shell"))
        || (matches!(first, "failover" | "cluster") && is(at(1), "exec", 2))
    {
        return Some("it opens another session or a shell from this one, where nothing Corelens checks or shows would hold. The engineer does that in the terminal".into());
    }
    // A file printed whole can hold keys in a form the redaction does not
    // know them by.
    if matches!(first, "more" | "type" | "cat" | "fnsysctl") || (first == "file" && at(1) == "show")
    {
        return Some("it prints a file, which can hold keys in a form Corelens does not recognise to remove. Read the configuration with get_config or run_show_command".into());
    }
    if let Some(why) = show::refused_beside_debugging(&command.to_ascii_lowercase()) {
        return Some(why.into());
    }
    // What reads is held to the rules for reads, here as there.
    let read = chat::written_out(command);
    let verb = read.split(' ').next().unwrap_or("").to_ascii_lowercase();
    if matches!(verb.as_str(), "show" | "get" | "display") {
        return chat::precheck(&read)
            .err()
            .map(|why| format!("as a read it is not one Corelens sends ({why})"));
    }
    None
}

/// The commands as they will be typed, or why none is.
fn normalise_commands(commands: &[String]) -> Result<Vec<String>, String> {
    let out: Vec<String> = commands
        .iter()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect();
    if out.is_empty() {
        return Err("propose_device_command: give the commands to send.".into());
    }
    if out.len() > MOST {
        return Err(format!(
            "{} commands is more than one proposal takes ({MOST}); split it.",
            out.len()
        ));
    }
    secret_lines::refuse_marks(&out)?;
    for c in &out {
        if let Some(why) = refusal(c) {
            return Err(format!("`{}` was refused: {why}.", show::shown(c)));
        }
    }
    if out
        .iter()
        .all(|c| chat::precheck(&chat::written_out(c)).is_ok())
    {
        return Err("These commands only read, and a read needs no proposal: send each with run_show_command.".into());
    }
    Ok(out)
}

/// What the command can do to the device, where it is a restart, an erase
/// or a switch to another unit; the dialog lists it with the command.
fn cuts_off(command: &str) -> Option<&'static str> {
    let w = words(command);
    let first = w.first().map_or("", String::as_str);
    let has = |names: &[&str]| w.iter().any(|x| names.contains(&x.as_str()));
    if is(first, "reload", 3) || has(&["reload", "reboot", "restart"]) {
        return Some("restarts the device or a part of it: traffic through it stops until it is back, and configuration that was not saved is lost");
    }
    if has(&[
        "shutdown",
        "poweroff",
        "power-off",
        "halt",
        "power",
        "zeroize",
    ]) {
        return Some("turns the device or a part of it off: someone may have to go to it to turn it on again");
    }
    if is(first, "erase", 3)
        || is(first, "format", 4)
        || is(first, "delete", 3)
        || is(first, "write", 2)
        || has(&[
            "erase",
            "factoryreset",
            "factory-reset",
            "factory-default",
            "formatlogdisk",
        ])
    {
        return Some("erases what is stored on the device: a file, its saved configuration or all of it, which cannot be brought back");
    }
    if has(&["failover", "switchover"]) {
        return Some(
            "moves traffic to another unit: sessions can drop, and this session with them",
        );
    }
    None
}

/// Whether the command only resets a count or a table the device fills
/// again by itself, or turns debugging off.
fn light(command: &str) -> bool {
    let w = words(command);
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    let clears = is(at(0), "clear", 2)
        && (is(at(1), "counters", 4)
            || is(at(1), "logging", 3)
            || is(at(1), "arp-cache", 3)
            || (at(1) == "mac" && at(2).starts_with("addr")));
    clears
        || debug_off(&w)
        || is(at(0), "terminal", 4)
        || chat::precheck(&chat::written_out(command)).is_ok()
}

/// The risk the dialog shows. What is not known to be light is high.
fn assess(commands: &[String]) -> Assessment {
    let hard_blocks: Vec<risk::HardBlock> = commands
        .iter()
        .filter_map(|c| {
            cuts_off(c).map(|risk| risk::HardBlock {
                command: c.clone(),
                risk: risk.into(),
            })
        })
        .collect();
    let (class, summary) = if !hard_blocks.is_empty() {
        (
            risk::Class::High,
            "Restarts, turns off, erases or fails over the device or a part of it.",
        )
    } else if commands.iter().all(|c| light(c)) {
        (
            risk::Class::Medium,
            "Resets counters or a table the device fills again by itself, or turns debugging off.",
        )
    } else if commands.iter().any(|c| debug_on(&words(c))) {
        (risk::Class::High, "Turns debugging on: on a busy device its output can load the processor until the device stops answering.")
    } else {
        (risk::Class::High, "Acts on the running device. Corelens does not know this command's reach: sessions, neighbours or tunnels can drop.")
    };
    Assessment {
        class,
        hard_blocks,
        summary: summary.into(),
    }
}

/// Which command the watched output is read after: the last that turns
/// debugging on, else the last of all.
fn watched(commands: &[String]) -> usize {
    commands
        .iter()
        .rposition(|c| debug_on(&words(c)))
        .unwrap_or(commands.len().saturating_sub(1))
}

/// The questions answered, as a part of the line that asks, first match
/// first. A question about saving comes before the one that confirms, and
/// is answered no: a save is a proposal of its own. Anything else a device
/// asks (a file name, a password) is left unanswered and the command ends
/// there.
fn answers(platform: Platform) -> Vec<(&'static str, &'static [u8])> {
    match platform {
        // One key, taken as it is pressed: an Enter after it would answer
        // the next question.
        Platform::ArubaOsCx => vec![("save the current configuration", b"n"), ("(y/n)", b"y")],
        Platform::FortiOs => vec![("(y/n)", b"y")],
        Platform::CiscoAsa => vec![("save?", b"n\n"), ("[confirm]", b"\n")],
        Platform::Junos => vec![("[yes,no]", b"yes\n")],
        Platform::PanOs => vec![("(y or n)", b"y\n")],
        _ => vec![
            ("save?", b"no\n"),
            ("[confirm]", b"\n"),
            ("(y/n)", b"y\n"),
            ("[yes/no]", b"yes\n"),
        ],
    }
}

const NO_WAY_BACK: &str = "None: a command that was sent cannot be taken back. Where the device asks to confirm one of these commands, Corelens answers yes; where it asks whether to save the configuration first, it answers no.";

/// `propose_device_command`.
pub async fn propose_command(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = propose_command_inner(host, project_id, arguments, &mut raw).await;
    raw
}

pub(super) async fn propose_command_inner(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    raw: &mut Raw,
) -> Result<String, String> {
    crate::policy::permit_changes()?;
    let hub = host
        .changes
        .ok_or("Commands that act on a device are not available from here.")?;
    let args: CommandArgs = tools::args("propose_device_command", arguments)?;
    if args.reason.trim().is_empty() {
        return Err("propose_device_command: say why in reason.".into());
    }
    if args.watch_seconds > MOST_WATCHED {
        return Err(format!(
            "propose_device_command: watch_seconds is at most {MOST_WATCHED}."
        ));
    }
    let commands = normalise_commands(&args.commands)?;
    if host
        .state
        .vault_key
        .lock()
        .map(|k| k.is_none())
        .unwrap_or(true)
    {
        return Err(super::super::vault_closed(
            host.state,
            "no login can be used",
            ", then ask again.",
        ));
    }
    let secrets = super::super::vault_secrets(host.state);
    // What is shown is what is sent, so a line the gate would show
    // otherwise is not one that can be approved.
    if gate_lines(&commands, &secrets) != commands {
        return Err("A command was refused: it holds a password, key or community string. Corelens shows the engineer exactly what is sent, and never a secret. Leave it out, or have the engineer type the command in the terminal.".into());
    }
    raw.command = commands.join(" / ");
    let login = super::super::login_for(host.state, project_id, &args.target, host.ssh_port)?;
    not_held(
        host.state,
        login.device.label(),
        &login.address,
        login.port,
        None,
    )?;
    let id = new_id();
    let proposer = host.source.describe();
    ledger::note_logged(
        host.state,
        &secrets,
        Some(project_id),
        "change.proposed",
        &proposer,
        json!({ "change": id, "kind": Kind::Command, "source": host.source.kind(), "reason": args.reason.trim(), "devices": [args.target] }),
    );
    // Logged in to for its name and platform alone: the dialog says which
    // device it is, and the approval holds for that one.
    let s = open_login(
        host,
        project_id,
        login,
        CHANGE_USE,
        For {
            change: &id,
            step: "proposal",
            secrets: &secrets,
        },
    )
    .await?;
    raw.device = s.label.clone();
    raw.address = s.place();
    let created = now_ms();
    let plan = if args.watch_seconds > 0 {
        format!(
            "{NO_WAY_BACK} What the device prints is read for {} after `{}`.",
            counted(args.watch_seconds as usize, "second", "seconds"),
            commands[watched(&commands)]
        )
    } else {
        NO_WAY_BACK.to_string()
    };
    let mut change = Change {
        id,
        project_id: Some(project_id.to_string()),
        kind: Kind::Command,
        source: host.source.kind().into(),
        proposer: proposer.clone(),
        reason: args.reason.trim().to_string(),
        created_ms: created,
        deadline_ms: created + timeout_ms(host.state),
        status: ChangeStatus::Pending,
        decided_ms: None,
        decided_by: String::new(),
        note: String::new(),
        targets: vec![Target {
            seq: 0,
            device: s.label.clone(),
            address: s.address.clone(),
            port: s.port,
            port_kept: s.port_kept,
            platform: s.platform,
            platform_name: s.platform.name().into(),
            assessment: assess(&commands),
            commands,
            touches_secret: false,
            verify_commands: Vec::new(),
            verify_ratings: Vec::new(),
            predicted: Vec::new(),
            predicted_is_model: false,
            rollback_plan: plan,
            status: TargetStatus::Pending,
            message: String::new(),
            checkpoint: None,
            snapshot: String::new(),
            actual: Vec::new(),
            push: Vec::new(),
            verification: Vec::new(),
            rollback: Vec::new(),
            read_back: Vec::new(),
            confirm_by_ms: None,
            read_back_at_ms: None,
            read_back_found: None,
            check_plan: None,
            checks: None,
            updated_ms: created,
            after: String::new(),
            mechanism: None,
            preview: None,
            also_undoes: Vec::new(),
            failed_mechanisms: Vec::new(),
            timer: None,
            safety_net: None,
            blast_radius: None,
            typed: Vec::new(),
            trial: None,
            secret_slots: Vec::new(),
            undo: None,
        }],
        parent: None,
        request: record::Request::default(),
    };
    s.wire.close().await;
    note_logged(
        host,
        &change,
        "change.shown",
        &proposer,
        shown(&change),
        &secrets,
    );
    let Some(decision) = await_decision(host, hub, &mut change).await else {
        return Ok(summary(&change));
    };
    match decision {
        Decision::Deny(note) | Decision::Withdraw(note) => {
            change.status = ChangeStatus::Denied;
            change.note = if note.trim().is_empty() {
                "Denied by the engineer.".into()
            } else {
                note
            };
            change.targets[0].status = TargetStatus::Denied;
            record(host, &change);
            note_decision_logged(host, &change, &[], &[], &secrets);
            return Ok(summary(&change));
        }
        Decision::Approve { seqs, typed, .. } => {
            if let Err(e) = note_decision(host, &change, &seqs, &typed, &secrets) {
                refuse_unrecorded(host, &mut change, &seqs, &e);
                change.targets[0].status = TargetStatus::CommandFailed;
                change.targets[0].message =
                    "Nothing was sent: the decision could not be recorded.".into();
                record(host, &change);
                return Ok(summary(&change));
            }
        }
    }
    change.status = ChangeStatus::Running;
    let _pushing = hub.pushing(project_id);
    change.targets[0].status = TargetStatus::Running;
    change.targets[0].message = "Sending…".into();
    record(host, &change);
    let watch = Duration::from_secs(args.watch_seconds);
    let ok = send_on(host, hub, project_id, &mut change, watch, &secrets).await;
    change.targets[0].status = if ok {
        TargetStatus::CommandSent
    } else {
        TargetStatus::CommandFailed
    };
    change.status = if ok {
        ChangeStatus::Done
    } else {
        ChangeStatus::Failed
    };
    change.targets[0].updated_ms = now_ms();
    record(host, &change);
    note_device(host, &change, 0, "change.command", &secrets);
    note_finished(host, &change, &secrets);
    Ok(summary(&change))
}

/// Types the approved commands, in order, on the device they were approved
/// for. One the device refuses, or that does not end, stops the rest, but
/// for those that turn debugging off. Whether every one was taken.
async fn send_on(
    host: &Host<'_>,
    hub: &ChangeHub,
    project_id: &str,
    change: &mut Change,
    watch: Duration,
    secrets: &redact::Secrets,
) -> bool {
    let lock = hub.device_lock(&change.targets[0].address).await;
    let _held = lock.lock().await;
    let (device, address, port) = {
        let t = &change.targets[0];
        (t.device.clone(), t.address.clone(), t.port)
    };
    if let Err(e) = not_held(host.state, &device, &address, port, Some(&change.id)) {
        change.targets[0].message = format!("Nothing was sent: {e}");
        return false;
    }
    // Nothing is sent before the ledger holds that it started.
    let started = json!({ "seq": 0, "device": device, "address": address, "port": port });
    if let Err(e) = note(
        host,
        change,
        "change.command_started",
        ledger::CORELENS,
        started,
        secrets,
    ) {
        change.targets[0].message = format!(
            "Nothing was sent: {e}, and nothing is sent to a device before it is recorded."
        );
        return false;
    }
    let mut s = match open_approved(
        host,
        project_id,
        &change.targets[0],
        For {
            change: &change.id,
            step: "command",
            secrets,
        },
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            change.targets[0].message = format!("Nothing was sent: {}", gate(&e, secrets));
            return false;
        }
    };
    let commands = change.targets[0].commands.clone();
    let answers = answers(s.platform);
    let watched = watched(&commands);
    let mut sent = Vec::new();
    let mut stopped: Option<String> = None;
    let mut left_out = Vec::new();
    // Debugging that must still be turned off, the session being gone.
    let mut owed: Vec<&String> = Vec::new();
    let mut gone = false;
    for (i, command) in commands.iter().enumerate() {
        if gone && debug_off(&words(command)) {
            owed.push(command);
            continue;
        }
        if gone || stopped.is_some() && !debug_off(&words(command)) {
            left_out.push(format!("`{command}`"));
            continue;
        }
        let listen = if i == watched { watch } else { Duration::ZERO };
        let (out, ended) = s.wire.act(command, &answers, EACH, listen).await;
        let refused = platform::refused(&out);
        sent.push(Exchange {
            command: command.clone(),
            output: out,
        });
        match ended {
            Ok(()) => {
                if let Some(why) = refused {
                    stopped.get_or_insert(format!("The device refused `{command}`: {why}."));
                }
            }
            // A restart takes the session with it, and that is no failure
            // of the command; that the device restarted is not known.
            Err(SshError::ClosedMidCommand { .. } | SshError::Protocol { .. })
                if cuts_off(command).is_some() && refused.is_none() =>
            {
                gone = true;
            }
            Err(e) => {
                gone = true;
                stopped.get_or_insert(match e {
                    SshError::CommandTimeout { .. } if cuts_off(command).is_some() => format!("`{command}` was sent and the device said nothing more for {}s: it may be restarting, or waiting on a question Corelens does not answer. Read the device to see what it did.", EACH.as_secs()),
                    SshError::CommandTimeout { .. } => format!("`{command}` was sent and had not ended after {}s: it may be waiting on a question Corelens does not answer, or still be running. Read the device to see what it did.", EACH.as_secs()),
                    e => format!("`{command}` was sent and the session ended before the device had answered, so what it did is not known: {e}. Read the device to see."),
                });
            }
        }
    }
    let dropped = gone && stopped.is_none();
    let mut failures = s.wire.failures().to_vec();
    s.wire.close().await;
    // A debug that never stopped printing holds its own session: what turns
    // it off is typed in a new one.
    if !owed.is_empty() {
        let again = open_approved(
            host,
            project_id,
            &change.targets[0],
            For {
                change: &change.id,
                step: "command",
                secrets,
            },
        )
        .await;
        match again {
            Ok(mut s) => {
                for command in owed {
                    let (out, ended) = s.wire.act(command, &answers, EACH, Duration::ZERO).await;
                    if ended.is_err() || platform::refused(&out).is_some() {
                        left_out.push(format!("`{command}` (debugging may still be on)"));
                    }
                    sent.push(Exchange {
                        command: command.clone(),
                        output: out,
                    });
                }
                failures.extend(s.wire.failures().iter().cloned());
                s.wire.close().await;
            }
            Err(_) => left_out.extend(
                owed.iter()
                    .map(|c| format!("`{c}` (debugging may still be on)")),
            ),
        }
    }
    let t = &mut change.targets[0];
    t.push = gate_exchanges(sent, secrets);
    let mut message = match &stopped {
        Some(why) => gate(why, secrets),
        None if dropped => "Sent. The device ended the session, as it does when it restarts or fails over; that it did is not checked. Read it once it answers again.".into(),
        None => "Sent, and the device refused none of it.".into(),
    };
    if !left_out.is_empty() {
        message.push_str(&format!(" Not sent: {}.", left_out.join(", ")));
    }
    t.message = message;
    say_unrecorded(t, &failures);
    stopped.is_none() && left_out.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(c: &str) -> Result<Vec<String>, String> {
        normalise_commands(&[c.to_string()])
    }

    #[test]
    fn commands_that_act_can_be_proposed() {
        for c in [
            "clear counters",
            "clear ip bgp * soft",
            "clear crypto session remote 192.0.2.1",
            "debug ip ospf adj",
            "undebug all",
            "no debug all",
            "reload in 5",
            "write erase",
            "delete flash:old.bin",
            "copy flash:a.bin ftp://192.0.2.9/a.bin",
            "execute reboot",
            "execute ha failover set 1",
            "diagnose sys kill 11 123",
            "diagnose debug application ike -1",
            "diagnose vpn tunnel up LAB-VPN",
            "request system reboot",
            "clear session all",
            "test vpn ike-sa gateway LAB-GW",
        ] {
            assert!(one(c).is_ok(), "{c}: {:?}", one(c));
        }
    }

    #[test]
    fn configuration_saving_and_another_session_are_not() {
        for (c, says) in [
            ("configure terminal", "propose_config_change"),
            ("conf t", "propose_config_change"),
            ("config system global", "propose_config_change"),
            ("set system host-name X", "propose_config_change"),
            ("no ip routing", "propose_config_change"),
            (
                "copy tftp://192.0.2.9/x running-config",
                "propose_config_change",
            ),
            ("copy flash:x startup-config", "propose_config_change"),
            ("configure replace flash:x", "propose_config_change"),
            (
                "execute restore config tftp x 192.0.2.9",
                "propose_config_change",
            ),
            (
                "rollback running-config checkpoint x",
                "propose_config_change",
            ),
            ("write memory", "propose_save_config"),
            ("wr", "propose_save_config"),
            ("copy running-config startup-config", "propose_save_config"),
            ("copy run start", "propose_save_config"),
            ("ssh 192.0.2.9", "terminal"),
            ("start shell", "terminal"),
            ("run bash", "terminal"),
            ("more system:running-config", "prints a file"),
            ("clear counters; reload", "entry of its own"),
            ("clear counters\nreload", "newline"),
            ("show crypto isakmp key", "keys"),
            ("sh key chain", "keys"),
            ("show version", "run_show_command"),
        ] {
            let why = one(c).unwrap_err();
            assert!(why.contains(says), "{c}: {why}");
        }
        assert!(normalise_commands(&vec!["clear counters".into(); MOST + 1]).is_err());
        assert!(normalise_commands(&[]).is_err());
    }

    #[test]
    fn only_what_is_known_to_be_light_goes_without_the_name_typed() {
        let class = |c: &[&str]| {
            let a = assess(&c.iter().map(|x| x.to_string()).collect::<Vec<_>>());
            (a.class, a.hard_blocks.len())
        };
        assert_eq!(class(&["clear counters"]), (risk::Class::Medium, 0));
        assert_eq!(
            class(&["clear mac address-table dynamic", "undebug all"]),
            (risk::Class::Medium, 0)
        );
        assert_eq!(class(&["clear ip bgp *"]), (risk::Class::High, 0));
        assert_eq!(class(&["debug ip packet"]), (risk::Class::High, 0));
        assert_eq!(class(&["frobnicate"]), (risk::Class::High, 0));
        for c in [
            "reload",
            "execute reboot",
            "request system reboot",
            "write erase",
            "erase startup-config",
            "delete flash:x",
            "execute factoryreset",
            "execute ha failover set 1",
            "request restart system",
        ] {
            assert_eq!(class(&["clear counters", c]), (risk::Class::High, 1), "{c}");
        }
    }

    #[test]
    fn a_question_about_saving_is_answered_no_before_the_one_that_confirms() {
        let said = |p: Platform, line: &str| {
            let line = line.to_ascii_lowercase();
            answers(p)
                .into_iter()
                .find(|(q, _)| line.contains(q))
                .map(|(_, a)| String::from_utf8_lossy(a).to_string())
        };
        let ios = Platform::CiscoIos;
        assert_eq!(
            said(
                ios,
                "System configuration has been modified. Save? [yes/no]: "
            )
            .as_deref(),
            Some("no\n")
        );
        assert_eq!(
            said(ios, "Proceed with reload? [confirm]").as_deref(),
            Some("\n")
        );
        assert_eq!(said(ios, "Password:"), None);
        assert_eq!(said(ios, "Destination filename [x]?"), None);
        assert_eq!(
            said(
                Platform::CiscoAsa,
                "System config has been modified. Save? [Y]es/[N]o/[S]ave all/[C]ancel:"
            )
            .as_deref(),
            Some("n\n")
        );
        assert_eq!(
            said(Platform::Junos, "Reboot the system ? [yes,no] (no) ").as_deref(),
            Some("yes\n")
        );
    }

    #[test]
    fn output_is_watched_after_the_debug_and_not_after_it_is_turned_off() {
        let c = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            watched(&c(&[
                "terminal monitor",
                "debug ip ospf adj",
                "undebug all"
            ])),
            1
        );
        assert_eq!(
            watched(&c(&[
                "diagnose debug application ike -1",
                "diagnose debug enable",
                "diagnose debug disable",
                "diagnose debug reset"
            ])),
            1
        );
        assert_eq!(watched(&c(&["clear counters", "clear logging"])), 1);
    }
}
