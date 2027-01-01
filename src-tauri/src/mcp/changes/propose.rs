use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BatchItem {
    pub(super) target: String,
    pub(super) commands: Vec<String>,
    #[serde(default)]
    pub(super) verify_commands: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProposeArgs {
    pub(super) target: Option<String>,
    pub(super) commands: Option<Vec<String>>,
    pub(super) reason: String,
    #[serde(default)]
    pub(super) verify_commands: Vec<String>,
    pub(super) batch: Option<Vec<BatchItem>>,
    #[serde(default)]
    pub(super) flows: Vec<FlowArg>,
    #[serde(default)]
    pub(super) ticket: Option<String>,
    #[serde(default)]
    pub(super) change_type: Option<String>,
    #[serde(default)]
    pub(super) window: Option<String>,
}

/// A flow of interest the proposal names: from a device or an address to
/// another.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FlowArg {
    pub(super) from: String,
    pub(super) to: String,
    #[serde(default)]
    pub(super) vrf: Option<String>,
    #[serde(default)]
    pub(super) protocol: Option<String>,
    #[serde(default)]
    pub(super) port: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SaveArgs {
    pub(super) target: String,
    pub(super) reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StatusArgs {
    pub(super) change_id: String,
}

/// The lines as the device should get them: one per entry (an entry
/// holding several lines is split), the framing the procedure types
/// itself left out, and a save refused with where to ask for one.
pub fn normalise(platform: Platform, commands: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for entry in commands {
        for line in entry.split('\n') {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() {
                continue;
            }
            // The device types each line through its line editor, and every
            // check here and the dialog judge it as text: the two agree only
            // for printable ASCII.
            if let Some(what) = show::not_text(line) {
                return Err(format!(
                    "`{}` was refused: it carries {what}, which a device's line editor acts on rather than taking as text, so the device could enter another line than the one shown. Lines are typed in printable ASCII only: one per entry or per newline, indented with spaces.",
                    show::shown(line.trim())
                ));
            }
            // A device's line editor acts on `?` the moment it arrives: it
            // prints help and redraws the line without it, so `commi?` runs
            // as `commi`. No platform takes one as text in a line typed.
            if line.contains('?') {
                return Err(format!(
                    "`{}` was refused: a device's line editor takes `?` as a request for help, not as text, so the line it ran would not be the one shown. Leave the `?` out.",
                    show::shown(line.trim())
                ));
            }
            if platform.framing(line) {
                continue;
            }
            let l = line.trim().to_ascii_lowercase();
            let saves = l == "write"
                || l == "wr"
                || l == "wr mem"
                || l.starts_with("write mem")
                || l.starts_with("write file")
                || l.starts_with("copy running-config startup-config")
                || l.starts_with("copy run start")
                || l.starts_with("execute cfg save")
                || (l.starts_with("save config") && platform != Platform::PanOs);
            if saves {
                return Err(format!("`{}` saves the configuration; saving is its own approval: call propose_save_config after the change.", line.trim()));
            }
            if platform == Platform::AristaEos {
                if let Some(why) = platform::eos::refused_line(line) {
                    return Err(why);
                }
            }
            // The first word, however it is parted from the next: a tab
            // after it is as good as a space to the device.
            if l.split_whitespace().next() == Some("do") && l.split_whitespace().count() > 1 {
                return Err(format!("`{}` runs an exec command from configuration mode; propose only configuration lines.", line.trim()));
            }
            // PAN-OS's configuration mode also loads, reverts and saves the
            // candidate every administrator shares, and runs operational
            // commands: those are the procedure's own, or none of a change's.
            if platform == Platform::PanOs
                && matches!(
                    l.split_whitespace().next(),
                    Some("run" | "load" | "revert" | "save" | "request" | "validate")
                )
            {
                return Err(format!("`{}` is not a configuration line: on PAN-OS a change proposes only the lines typed into the candidate (set, delete, and the like); loading, reverting, saving and committing the candidate are Corelens's own procedure, and operational commands are none of a change's.", line.trim()));
            }
            if platform == Platform::CiscoIosXr {
                if let Some(act) = l
                    .split_whitespace()
                    .next()
                    .and_then(platform::typed::xr_action)
                {
                    return Err(format!("`{}` is not a configuration line: on IOS XR it stands for `{act}`, which Corelens's own procedure types where it is needed. Propose only configuration lines, each command written out in full.", show::shown(line.trim())));
                }
            }
            // Removing a key pair asks the device to confirm first, and a
            // push never answers a question: the line would wait there.
            let w = diff::crypto_spelled(&l);
            if w.len() >= 3 && w[0] == "crypto" && w[1] == "key" && w[2] == "zeroize" {
                return Err(format!("`{}` was refused: removing a key pair asks the device to confirm before the key goes, a question Corelens never answers, so the line would be left waiting on the device. Remove the key by hand.", show::shown(line.trim())));
            }
            if let Some(verb) = exec_verb(platform, &l) {
                return Err(format!("`{}` is not a configuration line: {verb} runs as a privileged command from configuration mode on this platform, outside every check of what a change writes. Propose only configuration lines; a save is its own approval (propose_save_config).", show::shown(line.trim())));
            }
            if platform == Platform::CiscoAsa {
                if let Some(why) = diff::asa_unmodelled(line) {
                    return Err(format!(
                        "`{}` was refused: {why}.",
                        show::shown(line.trim())
                    ));
                }
                // The device printed this value only as its mask: typed, the
                // line would set the secret to the mask itself, while the
                // dialog shows it redacted and the read afterwards matches it.
                if diff::masked(line) {
                    return Err(format!("`{}` was refused: it holds {}, which the ASA prints in place of a secret it keeps; typed, it would set the secret to those asterisks. Give the value itself, or leave the line out.", show::shown(line.trim()), diff::ASA_MASK));
                }
            }
            out.push(line.to_string());
        }
    }
    // A mark the gate left, typed back, would set the secret to the mark.
    secret_lines::refuse_marks(&out)?;
    if platform == Platform::FortiOs {
        if let Some(why) = platform::fortios_refused_line(&out) {
            return Err(format!("{why}."));
        }
    }
    if out.is_empty() {
        return Err("There are no configuration lines to propose.".into());
    }
    if out.len() > 200 {
        return Err(format!(
            "{} lines is more than one proposal takes (200); split it.",
            out.len()
        ));
    }
    Ok(out)
}

/// The privileged commands a platform runs as they are from configuration
/// mode, as the first word of a line (`l`, lower case) may abbreviate them:
/// copying, saving or loading a configuration, deleting or renaming a file,
/// reloading, and running commands on another unit. ASA, EOS and NX-OS take
/// them there without `do`, and AOS-CX takes some. IOS refuses them in
/// configuration mode, where a proposal of one is held back by its risk
/// instead. Each needs at least the letters that tell it from the
/// configuration commands beginning the same way.
pub(super) fn exec_verb(platform: Platform, l: &str) -> Option<&'static str> {
    if !matches!(
        platform,
        Platform::CiscoNxOs | Platform::ArubaOsCx | Platform::AristaEos | Platform::CiscoAsa
    ) {
        return None;
    }
    let mut words = l.split_whitespace();
    let first = words.next()?;
    const VERBS: [(&str, usize); 14] = [
        ("copy", 3),
        ("write", 2),
        ("configure", 4),
        ("delete", 3),
        ("erase", 3),
        ("format", 4),
        ("rename", 3),
        ("reload", 3),
        ("more", 3),
        ("mkdir", 2),
        ("rmdir", 2),
        ("fsck", 3),
        ("cd", 2),
        ("dir", 3),
    ];
    if let Some((verb, _)) = VERBS
        .iter()
        .find(|(verb, least)| first.len() >= *least && verb.starts_with(first))
    {
        return Some(verb);
    }
    // `failover exec` and `cluster exec` run a command on another unit.
    if matches!(first, "failover" | "cluster")
        && words
            .next()
            .is_some_and(|w| w.len() >= 2 && "exec".starts_with(w))
    {
        return Some(if first == "failover" {
            "failover exec"
        } else {
            "cluster exec"
        });
    }
    None
}

/// A device ready to be worked on: logged in, privileged, identified,
/// every exchange with it recorded.
pub(super) struct Session<'s> {
    pub(super) wire: Wire<'s>,
    /// What its version banner identified it as.
    pub(super) family: Family,
    pub(super) platform: Platform,
    pub(super) label: String,
    pub(super) address: String,
    /// The port it was dialled on, and whether the device keeps it itself.
    pub(super) port: u16,
    pub(super) port_kept: bool,
    /// Who it is logged in as, where the procedure needs it.
    pub(super) admin: platform::Admin,
}

/// What a session's exchanges are recorded under: the change, the step of
/// it, and the secrets the records are held to.
#[derive(Clone, Copy)]
pub(super) struct For<'a> {
    pub(super) change: &'a str,
    pub(super) step: &'static str,
    pub(super) secrets: &'a redact::Secrets,
}

impl Session<'_> {
    /// Where it was dialled, as a person reads it.
    pub(super) fn place(&self) -> String {
        crate::device_port::place(&self.address, self.port)
    }
}

/// A session for the push or the save of a proposal, on the device the
/// proposal read and on no other. It is dialled at the address and port the
/// proposal was made on, whatever entry of the project lists that address:
/// an approval names one device, and an entry that lists both switches of
/// a pair would otherwise send the second switch's change to the first.
/// Where that is no longer where the session goes (the device's address or
/// its port was changed in the project since), nothing is dialled; where
/// the device answering is another platform, the session is closed before
/// anything else is sent.
pub(super) async fn open_approved<'h>(
    host: &Host<'h>,
    project_id: &str,
    t: &Target,
    rec: For<'_>,
) -> Result<Session<'h>, String> {
    let login = login_as_read(host, project_id, t).map_err(|e| {
        format!(
            "{}. Nothing was sent to it. Propose it again",
            e.trim_end_matches('.')
        )
    })?;
    let s = open_login(host, project_id, login, CHANGE_USE, rec).await?;
    if s.address != t.address || s.port != t.port || s.platform != t.platform {
        let at = s.place();
        s.wire.close().await;
        return Err(format!(
            "{} was proposed at {} as {}, and the session reached {} ({}), which identifies as {}; nothing else was sent to it. Propose it again",
            t.device,
            t.place(),
            t.platform.name(),
            s.label,
            at,
            s.platform.name()
        ));
    }
    Ok(s)
}

/// The login for the device of a change, at the address and port it was
/// read on and nowhere else.
fn login_as_read(
    host: &Host<'_>,
    project_id: &str,
    t: &Target,
) -> Result<super::super::Prepared, String> {
    // By the address the change was made on: an entry that lists two
    // switches of a pair is still two devices, and the change was made on
    // one of them.
    let moved = |now: &str| {
        format!("{} is at {now} in the project now, not at {}, where the change was made, so Corelens did not dial it", t.device, t.address)
    };
    let login = match super::super::login_at(
        host.state,
        project_id,
        &t.device,
        &t.address,
        (t.port, t.port_kept),
        host.ssh_port,
    ) {
        Ok(login) => login,
        // No entry lists that address any more: where the device is now,
        // if the project still has it under its name.
        Err(gone) => {
            return Err(
                match super::super::login_for(host.state, project_id, &t.device, host.ssh_port) {
                    Ok(now) if now.address != t.address => moved(&now.address),
                    _ => gone,
                },
            )
        }
    };
    if login.address != t.address {
        return Err(moved(&login.address));
    }
    if login.port != t.port {
        return Err(super::super::moved_port(
            &t.device, &t.address, login.port, t.port,
        ));
    }
    Ok(login)
}

/// A session on the device a change was made on, and on no other. Its
/// address and port are resolved in the project as it is now: where that no
/// longer leads to where the change was made, nothing is dialled, and
/// where the device answering does not identify as the platform the
/// change was made on, the session is closed before anything else is sent.
pub(super) async fn open_target<'h>(
    host: &Host<'h>,
    project_id: &str,
    t: &Target,
    purpose: &str,
    rec: For<'_>,
) -> Result<Session<'h>, String> {
    let login = login_as_read(host, project_id, t)?;
    let mut s = open_login(host, project_id, login, purpose, rec).await?;
    // Read as the change's own reads were, so that what is read now
    // compares with what was read then.
    s.wire
        .read_baseline_as(platform::baseline_reads(t.platform, &t.commands));
    if s.address != t.address || s.port != t.port || s.platform != t.platform {
        let at = s.place();
        s.wire.close().await;
        return Err(format!(
            "{} ({}) identifies as {}, not as {}, the platform the change was made on",
            t.device,
            at,
            s.platform.name(),
            t.platform.name()
        ));
    }
    Ok(s)
}

/// A session on the device `login` was prepared for, at its address and
/// port, its login written to the credential-use log as being for
/// `purpose`.
pub(super) async fn open_login<'h>(
    host: &Host<'h>,
    project_id: &str,
    login: super::super::Prepared,
    purpose: &str,
    rec: For<'_>,
) -> Result<Session<'h>, String> {
    let super::super::Prepared {
        device,
        address,
        port,
        port_kept,
        chain,
    } = login;
    let place = crate::device_port::place(&address, port);
    let store = crate::discovery::load_host_keys(host.state)?;
    let logins: Vec<_> = chain.iter().map(|(_, c)| c.clone()).collect();
    for (id, _) in chain.iter().take(1) {
        crate::vault_commands::note_use(host.state, Some(project_id), id, purpose, &place);
    }
    let options = SshOptions {
        port,
        connect_timeout: CONNECT,
        command_timeout: crate::device_wait::command(),
        ..SshOptions::default()
    };
    // Under a device's timer its own allowance is shorter.
    let limit = crate::device_wait::login();
    let connected = tokio::time::timeout(
        limit,
        connect_first_accepted(&address, &logins, options, Arc::clone(&store), None),
    )
    .await;
    crate::discovery::persist_host_keys_to(host.state, &store);
    crate::mcp::first_contact(host.state, project_id, &host.source.describe(), &store);
    let (dev, which) = match connected {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => return Err(show::explain(&address, port, &e)),
        Err(_) => {
            return Err(format!(
                "{} ({place}) did not finish logging in within {}s. Is the VPN still connected?",
                device.label(),
                limit.as_secs()
            ))
        }
    };
    // From here every exchange is recorded, the identification included.
    let actor = if rec.step == "proposal" {
        host.source.describe()
    } else {
        ledger::CORELENS.to_string()
    };
    let trail = Trail {
        state: host.state,
        project_id: project_id.to_string(),
        change: rec.change.to_string(),
        step: rec.step,
        actor,
        secrets: rec.secrets.clone(),
    };
    // The device this session reaches, by the name discovery found at the
    // address dialled where an entry lists more than one device.
    let name = super::super::project::name_at(&device, &address);
    let mut dev = Wire::new(dev, &name, (&address, port), trail);
    // One spelling at a time, and only those worth asking of what has
    // answered so far.
    let mut probe = corelens_discover::dialect::VersionProbe::new();
    while let Some(spelling) = probe.next_command() {
        probe.answered(dev.run(spelling).await.unwrap_or_default());
    }
    let mut version = probe.into_banner();
    let family = corelens_discover::dialect::family_of(&version);
    // FortiOS is known from its refusal of `show version`; its own status
    // read names the product, and only a FortiGate takes FortiOS's
    // procedure.
    if family == Family::FortiOs && !platform::names_fortigate(&version.to_ascii_lowercase()) {
        let status = dev.run("get system status").await.unwrap_or_default();
        version = format!("{version}\n{status}");
    }
    let platform = match platform::identify(family, &version) {
        Ok(p) => p,
        Err(why) => {
            dev.close().await;
            return Err(format!("{} ({place}) is not a platform Corelens can change: {why}. Nothing else was sent to it. Supported: {}.", device.label(), Platform::supported()));
        }
    };
    // Configuration mode needs privilege on the platforms that have enable.
    if platform.cisco_like() && !dev.enabled() {
        let enable = logins.get(which).and_then(|c| c.enable_password.clone());
        let _ = dev.enable(enable.as_ref()).await;
    }
    // An ASA is changed only in single-context mode and never as the
    // standby of a failover pair: both read in every session, before
    // anything else is sent.
    if platform == Platform::CiscoAsa {
        let mut said = Vec::new();
        for command in platform::asa::STANDING {
            said.push(dev.run(command).await.unwrap_or_default());
        }
        if let Some(why) = platform::asa::refusal(&said[0], &said[1]) {
            dev.close().await;
            return Err(format!(
                "{} ({address}) is not changed by Corelens: {why}. Nothing else was sent to it.",
                device.label()
            ));
        }
    }
    // Configuration mode answers in `set` lines in this session: a setting
    // of the session, not of the device. `show config running` prints its
    // tree all the same ([`platform::panos_text`]).
    if platform == Platform::PanOs {
        let _ = dev.run("set cli config-output-format set").await;
    }
    let admin = platform::Admin::of(
        platform,
        logins
            .get(which)
            .map(|c| c.username.as_str())
            .unwrap_or_default(),
        &version,
    );
    Ok(Session {
        wire: dev,
        family,
        platform,
        label: name,
        address,
        port,
        port_kept,
        admin,
    })
}

pub(super) async fn read_running(s: &mut Session<'_>) -> Result<String, String> {
    // The blocks the change touches, where the session was given them;
    // the whole configuration where one of them is refused on its own.
    if let Some(reads) = s.wire.baseline().map(<[String]>::to_vec) {
        let mut parts = Vec::new();
        for read in &reads {
            let out = s.wire.run(read).await.map_err(|e| e.to_string())?;
            if platform::refused(&out).is_some() {
                break;
            }
            parts.push(out);
        }
        if parts.len() == reads.len() {
            return Ok(platform::joined_blocks(&parts));
        }
    }
    let out = s
        .wire
        .run(s.platform.running_command())
        .await
        .map_err(|e| e.to_string())?;
    if let Some(why) = platform::refused(&out) {
        return Err(format!(
            "{} would not show its configuration: {why}",
            s.label
        ));
    }
    if s.platform == Platform::PanOs {
        return platform::panos_text::as_set_lines(&out);
    }
    Ok(out.replace("\r\n", "\n"))
}

/// The lines of one device's change as they were given: kept in memory for
/// the push alone, never written anywhere. The record keeps them through
/// the gate. Beside them, the checks planned for the device, as they are
/// sent.
pub(super) struct Lines {
    pub(super) commands: Vec<String>,
    pub(super) checks: checks::Planned,
    /// The devices the change reaches, read before and after it in logins
    /// of their own.
    pub(super) neighbours: Vec<impact_source::Neighbour>,
}

/// What a proposal's blast radius is read from: the project's newest
/// collection run, the flows of interest and the diagram's devices.
pub(super) struct Radius<'a> {
    pub(super) run: Option<&'a impact_source::Source>,
    pub(super) flows: &'a [corelens_impact::paths::Flow],
    pub(super) diagram: &'a [super::super::project::Device],
}

/// One device's proposal: read what is running and say what would change,
/// plan its checks from that, the lines and the project's newest
/// collection run, and say what the change reaches over that run. A
/// device whose change reaches another device, an adjacency, an FHRP peer
/// or a flow, or has a line whose reach cannot be assessed, is high risk.
pub(super) async fn plan_target(
    host: &Host<'_>,
    project_id: &str,
    id: &str,
    seq: u32,
    item: &BatchItem,
    radius: &Radius<'_>,
    secrets: &redact::Secrets,
) -> Result<(Target, String, Lines), String> {
    let run = radius.run;
    // What no platform would take is refused before anything is dialled.
    for v in &item.verify_commands {
        show::precheck(v).map_err(|e| format!("verify command {e}"))?;
    }
    let login = super::super::login_for(host.state, project_id, &item.target, host.ssh_port)?;
    not_held(
        host.state,
        login.device.label(),
        &login.address,
        login.port,
        None,
    )?;
    let mut s = open_login(
        host,
        project_id,
        login,
        CHANGE_USE,
        For {
            change: id,
            step: "proposal",
            secrets,
        },
    )
    .await?;
    // The run's device at this address on another port is another box.
    let run = run.map(|r| r.as_dialled(&s.label, &s.address, s.port));
    let run = run.as_deref();
    // Read as the change will be read before and after its push.
    let reads = normalise(s.platform, &item.commands)
        .ok()
        .and_then(|c| platform::baseline_reads(s.platform, &c));
    s.wire.read_baseline_as(reads);
    let read = read_running(&mut s).await;
    let staged = match read {
        Err(e) => Err(e),
        Ok(running) => match (s.platform, platform::fortios_cfg_save(&running)) {
            (Platform::FortiOs, platform::CfgSave::Revert(timeout)) => Err(format!(
                "The change for {} cannot be proposed: {}.",
                s.label,
                platform::fortios_revert_refused(timeout)
            )),
            _ => normalise(s.platform, &item.commands).map(|c| (running, c)),
        },
    };
    // A line that sets a secret is taken only with the device's own stored
    // form of it, or with the slot the engineer fills in at approval.
    let staged = staged.and_then(|(running, c)| {
        secret_lines::check(&c, &running, secrets).map(|slots| (running, c, slots))
    });
    // A key made under a name the device has a key under already makes IOS
    // ask whether to replace it, which a push never answers: refused now,
    // from a read, before anything is typed.
    let staged = match staged {
        Ok((running, c, slots)) => {
            let mut cli = platform::Cli::new(&mut s.wire);
            let keys = platform::keys_already_there(&mut cli, s.platform, &c, &running).await;
            let _ = cli.take();
            keys.map(|()| (running, c, slots)).map_err(|why| {
                format!(
                    "The change for {} cannot be proposed: {}.",
                    s.label,
                    gate_line(&why, secrets)
                )
            })
        }
        Err(e) => Err(e),
    };
    // The checks are planned in this same session, before anything is
    // typed, so a check the device does not answer in a form it can be
    // compared in is left out before approval, saying why.
    let planned_here = match &staged {
        Ok((running, commands, _)) => {
            let aliases = verify::aliases(
                s.platform,
                running.lines().chain(commands.iter().map(String::as_str)),
            );
            let vetted: Result<Vec<String>, String> = item
                .verify_commands
                .iter()
                .map(|v| verify::vet(s.family, s.platform, v, &aliases).map(|r| r.command))
                .collect();
            match vetted {
                Ok(verify_commands) => {
                    let mut planned = checks::plan(
                        s.platform,
                        &s.label,
                        &s.address,
                        running,
                        commands,
                        &verify_commands,
                        run,
                        secrets,
                    );
                    let options = check_options(host);
                    let mut cli = platform::Cli::new(&mut s.wire);
                    checks::leave_out_unanswered(
                        &mut cli,
                        &mut planned,
                        s.platform,
                        &options,
                        secrets,
                    )
                    .await;
                    Some(planned)
                }
                // Refused with its reason below.
                Err(_) => None,
            }
        }
        Err(_) => None,
    };
    // Where the platform edits a candidate, the lines are typed into it in
    // this same session, the device's own diff read, and the candidate
    // discarded: nothing is committed before approval. Only lines that can
    // be shown for approval are typed.
    let tried = match &staged {
        // A line waiting for the engineer's value is not typed before it.
        Ok((_, commands, slots))
            if slots.is_empty()
                && platform::typed::has_trial(s.platform)
                && redact::gate_lines(commands, secrets)
                    .iter()
                    .all(Result::is_ok) =>
        {
            let mut cli = platform::Cli::new(&mut s.wire);
            let (end, diff) = platform::typed::trial(&mut cli, s.platform, commands).await;
            Some((end, diff, cli.take()))
        }
        _ => None,
    };
    s.wire.close().await;
    let (running, commands, secret_slots) = staged?;
    let trial = match tried {
        None => None,
        Some((platform::typed::TrialEnd::Refused { line, why }, _, _)) => {
            return Err(format!(
                "The change for {} cannot be proposed: the device refused `{}` when it was typed into its candidate configuration ({}). The candidate was discarded and nothing was committed. Correct or leave out that line.",
                s.label,
                gate_line(&line, secrets),
                gate_line(&why, secrets)
            ));
        }
        Some((end, diff, exchanges)) => Some(platform::typed::Trial {
            command: platform::typed::trial_frame(s.platform)
                .map(|(_, read, _)| read.to_string())
                .unwrap_or_default(),
            diff: gate(&diff, secrets),
            note: match end {
                platform::typed::TrialEnd::NotRun(why) => gate_line(&why, secrets),
                _ => String::new(),
            },
            exchanges: gate_exchanges(exchanges, secrets),
        }),
    };
    // Held to this platform's list now that it is known; the push holds
    // each one to it again before sending it.
    let aliases = verify::aliases(
        s.platform,
        running.lines().chain(commands.iter().map(String::as_str)),
    );
    let verify: Vec<verify::Rated> = item
        .verify_commands
        .iter()
        .map(|v| {
            verify::vet(s.family, s.platform, v, &aliases)
                .map_err(|e| format!("verify command {e}"))
        })
        .collect::<Result<_, _>>()?;
    let path = if s.platform.cisco_like() {
        risk::management_path(&running, &s.address)
    } else {
        risk::ManagementPath {
            address: s.address.clone(),
            ..Default::default()
        }
    };
    // The engineer approves the lines as shown: a line the gate cannot
    // make safe would be shown as the mark alone, and approving it would
    // send what nobody read.
    let shown = redact::gate_lines(&commands, secrets);
    if let Some(n) = shown.iter().position(Result::is_err) {
        return Err(format!(
            "Line {} of the change for {} cannot be shown for approval: once the passwords, keys and community strings Corelens recognises are taken out, it still looks as if it holds one (such as a password hash cut short), and a line the engineer cannot read is not proposed. Give the secret whole, in the form the platform's own configuration writes it, or set it by hand.",
            n + 1,
            s.label
        ));
    }
    // A line waiting for the engineer's value holds none yet: it is shown
    // as proposed, so the dialog says where the value goes.
    let shown_commands: Vec<String> = shown
        .into_iter()
        .enumerate()
        .map(|(n, l)| {
            if secret_slots.contains(&n) {
                commands[n].clone()
            } else {
                l.unwrap_or_else(|_| redact::MARK.to_string())
            }
        })
        .collect();
    let mut assessment = risk::assess(s.platform, &commands, &path);
    assessment.summary = gate_line(&assessment.summary, secrets);
    for h in &mut assessment.hard_blocks {
        h.command = shown_line(&commands, &shown_commands, &h.command, secrets);
        h.risk = gate_line(&h.risk, secrets);
    }
    let mut rollback_note = String::new();
    let (predicted, predicted_is_model) = if s.platform.cisco_like() {
        let dialect = s.platform.dialect();
        let before = diff::parse(&running);
        let after = diff::apply_in(dialect, &before, &commands);
        // On ASA a change whose reverse could not put an access list back
        // in its order is not proposed: it could only be rolled back out
        // of order. A reverse line holding a value the device shows as
        // `*****` cannot be typed, and the card says so before approval.
        if dialect == diff::Dialect::Asa {
            let back = diff::reverse_in(dialect, &before, &after).map_err(|why| format!("The change for {} cannot be proposed: {why}. Propose the entries so that each keeps its place, or change the list by hand.", s.label))?;
            let by_hand: Vec<String> = back
                .iter()
                .filter(|l| diff::masked(l))
                .map(|l| gate_line(l.trim(), secrets))
                .collect();
            if !by_hand.is_empty() {
                rollback_note = format!(" Taking it back would mean typing {}, a value the ASA shows only as *****: that line is never typed, so a rollback of this change by its reverse lines is not offered and the value has to be restored by hand.", by_hand.iter().map(|l| format!("`{l}`")).collect::<Vec<_>>().join(", "));
            }
        }
        (diff::tree_diff(&before, &after), true)
    } else {
        (
            commands
                .iter()
                .map(|c| DiffLine {
                    mark: "+".into(),
                    text: c.clone(),
                })
                .collect(),
            false,
        )
    };
    let texts = gate_lines(
        &predicted
            .iter()
            .map(|d| d.text.as_str())
            .collect::<Vec<_>>(),
        secrets,
    );
    let predicted = predicted
        .into_iter()
        .zip(texts)
        .map(|(d, text)| DiffLine { mark: d.mark, text })
        .collect();
    let touches_secret = shown_commands != commands;
    let undo =
        (s.platform == Platform::FortiOs).then(|| fortios_undo(&running, &commands, secrets));
    let verify_commands: Vec<String> = verify.iter().map(|v| v.command.clone()).collect();
    let mut planned = planned_here.unwrap_or_else(|| {
        checks::plan(
            s.platform,
            &s.label,
            &s.address,
            &running,
            &commands,
            &verify_commands,
            run,
            secrets,
        )
    });
    let kept = match run.and_then(|r| r.device(&s.label, &s.address).map(|d| (r, d))) {
        Some((r, d)) => {
            impact_source::kept_running(host.state, r, d, s.platform).unwrap_or_else(|e| {
                crate::applog::warn(
                    "change",
                    &format!("change {id}: the run's kept configuration could not be read: {e}"),
                );
                None
            })
        }
        None => None,
    };
    let ports = |d: &super::super::project::Device, address: &str| match host.state.db.lock() {
        Ok(conn) => crate::device_port::of_device(
            &conn,
            project_id,
            radius.diagram,
            d,
            address,
            host.ssh_port,
        ),
        Err(_) => host.ssh_port,
    };
    let ask = impact_source::Ask {
        label: &s.label,
        address: &s.address,
        running: &running,
        kept: kept.as_deref(),
        mapped: &planned.mapped,
        touched: &planned.touched,
        expected: &planned.expected,
        flows: radius.flows,
        diagram: radius.diagram,
        ports: &ports,
        class_by_text: assessment.class,
        now_ms: now_ms(),
        secrets,
    };
    let (blast, mut neighbours) = impact_source::blast_radius(run, &ask);
    if !blast.raised.is_empty() && assessment.class != risk::Class::High {
        assessment.class = risk::Class::High;
        assessment.summary = format!("{} {}", assessment.summary, raised_because(&blast))
            .trim()
            .to_string();
    }
    let timer = size_timer(
        s.platform,
        &running,
        commands.len(),
        &mut planned,
        &verify,
        &mut neighbours,
    )
    .map_err(|e| {
        format!(
            "The change for {} cannot be proposed: {e}. Propose it in smaller parts.",
            s.label
        )
    })?;
    // The command as it will be typed, naming this change where it does.
    let timer = timer.map(|mut t| {
        t.command = t.command.replace(safety::CHANGE_ID, id);
        t
    });
    let mut plan = planned.plan.clone();
    plan.neighbours = neighbours
        .iter()
        .map(|n| checks::NeighbourPlan {
            device: n.label.clone(),
            address: n.address.clone(),
            port: Some(n.port).filter(|p| *p != 22),
            steps: n.planned.plan.steps.clone(),
        })
        .collect();
    let check_plan = Some(plan);
    let lines = Lines {
        commands,
        checks: planned,
        neighbours,
    };
    let typed = platform::typed::typed(
        s.platform,
        id,
        &shown_commands,
        timer.as_ref().map(|t| t.minutes),
        &s.admin,
    );
    let target = Target {
        seq,
        device: s.label,
        address: s.address,
        port: s.port,
        port_kept: s.port_kept,
        platform: s.platform,
        platform_name: s.platform.name().into(),
        commands: shown_commands,
        touches_secret,
        verify_commands: verify
            .iter()
            .map(|v| gate_line(&v.command, secrets))
            .collect(),
        verify_ratings: verify.iter().map(|v| v.rating).collect(),
        assessment,
        predicted,
        predicted_is_model,
        rollback_plan: format!(
            "{}{rollback_note}",
            safety::sentence_for(s.platform, timer.as_ref(), &running)
        ),
        status: TargetStatus::Pending,
        message: String::new(),
        checkpoint: None,
        snapshot: gate(&running, secrets),
        actual: Vec::new(),
        push: Vec::new(),
        verification: Vec::new(),
        rollback: Vec::new(),
        read_back: Vec::new(),
        confirm_by_ms: None,
        read_back_at_ms: None,
        read_back_found: None,
        check_plan,
        checks: None,
        updated_ms: now_ms(),
        after: String::new(),
        mechanism: None,
        preview: None,
        also_undoes: Vec::new(),
        failed_mechanisms: Vec::new(),
        timer,
        safety_net: Some(safety::net_for(s.platform, &running)),
        blast_radius: Some(blast),
        typed,
        trial,
        secret_slots,
        undo,
    };
    Ok((target, running, lines))
}

/// How a FortiOS change would be undone, worked out before it is pushed
/// from the blocks read for the proposal and what its lines would leave of
/// them ([`forti_undo::predict`]).
fn fortios_undo(running: &str, commands: &[String], secrets: &redact::Secrets) -> Undo {
    match forti_undo::predict(running, commands) {
        Ok(lines) if lines.is_empty() => Undo {
            automatic: true,
            how: "These lines leave the blocks they touch as they are, so there is nothing to undo.".into(),
            lines,
        },
        Ok(lines) => Undo {
            automatic: true,
            how: "By a counter-change of its own, offered after the push as a rollback that needs its own approval: in a configuration transaction, every setting the change alters is set back to the value it had (a secret in the device's own encrypted form), every setting it adds is unset, every entry it creates is deleted and every entry it deletes is made again in its place. It is worked out again from the blocks read before and after the push, which Corelens keeps in memory until it is closed. No reboot and no revision restore. The lines below are what it would type if the push does what the lines say.".into(),
            lines: gate_lines(&lines, secrets),
        },
        Err(why) => Undo {
            automatic: false,
            how: format!(
                "Corelens could not work out how to undo this change: {}. Once committed it cannot be taken out by Corelens: FortiOS keeps no copy Corelens restores, and its revision restore reboots the unit, which Corelens never proposes. It would have to be taken out by hand.",
                gate_line(&why, secrets)
            ),
            lines: Vec::new(),
        },
    }
}

/// The device's own confirm timer for one device of a proposal, where it
/// runs one: sized from the planned checks by their weights, and from the
/// devices the change reaches, each a login of its own and its planned
/// reads, which are read after the push and before the confirm. The
/// checks that do not fit inside the platform's longest are left out of
/// the plan and named; a device the change reaches is never left out, so
/// where its reads do not fit the change does not either. Every check is
/// rated either way, so the dialog shows a probe as one.
pub(super) fn size_timer(
    platform: Platform,
    running: &str,
    lines: usize,
    planned: &mut checks::Planned,
    rated: &[verify::Rated],
    neighbours: &mut [impact_source::Neighbour],
) -> Result<Option<safety::Timer>, String> {
    let allowances = planned.rate(rated);
    let reached: i64 = neighbours
        .iter_mut()
        .map(|n| safety::LOGIN_MS + n.planned.rate(&[]).iter().map(|&ms| ms.max(0)).sum::<i64>())
        .sum();
    let Some(range) = safety::net(platform)
        .timer
        .filter(|_| safety::has_timer(platform, running))
    else {
        return Ok(None);
    };
    let sized = safety::size(&range, lines, &allowances, reached)?;
    let why = format!(
        "it would not be read and compared inside the device's timer, which is at most {} {}",
        range.max, range.unit
    );
    let mut dropped = Vec::new();
    for &i in &sized.dropped {
        if let Some(step) = planned.plan.steps.get(i) {
            dropped.push(step.command.clone());
        }
        planned.drop_check(i, why.clone());
    }
    if !dropped.is_empty() {
        let note = format!(
            "To fit inside the device's timer, these checks are left out: {}.",
            dropped
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        planned.plan.note = if planned.plan.note.is_empty() {
            note
        } else {
            format!("{} {note}", planned.plan.note)
        };
    }
    Ok(Some(safety::timer(&range, &sized, dropped)))
}

/// Why the blast radius made a device high risk, in words that name no
/// device: what a device prints is never part of a sentence.
pub(super) fn raised_because(b: &impact_source::BlastRadius) -> String {
    let mut why = Vec::new();
    for r in &b.raised {
        why.push(match r {
            impact_source::Raise::ReachesDevices => "it reaches other devices",
            impact_source::Raise::Adjacency => "a routing adjacency depends on what it touches",
            impact_source::Raise::FhrpPeer => "a gateway group's other member depends on it",
            impact_source::Raise::Flow => "a flow of interest changes or stops",
            impact_source::Raise::Unknown => "what a line reaches cannot be assessed",
        });
    }
    if why.is_empty() {
        return String::new();
    }
    format!("High risk by what it reaches: {}.", why.join("; "))
}

/// Waits for the engineer, the clock, or the call going away.
pub(super) async fn await_decision(
    host: &Host<'_>,
    hub: &ChangeHub,
    change: &mut Change,
) -> Option<Decision> {
    let (tx, rx) = oneshot::channel();
    if let Ok(mut w) = hub.waiting.lock() {
        w.insert(change.id.clone(), tx);
    }
    record(host, change);
    let mut guard = Waiting {
        hub,
        id: change.id.clone(),
        armed: true,
        host,
    };
    let left = Duration::from_millis((change.deadline_ms - now_ms()).max(0) as u64);
    let decided = tokio::time::timeout(left, rx).await;
    guard.armed = false;
    if let Ok(mut w) = hub.waiting.lock() {
        w.remove(&change.id);
    }
    change.decided_ms = Some(now_ms());
    match decided {
        Ok(Ok(d)) => {
            change.decided_by = "operator".into();
            Some(d)
        }
        _ => {
            change.status = ChangeStatus::TimedOut;
            change.decided_by = "timeout".into();
            change.note = format!(
                "No decision within {}; treated as denied.",
                counted(
                    ((change.deadline_ms - change.created_ms) / 60_000).max(0) as usize,
                    "minute",
                    "minutes"
                )
            );
            for t in &mut change.targets {
                t.status = TargetStatus::Denied;
            }
            record(host, change);
            note_decision_logged(
                host,
                change,
                &[],
                &[],
                &super::super::vault_secrets(host.state),
            );
            None
        }
    }
}

/// `propose_config_change`.
pub async fn propose(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    propose_as(host, project_id, arguments, new_id()).await
}

/// A proposal whose id the caller chose — a diagnosis's fix plan names the
/// change of each step before the step waits for its decision.
pub async fn propose_as(host: &Host<'_>, project_id: &str, arguments: &Value, id: String) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = propose_inner(host, project_id, arguments, &mut raw, id).await;
    raw
}

/// A fresh change id.
pub fn fresh_id() -> String {
    new_id()
}

pub(super) async fn propose_inner(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    raw: &mut Raw,
    id: String,
) -> Result<String, String> {
    crate::policy::permit_changes()?;
    let hub = host
        .changes
        .ok_or("Configuration changes are not available from here.")?;
    let args: ProposeArgs = tools::args("propose_config_change", arguments)?;
    let items: Vec<BatchItem> = match (args.batch, args.target, args.commands) {
        (Some(b), None, None) if !b.is_empty() => b,
        (None, Some(target), Some(commands)) => vec![BatchItem {
            target,
            commands,
            verify_commands: args.verify_commands,
        }],
        _ => {
            return Err(
                "propose_config_change: give either target and commands, or batch (not both)."
                    .into(),
            )
        }
    };
    if args.reason.trim().is_empty() {
        return Err("propose_config_change: say why in reason.".into());
    }
    if args.flows.len() > 10 {
        return Err("propose_config_change: name at most 10 flows.".into());
    }
    let asked = record::Request::as_proposed(
        args.ticket.as_deref(),
        args.change_type.as_deref(),
        args.window.as_deref(),
    )
    .map_err(|e| format!("propose_config_change: {e}"))?;
    if args.flows.iter().any(|f| {
        f.from.trim().is_empty() || f.to.trim().is_empty() || f.from.len() > 255 || f.to.len() > 255
    }) {
        return Err("propose_config_change: each flow needs from and to, a device or an address, each at most 255 characters.".into());
    }
    if host
        .state
        .vault_key
        .lock()
        .map(|k| k.is_none())
        .unwrap_or(true)
    {
        return Err(super::super::vault_closed(
            host.state,
            "no login can be used and nothing can be proposed",
            ", then ask again.",
        ));
    }
    let mut secrets = super::super::vault_secrets(host.state);
    let proposer = host.source.describe();
    ledger::note_logged(
        host.state,
        &secrets,
        Some(project_id),
        "change.proposed",
        &proposer,
        json!({ "change": id, "kind": Kind::Change, "source": host.source.kind(), "reason": args.reason.trim(), "devices": items.iter().map(|i| i.target.as_str()).collect::<Vec<_>>() }),
    );
    // The checks are planned from the newest collection run, read from the
    // database only; a run that cannot be read is planned as none.
    let run = match impact_source::newest(host.state, project_id) {
        Ok(run) => run,
        Err(e) => {
            crate::applog::warn(
                "change",
                &format!(
                    "change {id}: the newest collection run could not be read for its checks: {e}"
                ),
            );
            None
        }
    };
    let proposed: Vec<corelens_impact::paths::Flow> = args
        .flows
        .iter()
        .map(|f| corelens_impact::paths::Flow {
            from: f.from.trim().to_string(),
            to: f.to.trim().to_string(),
            vrf: f.vrf.clone(),
            protocol: f.protocol.clone(),
            port: f.port,
            origin: corelens_impact::paths::Origin::Proposal,
        })
        .collect();
    let flows = if run.is_some() {
        impact_source::flows_of_interest(host.state, project_id, &proposed)
    } else {
        Vec::new()
    };
    let diagram = impact_source::diagram(host.state, project_id)?;
    let radius = Radius {
        run: run.as_ref(),
        flows: &flows,
        diagram: &diagram,
    };
    let mut targets = Vec::new();
    let mut lines = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let (target, running, typed) =
            plan_target(host, project_id, &id, i as u32, item, &radius, &secrets).await?;
        record::keep_fingerprint(host.state, project_id, &id, target.seq, &running);
        hub.keep_before(&id, target.seq, running);
        targets.push(target);
        lines.push(typed);
    }
    raw.device = targets
        .iter()
        .map(|t| t.device.clone())
        .collect::<Vec<_>>()
        .join(", ");
    raw.address = targets
        .iter()
        .map(Target::place)
        .collect::<Vec<_>>()
        .join(", ");
    raw.command = counted(
        targets.iter().map(|t| t.commands.len()).sum(),
        "line",
        "lines",
    );
    let created = now_ms();
    let mut change = Change {
        id,
        project_id: Some(project_id.to_string()),
        kind: Kind::Change,
        source: host.source.kind().into(),
        proposer: host.source.describe(),
        reason: args.reason.trim().to_string(),
        created_ms: created,
        deadline_ms: created + timeout_ms(host.state),
        status: ChangeStatus::Pending,
        decided_ms: None,
        decided_by: String::new(),
        note: String::new(),
        targets,
        parent: None,
        request: asked.gated(&secrets),
    };
    crate::applog::info(
        "change",
        &format!(
            "change {} proposed by {} for {}; waiting for a decision",
            change.id,
            change.source,
            counted(change.targets.len(), "device", "devices")
        ),
    );
    note_logged(
        host,
        &change,
        "change.shown",
        &proposer,
        shown(&change),
        &secrets,
    );
    let Some(decision) = await_decision(host, hub, &mut change).await else {
        crate::applog::info("change", &format!("change {} timed out", change.id));
        return Ok(summary(&change));
    };
    let approved = match decision {
        Decision::Deny(note) | Decision::Withdraw(note) => {
            change.status = ChangeStatus::Denied;
            change.note = if note.trim().is_empty() {
                "Denied by the engineer.".into()
            } else {
                note
            };
            for t in &mut change.targets {
                t.status = TargetStatus::Denied;
            }
            record(host, &change);
            note_decision_logged(host, &change, &[], &[], &secrets);
            crate::applog::info("change", &format!("change {} denied", change.id));
            return Ok(summary(&change));
        }
        Decision::Approve {
            seqs,
            typed,
            values,
            accepted,
        } => {
            if let Some(edit) = hub.take_request(&change.id) {
                change.request = change.request.edited(&edit, &secrets);
            }
            // Nothing reaches a device before its decision is recorded,
            // the tick that a change cannot be undone and which lines were
            // given a value included (never the value).
            let recorded = note_decision(host, &change, &seqs, &typed, &secrets).and_then(|_| {
                if accepted.is_empty() && values.is_empty() {
                    return Ok(());
                }
                let typed_for: Vec<Value> = values
                    .iter()
                    .map(|v| json!({ "seq": v.seq, "line": v.line }))
                    .collect();
                note(
                    host,
                    &change,
                    "change.decision_given",
                    ledger::ENGINEER,
                    json!({ "irreversibleAccepted": accepted, "secretTypedFor": typed_for }),
                    &secrets,
                )
            });
            if let Err(e) = recorded {
                refuse_unrecorded(host, &mut change, &seqs, &e);
                return Ok(summary(&change));
            }
            // The lines that waited for a secret get the one typed for
            // them, in memory only, and every record of the push is held
            // to that value as to the vault's.
            if !values.is_empty() {
                for v in &values {
                    crate::applog::remember_secret(&v.value);
                }
                for (i, t) in change.targets.iter().enumerate() {
                    let mine: Vec<(usize, &str)> = values
                        .iter()
                        .filter(|v| v.seq == t.seq)
                        .map(|v| (v.line, v.value.as_str()))
                        .collect();
                    if let Some(l) = lines.get_mut(i).filter(|_| !mine.is_empty()) {
                        l.commands = secret_lines::fill(&l.commands, &mine);
                    }
                }
                secrets = redact::Secrets::new(
                    secrets
                        .values()
                        .map(str::to_string)
                        .chain(values.iter().map(|v| v.value.to_string()))
                        .collect(),
                );
            }
            seqs
        }
    };
    change.status = ChangeStatus::Running;
    // From here to the last device, the call is not to be cut short.
    let _pushing = hub.pushing(project_id);
    for t in &mut change.targets {
        if !approved.contains(&t.seq) {
            t.status = TargetStatus::Denied;
        }
    }
    record(host, &change);
    crate::applog::info(
        "change",
        &format!(
            "change {} approved for {} of {}",
            change.id,
            approved.len(),
            counted(change.targets.len(), "device", "devices")
        ),
    );
    let mut stopped = false;
    for (i, target_lines) in lines.iter().enumerate().take(change.targets.len()) {
        if change.targets[i].status == TargetStatus::Denied {
            continue;
        }
        if stopped {
            change.targets[i].status = TargetStatus::NotRun;
            change.targets[i].message =
                "Not run: the batch stopped at an earlier device's failure.".into();
            continue;
        }
        let ok = run_target(
            host,
            hub,
            project_id,
            &mut change,
            i,
            target_lines,
            &secrets,
        )
        .await;
        if !ok {
            stopped = true;
        }
    }
    change.status = if stopped {
        ChangeStatus::Failed
    } else {
        ChangeStatus::Done
    };
    record(host, &change);
    note_finished(host, &change, &secrets);
    crate::applog::info(
        "change",
        &format!("change {} finished: {}", change.id, change.status.as_str()),
    );
    Ok(summary(&change))
}
