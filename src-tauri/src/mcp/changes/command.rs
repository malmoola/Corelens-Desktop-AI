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
use super::wire::Acted;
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
    // A condition limits what a running debug prints: taking it away stops
    // none, and lets it print about everything.
    let limit = |i: usize| is(at(i), "condition", 3);
    (at(0).starts_with("un") && is(at(0), "undebug", 1) && !limit(1))
        || (at(0) == "no" && is(at(1), "debug", 3) && !limit(2))
        || (is(at(0), "diagnose", 2)
            && is(at(1), "debug", 2)
            && (is(at(2), "reset", 3) || is(at(2), "disable", 3)))
        // PAN-OS: `debug dataplane packet-diag set log off`.
        || (is(at(0), "debug", 3)
            && at(1) == "dataplane"
            && at(2) == "packet-diag"
            && at(3) == "set"
            && matches!(at(4), "log" | "capture")
            && at(5) == "off"
            && w.len() == 6)
}

/// Whether the command turns debugging on, or starts it printing.
fn debug_on(w: &[String]) -> bool {
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    !debug_off(w) && (is(at(0), "debug", 3) || (is(at(0), "diagnose", 2) && is(at(1), "debug", 2)))
}

const SAVES: &str = "it saves the configuration: call propose_save_config";
const CONFIGURES: &str = "it is configuration, or opens configuration mode: call propose_config_change with the lines themselves";

/// Why a command is not one this proposal sends, or `None`. A device
/// completes a shortened word, so a verb is met from the fewest letters
/// that can stand for it. What matters is the way in to configuration
/// mode: without it no platform takes a configuration line, but FortiOS,
/// which has its own rule ([`refused_on`]).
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
    // IOS XR's admin mode takes a command on the same line, judged as it is.
    if first == "admin" && w.len() > 1 {
        return refusal(command.trim_start()[5..].trim_start());
    }
    // The startup configuration is a file as well on some platforms, under
    // its own name on whichever file system.
    let file =
        |x: &str, name: &str| x.contains([':', '/']) && x.rsplit([':', '/']).next() == Some(name);
    let startup = |x: &str| {
        is(x, "startup-config", 1) || x.starts_with("nvram:") || file(x, "startup-config")
    };
    let running = |x: &str| {
        is(x, "running-config", 1) || x.starts_with("system:") || file(x, "running-config")
    };
    // Saving, whichever way it is spelled; `write erase` is not a save.
    if is(first, "write", 2) && !is(at(1), "erase", 1) {
        return Some(SAVES.into());
    }
    if is(first, "copy", 3) {
        // The destination is not always last: `… running-config vrf x`.
        let args: Vec<&str> = w[1..]
            .iter()
            .map(String::as_str)
            .filter(|x| !x.starts_with('/'))
            .collect();
        let (from, to) = args.split_first().map_or(("", &[][..]), |(f, t)| (*f, t));
        if to.iter().any(|x| startup(x)) && running(from) {
            return Some(SAVES.into());
        }
        if to.iter().any(|x| startup(x) || running(x)) {
            return Some(CONFIGURES.into());
        }
    }
    let execute = is(first, "execute", 2);
    if first == "save" || (execute && is(at(1), "cfg", 2) && is(at(2), "save", 1)) {
        return Some(SAVES.into());
    }
    // What prints a credential it has just made would give it to whoever
    // proposed the command.
    if execute && is(at(1), "api-user", 3) && is(at(2), "generate-key", 1) {
        return Some("it makes an administrator's API key and prints it, and the reply goes back to whoever proposed this: make the key on the device yourself".into());
    }
    // The part of a configuration FortiOS loads from a file, or a script of
    // its lines.
    let restores = execute
        && is(at(1), "restore", 3)
        && [
            "config",
            "config-with-forticlient-info",
            "scripts",
            "all-settings",
        ]
        .iter()
        .any(|x| x.starts_with(at(2)));
    let configures = first.starts_with("conf")
        || is(first, "configure", 3)
        || is(first, "edit", 2)
        || is(first, "load", 3)
        || is(first, "commit", 3)
        || is(first, "rollback", 3)
        || is(first, "revert", 4)
        || is(first, "system-view", 8)
        || is(first, "run-script", 5)
        || is(first, "setup", 4)
        || is(first, "unset", 3)
        || matches!(first, "do" | "op" | "source")
        || (is(first, "vlan", 2) && is(at(1), "database", 1))
        || (is(first, "checkpoint", 3) && is(at(1), "rollback", 1))
        || (first == "no"
            && !debug_off(&w)
            && !is(at(1), "terminal", 4)
            && !is(at(1), "capture", 3))
        || (execute && (is(at(1), "cfg", 2) || is(at(1), "batch", 3)))
        || restores;
    if configures {
        return Some(CONFIGURES.into());
    }
    // A session inside the session: what is typed there is another
    // device's, or a shell's, and no rule here reads it.
    const SESSIONS: &[(&str, usize)] = &[
        ("ssh", 2),
        ("slogin", 3),
        ("rlogin", 3),
        ("telnet", 3),
        ("connect", 3),
        ("session", 4),
        ("attach", 3),
        ("bash", 3),
        ("shell", 3),
        ("start-shell", 6),
        ("tclsh", 3),
        ("python", 3),
        ("guestshell", 3),
        ("sudo", 3),
        ("su", 2),
        ("vsh", 3),
        ("admin", 3),
        ("run", 3),
        ("expert", 4),
    ];
    if SESSIONS.iter().any(|(s, least)| is(first, s, *least))
        || first.starts_with("python")
        || (is(first, "start", 2) && is(at(1), "shell", 2))
        || (first == "system" && is(at(1), "support", 3))
        || (execute && (is(at(1), "ssh", 2) || is(at(1), "telnet", 2)))
        || (is(first, "request", 3) && w.iter().any(|x| is(x, "shell", 3)))
        || ((is(first, "failover", 3) || is(first, "cluster", 3)) && is(at(1), "exec", 1))
    {
        return Some("it opens another session or a shell from this one, where nothing Corelens checks or shows would hold. The engineer does that in the terminal".into());
    }
    // A file printed whole can hold keys in a form the redaction does not
    // know them by.
    if is(first, "more", 2)
        || matches!(first, "type" | "cat" | "fnsysctl")
        || (is(first, "file", 2) && is(at(1), "show", 1))
    {
        return Some("it prints a file, which can hold keys in a form Corelens does not recognise to remove. Read the configuration with get_config or run_show_command".into());
    }
    // What reads is held to the rules for reads, here as there.
    let verb = [("show", 1), ("get", 2), ("display", 3)]
        .into_iter()
        .find(|(v, least)| is(first, v, *least))
        .map(|(v, _)| v);
    if let Some(verb) = verb {
        let read = format!("{verb} {}", command.trim()[first.len()..].trim_start());
        return chat::precheck(read.trim())
            .err()
            .map(|why| format!("as a read it is not one Corelens sends ({why})"));
    }
    None
}

/// [`refusal`] with the device's platform known. FortiOS takes any
/// shortened word, down to one letter, and its configuration is entered
/// from the prompt every command is typed at: only the verbs that act or
/// read are sent there.
fn refused_on(platform: Platform, command: &str) -> Option<String> {
    let first = words(command).into_iter().next().unwrap_or_default();
    (platform == Platform::FortiOs
        && !is(&first, "execute", 3)
        && !is(&first, "diagnose", 3)
        && !is(&first, "show", 2)
        && !is(&first, "get", 2))
    .then(|| CONFIGURES.into())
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
    // A read beside them is typed as it stands and its reply goes back: a
    // filter in it would pick lines before their secrets are masked, and a
    // structured form would hide them from the masking.
    if let Some(c) = out
        .iter()
        .find(|c| c.contains('|') && chat::precheck(&chat::written_out(c)).is_ok())
    {
        return Err(format!("`{}` was refused: a read beside commands that act is given without a filter or an output form after `|`. Leave the `|` out, or send it on its own with run_show_command.", show::shown(c)));
    }
    Ok(out)
}

/// Whether any word of the command, or a part of a hyphenated one, is one
/// of `names`.
fn names_any(w: &[String], names: &[&str]) -> bool {
    w.iter()
        .any(|x| x.split('-').any(|part| names.contains(&part)))
}

/// [`names_any`], with the words after a verb that acts taken shortened as
/// well: a device completes them.
fn acts_on(w: &[String], names: &[&str]) -> bool {
    let verb = w
        .first()
        .is_some_and(|f| is(f, "execute", 1) || is(f, "request", 3));
    names_any(w, names)
        || (verb
            && w[1..]
                .iter()
                .any(|x| x.len() >= 3 && names.iter().any(|n| n.starts_with(x.as_str()))))
}

/// Whether the command takes the device, or this session to it, away.
fn drops(w: &[String]) -> Option<&'static str> {
    // One that was scheduled, called off; `cancel` elsewhere on the line can
    // be the reason given for a restart.
    if calls_off(w) {
        return None;
    }
    if w.first().is_some_and(|x| is(x, "reload", 3)) || acts_on(w, &["reload", "reboot", "restart"])
    {
        return Some("restarts the device or a part of it: traffic through it stops until it is back, and configuration that was not saved is lost");
    }
    if acts_on(w, &["shutdown", "poweroff", "halt", "power"]) {
        return Some("turns the device or a part of it off: someone may have to go to it to turn it on again");
    }
    if acts_on(w, &["failover", "switchover", "failback"]) {
        return Some(
            "moves traffic to another unit: sessions can drop, and this session with them",
        );
    }
    None
}

/// Whether the whole command is the calling off of a scheduled restart.
fn calls_off(w: &[String]) -> bool {
    w.len() == 2 && is(&w[0], "reload", 3) && w[1] == "cancel"
}

/// What the command can do to the device, where it is a restart, an erase
/// or a switch to another unit; the dialog lists it with the command.
fn cuts_off(command: &str) -> Option<&'static str> {
    let w = words(command);
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    let first = at(0);
    if let Some(why) = drops(&w) {
        return Some(why);
    }
    if is(first, "clear", 2) && at(1).starts_with("log") {
        return Some(
            "deletes log entries kept on the device, audit entries among them, which cannot be brought back",
        );
    }
    if is(first, "erase", 3)
        || is(first, "format", 4)
        || is(first, "delete", 3)
        || is(first, "write", 2)
        || acts_on(
            &w,
            &[
                "erase",
                "delete",
                "zeroize",
                "factory",
                "factoryreset",
                "formatlogdisk",
            ],
        )
    {
        return Some("erases what is stored on the device: a file, its saved configuration or all of it, which cannot be brought back");
    }
    None
}

/// Whether the command only resets a count or a table the device fills
/// again by itself, turns debugging off, or calls off a restart.
fn light(command: &str) -> bool {
    let w = words(command);
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    let clears = is(at(0), "clear", 2)
        && (is(at(1), "counters", 4)
            || is(at(1), "arp-cache", 3)
            || (at(1) == "mac" && at(2).starts_with("addr")));
    clears
        || debug_off(&w)
        || calls_off(&w)
        || is(at(0), "terminal", 4)
        || (at(0) == "no" && is(at(1), "terminal", 4))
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
            "Restarts, turns off or fails over the device or a part of it, or erases what it keeps.",
        )
    } else if commands.iter().all(|c| light(c)) {
        (
            risk::Class::Medium,
            "Resets counters or a table the device fills again by itself, turns debugging off, or changes only this session.",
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

/// The questions answered for `command`, as a part of the line that asks,
/// first match first. One about saving comes before the one that confirms,
/// and is answered no: a save is a proposal of its own. So is one that
/// would erase the whole flash to make room for a copy. A file name or a
/// host is confirmed only where the device offers the one in the approved
/// command. Anything else a device asks (a password, another name) is left
/// unanswered and the command ends there.
fn answers(platform: Platform, command: &str) -> Vec<(String, &'static [u8])> {
    // One key, taken as it is pressed: an Enter after it would answer the
    // next question.
    let (no, yes): (&'static [u8], &'static [u8]) = match platform {
        Platform::ArubaOsCx | Platform::FortiOs => (b"n", b"y"),
        Platform::CiscoAsa => (b"n\n", b"y\n"),
        _ => (b"no\n", b"yes\n"),
    };
    let mut out: Vec<(String, &'static [u8])> = [
        "save?",
        "save ?",
        "save the ",
        "save configuration",
        "save running",
        "save current",
        "configuration dialog",
    ]
    .into_iter()
    .map(|q| (q.to_string(), no))
    .collect();
    out.push(("before copying".into(), b"n"));
    let w: Vec<&str> = command
        .split_whitespace()
        .filter(|x| !x.starts_with('/'))
        .collect();
    let verb = w.first().map_or(String::new(), |x| x.to_ascii_lowercase());
    // A path without its `flash:`, and its last part.
    let path = |x: &str| x.rsplit(':').next().unwrap_or(x).to_string();
    let base = |x: &str| {
        path(x)
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let mut offered = |asks: &str, name: &str| {
        if !name.is_empty() {
            out.push((format!("{asks} [{}]?", name.to_ascii_lowercase()), b"\n"));
        }
    };
    if is(&verb, "delete", 3) {
        if let Some(file) = w.get(1) {
            offered("delete filename", &path(file));
            offered("delete filename", path(file).trim_start_matches('/'));
        }
    }
    if is(&verb, "copy", 3) {
        if let (Some(from), Some(to)) = (w.get(1), w.get(2)) {
            let source = path(from).trim_start_matches('/').to_string();
            offered("source filename", &source);
            offered("source filename", &base(from));
            let to_name = if base(to).is_empty() {
                base(from)
            } else {
                base(to)
            };
            offered("destination filename", &to_name);
            offered("destination filename", path(to).trim_start_matches('/'));
            for url in [from, to] {
                if let Some((_, rest)) = url.split_once("://") {
                    let host = rest.split('/').next().unwrap_or_default();
                    let host = host.rsplit('@').next().unwrap_or(host);
                    offered("address or name of remote host", host);
                }
            }
        }
    }
    out.push(("[confirm]".into(), b"\n"));
    out.push(("(y/n)".into(), if yes == b"yes\n" { b"y\n" } else { yes }));
    out.push(("(y or n)".into(), b"y\n"));
    out.push(("[yes/no]".into(), b"yes\n"));
    out.push(("[yes,no]".into(), b"yes\n"));
    out
}

const NO_WAY_BACK: &str = "None: a command that was sent cannot be taken back. Where the device asks to confirm one of these commands, Corelens answers yes; where it asks whether to save the configuration first, it answers no.";

/// `propose_device_command`.
pub async fn propose_command(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    propose_command_as(host, project_id, arguments, new_id()).await
}

/// [`propose_command`] under an id the caller chose.
pub async fn propose_command_as(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    id: String,
) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = propose_command_inner(host, project_id, arguments, &mut raw, id).await;
    raw
}

pub(super) async fn propose_command_inner(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    raw: &mut Raw,
    id: String,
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
    let on = s.platform;
    let refused = commands
        .iter()
        .find_map(|c| refused_on(on, c).map(|why| format!("`{c}` was refused: {why}.")));
    if let Some(why) = refused {
        s.wire.close().await;
        return Err(why);
    }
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
    let platform = s.platform;
    let watched = watched(&commands);
    let mut sent = Vec::new();
    let mut stopped: Option<String> = None;
    let mut left_out = Vec::new();
    // Debugging that must still be turned off, the session being gone.
    let mut owed: Vec<&String> = Vec::new();
    let mut gone = false;
    let mut dropped = false;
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
        let told = answers(platform, command);
        let told: Vec<(&str, &[u8])> = told.iter().map(|(q, a)| (q.as_str(), *a)).collect();
        let Acted { said, heard, ended } = s.wire.act(command, &told, EACH, listen).await;
        // Only the reply says whether it was taken: a debug's own lines
        // speak of failures too.
        let refused = platform::refused(&said);
        sent.push(Exchange {
            command: command.clone(),
            output: format!("{said}{heard}"),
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
                if drops(&words(command)).is_some() && refused.is_none() =>
            {
                gone = true;
                dropped = true;
            }
            // Typed again in a session of its own.
            Err(_) if debug_off(&words(command)) => {
                gone = true;
                owed.push(command);
            }
            Err(e) => {
                gone = true;
                stopped.get_or_insert(match e {
                    SshError::CommandTimeout { .. } if drops(&words(command)).is_some() => format!("`{command}` was sent and the device said nothing more for {}s: it may be restarting, or waiting on a question Corelens does not answer. Read the device to see what it did.", EACH.as_secs()),
                    SshError::CommandTimeout { .. } => format!("`{command}` was sent and had not ended after {}s: it may be waiting on a question Corelens does not answer, or still be running. Read the device to see what it did.", EACH.as_secs()),
                    e => format!("`{command}` was sent and the session ended before the device had answered, so what it did is not known: {e}. Read the device to see."),
                });
            }
        }
    }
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
                    let Acted { said, ended, .. } =
                        s.wire.act(command, &[], EACH, Duration::ZERO).await;
                    if ended.is_err() || platform::refused(&said).is_some() {
                        left_out.push(format!("`{command}` (debugging may still be on)"));
                    }
                    sent.push(Exchange {
                        command: command.clone(),
                        output: said,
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
        None if !left_out.is_empty() => "Not everything was sent.".into(),
        None => "Sent, and the device refused none of it.".into(),
    };
    if !left_out.is_empty() {
        message.push_str(&format!(" Not sent or not taken: {}.", left_out.join(", ")));
    }
    t.message = message;
    say_unrecorded(t, &failures);
    stopped.is_none() && left_out.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortened_or_dressed_up_command_is_still_known() {
        for c in [
            "copy r s",
            "copy flash:x flash:startup-config",
            "st sh command id",
            "fi show /config/x.gz",
        ] {
            assert!(refusal(c).is_some(), "{c}");
        }
        for c in [
            "execute reb",
            "execute factoryr",
            "request system zero",
            "reload in 1 cancel",
        ] {
            assert!(cuts_off(c).is_some(), "{c}");
        }
        assert!(cuts_off("reload cancel").is_none() && light("reload cancel"));
        for c in [
            "no debug condition interface Gi1",
            "undebug condition 1",
            "debug dataplane packet-diag set filter off",
            "debug x | save off",
        ] {
            assert!(!light(c), "{c}");
        }
        for c in [
            "no debug all",
            "undebug all",
            "debug dataplane packet-diag set log off",
        ] {
            assert!(light(c), "{c}");
        }
    }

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
            "no terminal monitor",
            "no capture CAP1",
            "set platform software trace fman-fp active cft debug",
            "admin reload location 0/1/CPU0",
            "delete flash:tech-support-old.txt",
            "copy running-config flash:kept.cfg",
            "clear configuration lock",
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
            ("con", "propose_config_change"),
            ("edi", "propose_config_change"),
            ("comm", "propose_config_change"),
            ("roll running-config checkpoint x", "propose_config_change"),
            ("roll configuration last 1", "propose_config_change"),
            ("check rollback x", "propose_config_change"),
            ("run-script bootflash:x", "propose_config_change"),
            ("vlan database", "propose_config_change"),
            ("setup", "propose_config_change"),
            (
                "copy tftp://192.0.2.9/x running-config vrf management",
                "propose_config_change",
            ),
            ("copy flash:x ru", "propose_config_change"),
            ("exe rest config tftp x 192.0.2.9", "propose_config_change"),
            ("exe batch start", "propose_config_change"),
            ("admin configure", "propose_config_change"),
            ("copy run st", "propose_save_config"),
            ("copy run star", "propose_save_config"),
            (
                "copy running-config startup-config vrf management",
                "propose_save_config",
            ),
            ("exe cfg sav", "propose_save_config"),
            ("tcl", "terminal"),
            ("start sh", "terminal"),
            ("exe ss 192.0.2.9", "terminal"),
            ("admin", "terminal"),
            ("s key chain", "keys"),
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
        for c in ["c firewall policy", "se x y", "delete 5", "end", "n"] {
            assert!(refused_on(Platform::FortiOs, c).is_some(), "{c}");
        }
        for c in [
            "exe reboot",
            "execute reboot",
            "diagnose debug reset",
            "dia sys kill 11 1",
        ] {
            assert!(refused_on(Platform::FortiOs, c).is_none(), "{c}");
        }
        assert!(refused_on(Platform::Junos, "clear bgp neighbor").is_none());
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
        assert_eq!(class(&["reload cancel"]), (risk::Class::Medium, 0));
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
            "redundancy force-switchover",
            "clear log config",
            "clear logging",
            "request system zeroize",
        ] {
            assert_eq!(class(&["clear counters", c]), (risk::Class::High, 1), "{c}");
        }
    }

    #[test]
    fn a_question_about_saving_is_answered_no_before_the_one_that_confirms() {
        let asked = |p: Platform, command: &str, line: &str| {
            let line = line.to_ascii_lowercase();
            answers(p, command)
                .into_iter()
                .find(|(q, _)| line.contains(q.as_str()))
                .map(|(_, a)| String::from_utf8_lossy(a).to_string())
        };
        let said = |p: Platform, line: &str| asked(p, "reload", line);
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
            said(ios, "Do you want to save the configuration? (y/n)").as_deref(),
            Some("no\n")
        );
        assert_eq!(
            said(ios, "Erase flash: before copying? [confirm]").as_deref(),
            Some("n")
        );
        let delete = "delete /recursive flash:/old/a.bin";
        assert_eq!(
            asked(ios, delete, "Delete filename [/old/a.bin]?").as_deref(),
            Some("\n")
        );
        assert_eq!(asked(ios, delete, "Delete filename [b.bin]?"), None);
        let copy = "copy flash:a.bin ftp://192.0.2.9/";
        assert_eq!(
            asked(ios, copy, "Address or name of remote host [192.0.2.9]?").as_deref(),
            Some("\n")
        );
        assert_eq!(
            asked(ios, copy, "Destination filename [a.bin]?").as_deref(),
            Some("\n")
        );
        assert_eq!(asked(ios, copy, "Destination filename [b.bin]?"), None);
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

    #[test]
    fn a_read_beside_an_acting_command_carries_no_filter_and_no_key_is_printed() {
        let all =
            |v: &[&str]| normalise_commands(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(all(&["clear counters", "show running-config | include guess"]).is_err());
        assert!(all(&["clear counters", "show running-config | json"]).is_err());
        assert!(all(&["clear counters", "show interfaces"]).is_ok());
        assert!(one("execute api-user generate-key backup-api").is_err());
        assert!(one("exec api-u gen backup-api").is_err());
    }
}
