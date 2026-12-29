use super::*;

/// Adds to a device's message the exchanges its wire could not record.
/// How the checks read replies: the collection's own templates, where
/// they are installed. Without them a templated reply cannot be compared,
/// and the change is held.
pub(super) fn check_options(host: &Host<'_>) -> corelens_collect::run::RunOptions {
    let engine = host
        .templates
        .as_ref()
        .map(|dir| Arc::new(corelens_catalog::textfsm::Engine::new(dir.clone())));
    corelens_collect::run::RunOptions {
        engine,
        ..Default::default()
    }
}

/// Each reading of a device's planned checks as a ledger record of `kind`,
/// naming the device, the command and when the reply arrived. An error
/// says which could not be appended: what a change is judged by is
/// recorded, or the change goes no further.
pub(super) fn note_readings(
    host: &Host<'_>,
    c: &Change,
    i: usize,
    kind: &str,
    planned: &checks::Planned,
    reads: &[checks::Read],
    secrets: &redact::Secrets,
) -> Result<(), String> {
    let t = &c.targets[i];
    for (p, r) in planned.plan.steps.iter().zip(reads) {
        let body = json!({ "seq": t.seq, "device": t.device, "address": t.address, "port": t.port, "ranMs": r.reading.ran_ms, "clock": r.reading.clock, "command": p.command, "step": p.step, "status": r.reading.status, "output": r.reading.output, "why": r.reading.why });
        note(host, c, kind, ledger::CORELENS, body, secrets)?;
    }
    Ok(())
}

/// What a login to a device a change reaches is for, as the credential-use
/// log keeps it.
pub(super) const NEIGHBOUR_USE: &str =
    "AI change: reading a device it reaches (approved in Corelens)";

/// Reads each device a change reaches, in a login of its own: the
/// diagram's device by id, at the address the proposal listed for it and
/// no other, identified as the platform it was planned for, and sent only
/// its planned read-only commands. One reading per planned command, each
/// saying why where it could not be taken.
#[allow(clippy::too_many_arguments)]
pub(super) async fn read_neighbours(
    host: &Host<'_>,
    project_id: &str,
    change_id: &str,
    neighbours: &[impact_source::Neighbour],
    step: &'static str,
    under_timer: bool,
    options: &corelens_collect::run::RunOptions,
    secrets: &redact::Secrets,
) -> Vec<Vec<checks::Read>> {
    let mut out = Vec::new();
    for n in neighbours {
        let login = match super::super::login_for(host.state, project_id, &n.id, host.ssh_port) {
            Ok(l) if l.address == n.address && l.port == n.port => l,
            Ok(l) => {
                let (now, then) = (
                    crate::device_port::place(&l.address, l.port),
                    crate::device_port::place(&n.address, n.port),
                );
                out.push(checks::not_read(&n.planned, &format!("{} is at {now} in the project now, not at {then}, the address the proposal listed, so Corelens did not dial it", n.label), secrets));
                continue;
            }
            Err(e) => {
                out.push(checks::not_read(&n.planned, &e, secrets));
                continue;
            }
        };
        // The login and the identification after it: under the device's
        // timer, all of it within the login's allowance.
        let login = open_login(
            host,
            project_id,
            login,
            NEIGHBOUR_USE,
            For {
                change: change_id,
                step,
                secrets,
            },
        );
        let opened = if under_timer {
            match tokio::time::timeout(allowance(safety::LOGIN_MS), login).await {
                Ok(opened) => opened,
                Err(_) => Err(format!("{} was not logged in to and identified within the {} seconds the device's timer allows for it", n.label, safety::LOGIN_MS / 1000)),
            }
        } else {
            login.await
        };
        let mut session = match opened {
            Ok(session) => session,
            Err(e) => {
                out.push(checks::not_read(&n.planned, &e, secrets));
                continue;
            }
        };
        if session.address != n.address || session.port != n.port || session.platform != n.platform
        {
            let at = session.place();
            session.wire.close().await;
            out.push(checks::not_read(
                &n.planned,
                &format!(
                    "{} ({}) identifies as {}, not as {}, the platform its checks were planned for",
                    n.label,
                    at,
                    session.platform.name(),
                    n.platform.name()
                ),
                secrets,
            ));
            continue;
        }
        let mut cli = Cli::new(&mut session.wire);
        let reads = checks::read_neighbour(
            &mut cli,
            &n.planned,
            n.platform,
            under_timer,
            options,
            secrets,
        )
        .await;
        session.wire.close().await;
        out.push(reads);
    }
    out
}

/// Each reading of a device the change reaches as a ledger record of
/// `kind`, naming that device, the device the change is made on, the
/// command and when the reply arrived.
pub(super) fn note_neighbour_readings(
    host: &Host<'_>,
    c: &Change,
    i: usize,
    kind: &str,
    n: &impact_source::Neighbour,
    reads: &[checks::Read],
    secrets: &redact::Secrets,
) -> Result<(), String> {
    let t = &c.targets[i];
    for (p, r) in n.planned.plan.steps.iter().zip(reads) {
        let body = json!({ "seq": t.seq, "device": n.label, "address": n.address, "port": n.port, "of": t.device, "ranMs": r.reading.ran_ms, "clock": r.reading.clock, "command": p.command, "step": p.step, "status": r.reading.status, "output": r.reading.output, "why": r.reading.why });
        note(host, c, kind, ledger::CORELENS, body, secrets)?;
    }
    Ok(())
}

/// How many of the lines typed the running configuration holds, where the
/// device confirmed `elsewhere` of them another way.
pub(super) fn lines_there(typed: usize, elsewhere: usize) -> String {
    let lines = counted(typed, "configuration line", "configuration lines");
    match (typed, typed.saturating_sub(elsewhere)) {
        (1, 1) => format!("The {lines} is in the running configuration."),
        (n, there) if n == there => format!("All {lines} are in the running configuration."),
        (_, 1) => format!("1 of {lines} is in the running configuration."),
        (_, there) => format!("{there} of {lines} are in the running configuration."),
    }
}

/// One planned check as the record's verification list says it.
pub(super) fn check_said(r: &checks::CheckRow) -> String {
    match r.compared {
        checks::Compared::Facts if r.moved.is_empty() => {
            "Compared before and after: nothing moved.".into()
        }
        checks::Compared::Facts => {
            let regressed = r.regressions();
            format!(
                "Compared before and after: {} moved, {} of them not expected.",
                counted(r.moved.len(), "fact", "facts"),
                regressed
            )
        }
        checks::Compared::Text => {
            "Read before and after for you to compare; not compared by Corelens.".into()
        }
        checks::Compared::NotCaptured => {
            let why = |x: &Option<checks::Reading>, when: &str| match x {
                None => format!("not read {when}"),
                Some(r) if r.status == "ok" => String::new(),
                Some(r) => format!(
                    "{} {when}{}",
                    r.status,
                    r.why
                        .as_ref()
                        .map(|w| format!(" ({w})"))
                        .unwrap_or_default()
                ),
            };
            let said: Vec<String> = [
                why(&r.before, "before the change"),
                why(&r.after, "after it"),
            ]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect();
            format!(
                "Not compared: {}.",
                if said.is_empty() {
                    "its replies could not be read".to_string()
                } else {
                    said.join("; ")
                }
            )
        }
    }
}

/// The name of the check that every pushed line took effect.
const TOOK_EFFECT: &str = "every line took effect";

/// [`held_for_comparison`], or held because no check could be planned at
/// all for what the change touches.
pub(super) fn held_unchecked(t: &super::Target) -> bool {
    let took: Vec<bool> = t
        .verification
        .iter()
        .filter(|v| v.command == TOOK_EFFECT)
        .map(|v| v.ok)
        .collect();
    held_for_comparison(t)
        || (t.status == TargetStatus::VerifyFailed
            && t.confirm_by_ms.is_none()
            && t.checks
                .as_ref()
                .is_some_and(|c| c.rows.is_empty() && c.regressions == 0)
            && !took.is_empty()
            && took.iter().all(|ok| *ok))
}

/// Whether a device was held, with no timer of its own, only because some
/// reads are the engineer's to compare: every line took effect, every
/// other check was compared, and nothing regressed. Keeping such a change
/// sends nothing.
pub(super) fn held_for_comparison(t: &super::Target) -> bool {
    t.status == TargetStatus::VerifyFailed
        && t.confirm_by_ms.is_none()
        && t.checks.as_ref().is_some_and(checks::held_for_comparison)
        && t.verification
            .iter()
            .filter(|v| v.command == TOOK_EFFECT)
            .all(|v| v.ok)
}

/// One approved device: snapshot, checkpoint, push, check, confirm.
/// `false` stops the batch.
pub(super) async fn run_target(
    host: &Host<'_>,
    hub: &ChangeHub,
    project_id: &str,
    change: &mut Change,
    i: usize,
    lines: &Lines,
    secrets: &redact::Secrets,
) -> bool {
    let ok = run_target_logged(host, hub, project_id, change, i, lines, secrets).await;
    note_device(host, change, i, "change.device", secrets);
    // A device left changed after a failed check, or waiting on its timer,
    // is put back or kept only on a proposal the engineer approves.
    if matches!(
        change.targets[i].status,
        TargetStatus::VerifyFailed | TargetStatus::DeviceRollingBack
    ) && !change.targets[i].actual.is_empty()
    {
        rollback::raise_after_push(host, change, i);
    }
    ok
}

pub(super) async fn run_target_logged(
    host: &Host<'_>,
    hub: &ChangeHub,
    project_id: &str,
    change: &mut Change,
    i: usize,
    lines: &Lines,
    secrets: &redact::Secrets,
) -> bool {
    let target = change.targets[i].device.clone();
    let lock = hub.device_lock(&change.targets[i].address).await;
    let _held = lock.lock().await;
    // Asked again under the device's lock: another change may have gone to
    // wait on this device's timer since this one was proposed.
    if let Err(e) = not_held(
        host.state,
        &target,
        &change.targets[i].address,
        change.targets[i].port,
        Some(&change.id),
    ) {
        let t = &mut change.targets[i];
        t.status = TargetStatus::PushFailed;
        t.message = format!("Nothing was changed: {e}");
        return false;
    }
    // Nothing is sent to the device, not even the login's reads, before
    // the ledger holds that its push started.
    let t = &change.targets[i];
    let started = json!({ "seq": t.seq, "device": t.device, "address": t.address, "port": t.port, "platform": t.platform_name, "lines": t.commands.len() });
    if let Err(e) = note(
        host,
        change,
        "change.push_started",
        ledger::CORELENS,
        started,
        secrets,
    ) {
        let t = &mut change.targets[i];
        t.status = TargetStatus::PushFailed;
        t.message = format!("Nothing was changed: {e}, and nothing is written to a device before its push is recorded.");
        return false;
    }
    change.targets[i].status = TargetStatus::Running;
    change.targets[i].message = "Logging in…".into();
    record(host, change);
    let mut s = match open_approved(
        host,
        project_id,
        &change.targets[i],
        For {
            change: &change.id,
            step: "push",
            secrets,
        },
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            let t = &mut change.targets[i];
            t.status = TargetStatus::PushFailed;
            t.message = format!("Nothing was changed: {}", gate(&e, secrets));
            return false;
        }
    };
    let id = change.id.clone();
    let result = run_on(host, project_id, &mut s, change, i, lines, secrets).await;
    say_unrecorded(&mut change.targets[i], s.wire.failures());
    if !s.wire.failures().is_empty() {
        crate::applog::warn(
            "change",
            &format!(
                "change {id} on device {}: {} not recorded in the ledger",
                i + 1,
                counted(s.wire.failures().len(), "exchange", "exchanges")
            ),
        );
    }
    s.wire.close().await;
    // Written before the device's lock is let go, so that whatever waits on
    // it reads whether this device is now waiting on its timer.
    record(host, change);
    result
}

pub(super) async fn run_on(
    host: &Host<'_>,
    project_id: &str,
    s: &mut Session<'_>,
    change: &mut Change,
    i: usize,
    lines: &Lines,
    secrets: &redact::Secrets,
) -> bool {
    // Read as the proposal read it, before the push and after it.
    s.wire.read_baseline_as(platform::baseline_reads(
        change.targets[i].platform,
        &change.targets[i].commands,
    ));
    let before = match read_running(s).await {
        Ok(r) => r,
        Err(e) => {
            change.targets[i].status = TargetStatus::PushFailed;
            change.targets[i].message = format!("Nothing was changed: {}", gate(&e, secrets));
            return false;
        }
    };
    // What the engineer approved was a diff against the configuration
    // read for the proposal. If it has moved since, the diff is not the
    // one approved.
    if moved_since_proposal(host, &change.id, &change.targets[i], &before, secrets) {
        let t = &mut change.targets[i];
        t.status = TargetStatus::PushFailed;
        t.message = "Nothing was changed: the running configuration changed after the proposal was made, so the diff approved is no longer the diff that would apply. Propose it again.".into();
        return false;
    }
    // The device timer was sized and shown for what was read at proposal:
    // a device that has gained or lost what its timer needs is not the one
    // approved.
    if safety::has_timer(change.targets[i].platform, &before) != change.targets[i].timer.is_some() {
        let t = &mut change.targets[i];
        t.status = TargetStatus::PushFailed;
        t.message = "Nothing was changed: whether the device runs a confirm timer under the push is not what the proposal showed. Propose it again.".into();
        return false;
    }
    let platform = s.platform;
    let admin = s.admin.clone();
    let commands = lines.commands.clone();
    let mut cli = Cli::new(&mut s.wire);
    // A change waiting on the device's timer that the record does not know
    // of (another administrator's) would be confirmed by this change's
    // commit or confirm.
    let waiting = confirm_waiting(&mut cli, platform).await;
    change.targets[i]
        .push
        .extend(gate_exchanges(cli.take(), secrets));
    if let Some(said) = waiting {
        let t = &mut change.targets[i];
        t.status = TargetStatus::PushFailed;
        t.message = if platform == Platform::CiscoIosXr {
            format!("Nothing was changed: {}. Only reads were sent; propose it again once no other configuration session is open on the device.", gate(&said, secrets))
        } else {
            format!("Nothing was changed: {}. A commit or a confirm sent now would confirm it, so only reads were sent; it is left for whoever made it to confirm or let roll back.", gate(&said, secrets))
        };
        return false;
    }
    // A key made under a name the device has a key under already makes it
    // ask whether to replace that key, which a push never answers.
    let keys = platform::keys_already_there(&mut cli, platform, &commands, &before).await;
    change.targets[i]
        .push
        .extend(gate_exchanges(cli.take(), secrets));
    if let Err(why) = keys {
        let t = &mut change.targets[i];
        t.status = TargetStatus::PushFailed;
        t.message = format!(
            "Nothing was changed: {}. Only reads were sent.",
            gate(&why, secrets)
        );
        return false;
    }
    // The baseline: every planned check, read in this session right before
    // the checkpoint. What the device holds now is what the post-checks are
    // compared with.
    change.targets[i].message = "Reading the checks before the change…".into();
    record(host, change);
    let options = check_options(host);
    let approved = change.targets[i].platform;
    let aliases_before = verify::aliases(
        platform,
        before.lines().chain(commands.iter().map(String::as_str)),
    );
    let baseline = checks::read(
        &mut cli,
        &lines.checks,
        s.family,
        approved,
        &aliases_before,
        false,
        &options,
        secrets,
    )
    .await;
    if let Err(e) = note_readings(
        host,
        change,
        i,
        "change.baseline",
        &lines.checks,
        &baseline,
        secrets,
    ) {
        let t = &mut change.targets[i];
        t.status = TargetStatus::PushFailed;
        t.message = format!("Nothing was changed: {}, and a change is not pushed before the readings it is judged by are recorded.", gate(&e, secrets));
        return false;
    }
    // The devices the change reaches, each in a login of its own, at the
    // diagram's address for it, read-only commands alone.
    let neighbours_before = if lines.neighbours.is_empty() {
        Vec::new()
    } else {
        change.targets[i].message = "Reading the devices the change reaches before it…".into();
        record(host, change);
        read_neighbours(
            host,
            project_id,
            &change.id,
            &lines.neighbours,
            "neighbour_baseline",
            false,
            &options,
            secrets,
        )
        .await
    };
    for (n, reads) in lines.neighbours.iter().zip(&neighbours_before) {
        if let Err(e) =
            note_neighbour_readings(host, change, i, "change.baseline", n, reads, secrets)
        {
            let t = &mut change.targets[i];
            t.status = TargetStatus::PushFailed;
            t.message = format!("Nothing was changed: {}, and a change is not pushed before the readings it is judged by are recorded.", gate(&e, secrets));
            return false;
        }
    }
    // A device the change reaches that could not be read before it can
    // never be compared after it: the change could not pass its checks,
    // and would be left on the device unconfirmed. It is not pushed.
    for (n, reads) in lines.neighbours.iter().zip(&neighbours_before) {
        if let Some(r) = reads.iter().find(|r| r.not_captured()) {
            let why = r
                .reading
                .why
                .clone()
                .unwrap_or_else(|| r.reading.status.clone());
            let t = &mut change.targets[i];
            t.status = TargetStatus::PushFailed;
            t.message = format!(
                "Nothing was changed: {} ({}), which this change reaches, could not be read before it ({}). Its checks could never be compared after the change, so the change could not be confirmed; only reads were sent. Propose it again once {} can be read.",
                gate_line(&n.label, secrets),
                crate::device_port::place(&n.address, n.port),
                gate(&why, secrets),
                gate_line(&n.label, secrets)
            );
            return false;
        }
    }
    change.targets[i].message = "Saving a checkpoint…".into();
    record(host, change);
    let (mut checkpoint, prep) =
        match platform::prepare(&mut cli, platform, &change.id, &before, &admin).await {
            Ok(made) => made,
            Err(failed) => {
                let t = &mut change.targets[i];
                t.push.extend(gate_exchanges(failed.transcript, secrets));
                t.status = TargetStatus::PushFailed;
                t.message = format!(
                    "Nothing was changed: {}",
                    gate(&platform::checkpoint_failed(platform, &failed.why), secrets)
                );
                crate::applog::warn(
                    "change",
                    &format!(
                        "change {} on device {}: no checkpoint, not pushed",
                        change.id,
                        i + 1
                    ),
                );
                return false;
            }
        };
    change.targets[i].push.extend(gate_exchanges(prep, secrets));
    change.targets[i].checkpoint = Some(checkpoint.clone());
    change.targets[i].message = "Pushing…".into();
    record(host, change);
    // The device's deadline by Corelens's clock, counted from before the
    // line that starts its timer, so never later than the device's own.
    let minutes = change.targets[i].timer.as_ref().map(|t| t.minutes);
    let deadline = minutes.map(|m| now_ms() + deadline_after_ms(host.state, m));
    let pushed = platform::push(
        &mut cli,
        platform,
        &mut checkpoint,
        &change.id,
        &commands,
        minutes,
        &admin,
        &before,
    )
    .await;
    match pushed {
        // A timer someone else started while the checks were read: nothing
        // of this change was typed, and nothing is confirmed, which would
        // keep theirs.
        Err(failed) if failed.why.starts_with(platform::WAITING_ELSEWHERE) => {
            let t = &mut change.targets[i];
            t.push.extend(gate_exchanges(failed.transcript, secrets));
            t.status = TargetStatus::PushFailed;
            t.message = format!("Nothing was changed: {}. A commit or a confirm sent now would confirm it, so nothing of this change was typed; it is left for whoever made it to confirm or let roll back.", gate(&failed.why, secrets));
            crate::applog::warn(
                "change",
                &format!(
                    "change {} on device {}: a confirm timer waits from elsewhere, not pushed",
                    change.id,
                    i + 1
                ),
            );
            return false;
        }
        // Nothing of this change was typed: the lock was not taken, or
        // whose changes are pending said no line may be.
        Err(failed)
            if platform == Platform::PanOs
                && !failed
                    .transcript
                    .iter()
                    .any(|e| commands.iter().any(|c| c.trim() == e.command)) =>
        {
            let t = &mut change.targets[i];
            t.push.extend(gate_exchanges(failed.transcript, secrets));
            t.status = TargetStatus::PushFailed;
            t.message = format!("Nothing was changed: {}.", gate(&failed.why, secrets));
            crate::applog::warn(
                "change",
                &format!("change {} on device {}: not pushed", change.id, i + 1),
            );
            return false;
        }
        // EOS: another session left open, or the sessions not read; no
        // session was opened.
        Err(failed)
            if failed.why.starts_with(platform::eos::LEFT_OPEN)
                || failed.why.starts_with(platform::eos::UNREAD) =>
        {
            let t = &mut change.targets[i];
            t.push.extend(gate_exchanges(failed.transcript, secrets));
            t.status = TargetStatus::PushFailed;
            t.message = format!("Nothing was changed: {}.", gate(&failed.why, secrets));
            crate::applog::warn(
                "change",
                &format!(
                    "change {} on device {}: no configuration session opened, not pushed",
                    change.id,
                    i + 1
                ),
            );
            return false;
        }
        // The commit got no answer: it may still be running on the device
        // and commit the lines typed, so nothing is reverted or read back
        // as if it had not, and the record does not say nothing changed.
        Err(failed) if failed.why.starts_with(platform::COMMIT_UNANSWERED) => {
            let t = &mut change.targets[i];
            t.push.extend(gate_exchanges(failed.transcript, secrets));
            t.status = TargetStatus::RollbackFailed;
            t.message = format!(
                "The lines were typed, and {}. Whether the change is now on the device is not known: it may be committed, and it was neither verified nor reverted. Check the device's commit jobs (`show jobs all`) and its configuration; if it was committed, Plan rollback on the change proposes a rollback for your approval.",
                gate(&failed.why, secrets)
            );
            crate::applog::warn(
                "change",
                &format!(
                    "change {} on device {}: the commit got no answer",
                    change.id,
                    i + 1
                ),
            );
            return false;
        }
        Err(failed) => {
            refused_line(
                host,
                &mut cli,
                change,
                i,
                &before,
                &commands,
                &mut checkpoint,
                failed,
                deadline,
                &admin,
                secrets,
            )
            .await;
            crate::applog::warn(
                "change",
                &format!("change {} on device {}: push failed", change.id, i + 1),
            );
            return false;
        }
        Ok(ex) => {
            change.targets[i].push.extend(gate_exchanges(ex, secrets));
            // What the push learnt of its own commit, on IOS XR.
            change.targets[i].checkpoint = Some(checkpoint.clone());
        }
    }
    // When the device says the revert timer this push started was started:
    // a keep or a revert later acts on that timer, and not on one started
    // after it by someone else, which the device shows the same way.
    if let Checkpoint::Flash {
        revert_timer: true,
        armed,
        ..
    } = &mut checkpoint
    {
        if let Some(command) = platform.timer_status_command() {
            *armed = cli
                .run(command)
                .await
                .ok()
                .as_deref()
                .and_then(platform::timer_armed);
            change.targets[i]
                .push
                .extend(gate_exchanges(cli.take(), secrets));
        }
        change.targets[i].checkpoint = Some(checkpoint.clone());
    }
    if let Checkpoint::JunosConfirm { .. }
    | Checkpoint::Flash {
        revert_timer: true, ..
    }
    | Checkpoint::EosSession { .. }
    | Checkpoint::XrCommit { .. } = checkpoint
    {
        change.targets[i].confirm_by_ms = deadline;
    }
    change.targets[i].message = "Verifying…".into();
    record(host, change);
    // Everything from here to the confirm runs under the device's timer
    // where it has one, each step within what the timer was sized with.
    let under_timer = change.targets[i].confirm_by_ms.is_some();
    let after_raw = if under_timer {
        read_running_within(&mut cli, platform, safety::HEAVY_MS).await
    } else {
        read_running_cli(&mut cli, platform).await
    }
    .unwrap_or_default();
    // What a rollback proposed later undoes from: kept whole in memory for
    // this run, and through the gate in the record.
    if let Some(hub) = host.changes {
        hub.keep_before(
            &rollback::after_key(&change.id),
            change.targets[i].seq,
            after_raw.clone(),
        );
    }
    change.targets[i].after = gate(&after_raw, secrets);
    change.targets[i].actual =
        diff::line_diff(&change.targets[i].snapshot, &change.targets[i].after);
    // A change to a secret alone shows nothing above, where the secrets are
    // taken out: said, so an empty diff is not read as "nothing changed".
    if change.targets[i].actual.is_empty() && !diff::line_diff(&before, &after_raw).is_empty() {
        change.targets[i].actual.push(DiffLine {
            mark: " ".into(),
            text:
                "(what changed is a value this record does not keep: a password, key or community)"
                    .into(),
        });
    }
    // Every line took effect, where the configuration can be read that way.
    // A line IOS does not print at its value is settled after the
    // post-checks, by what `show ip ssh` reads then.
    let took_read = platform.cisco_like().then(|| {
        (
            now_ms(),
            diff::took_effect_in(
                platform.dialect(),
                &diff::parse(&before),
                &diff::parse(&after_raw),
                &commands,
            ),
        )
    });
    // The post-checks, read inside the timer, each command held to the
    // platform's list again where it was a verify command, against the
    // aliases the device holds now as well as those read for the proposal
    // and those the change created.
    let aliases = verify::aliases(
        platform,
        before
            .lines()
            .chain(after_raw.lines())
            .chain(commands.iter().map(String::as_str)),
    );
    let post = checks::read(
        &mut cli,
        &lines.checks,
        s.family,
        approved,
        &aliases,
        under_timer,
        &options,
        secrets,
    )
    .await;
    let (device, address) = (
        change.targets[i].device.clone(),
        change.targets[i].address.clone(),
    );
    let _ = cli.take();
    let took = match took_read {
        None => None,
        Some((ran, read)) => {
            let check = lines_took_effect(
                &mut cli,
                platform,
                &before,
                &commands,
                &change.targets[i].commands,
                read,
                checks::ssh_read_after(&lines.checks, &post),
                secrets,
            )
            .await;
            change.targets[i]
                .push
                .extend(gate_exchanges(cli.take(), secrets));
            Some((check, ran))
        }
    };
    let neighbours_after = if lines.neighbours.is_empty() {
        Vec::new()
    } else {
        change.targets[i].message = "Reading the devices the change reaches after it…".into();
        record(host, change);
        read_neighbours(
            host,
            project_id,
            &change.id,
            &lines.neighbours,
            "neighbour_post",
            under_timer,
            &options,
            secrets,
        )
        .await
    };
    let others: Vec<checks::Checks> = lines
        .neighbours
        .iter()
        .zip(neighbours_before.iter().zip(&neighbours_after))
        .map(|(n, (b, a))| {
            checks::compare(&n.planned, &n.label, (&n.address, n.port), b, a, secrets)
        })
        .collect();
    let compared = checks::combine(
        checks::compare(
            &lines.checks,
            &device,
            (&address, change.targets[i].port),
            &baseline,
            &post,
            secrets,
        ),
        others,
    );
    // Each check names its device, its command and when it ran; the time
    // is Corelens's own, and the record says so. The checks and the
    // verdict are recorded before any confirm, or nothing confirms the
    // change.
    let mut unrecorded: Option<String> = None;
    let mut noted = |r: Result<(), String>| {
        if let Err(e) = r {
            unrecorded.get_or_insert(e);
        }
    };
    if let Some((c, at)) = &took {
        let body = json!({ "seq": change.targets[i].seq, "device": device, "address": address, "port": change.targets[i].port, "ranMs": at, "clock": "computed", "command": c.command, "ok": c.ok, "output": c.output });
        noted(note(
            host,
            change,
            "change.check",
            ledger::CORELENS,
            body,
            secrets,
        ));
    }
    for row in &compared.rows {
        let body = json!({
            "seq": change.targets[i].seq,
            "device": row.device,
            "address": row.address,
            "port": row.port,
            "of": device,
            "ranMs": row.after.as_ref().map(|r| r.ran_ms),
            "baselineMs": row.before.as_ref().map(|r| r.ran_ms),
            "clock": "computed",
            "command": row.command,
            "step": row.step,
            "ok": row.compared == checks::Compared::Facts && row.regressions() == 0,
            "compared": row.compared,
            "output": row.after.as_ref().map(|r| r.output.clone()).unwrap_or_default(),
            "moved": row.moved,
        });
        noted(note(
            host,
            change,
            "change.check",
            ledger::CORELENS,
            body,
            secrets,
        ));
    }
    let in_time = change.targets[i]
        .confirm_by_ms
        .is_none_or(|by| now_ms() < by - safety::MARGIN_MS);
    let lines_ok = took.as_ref().is_none_or(|(c, _)| c.ok);
    let verdict = json!({ "seq": change.targets[i].seq, "device": device, "verdict": compared.verdict, "regressions": compared.regressions, "notCompared": compared.not_compared, "linesTookEffect": lines_ok, "beforeDeadline": in_time });
    noted(note(
        host,
        change,
        "change.compared",
        ledger::CORELENS,
        verdict,
        secrets,
    ));
    let mut verification: Vec<Check> = took.map(|(c, _)| c).into_iter().collect();
    // Each planned check as the record's list shows it: what the comparison
    // found, then the reply after the change.
    verification.extend(compared.rows.iter().map(|r| {
        let said = check_said(r);
        let output = match r
            .after
            .as_ref()
            .map(|a| a.output.as_str())
            .filter(|o| !o.trim().is_empty())
        {
            Some(after) => format!("{said}\n\n{after}"),
            None => said,
        };
        Check {
            command: r.command.clone(),
            ok: r.compared == checks::Compared::Facts && r.regressions() == 0,
            output,
        }
    }));
    let passed =
        lines_ok && compared.verdict == checks::Verdict::Clean && in_time && unrecorded.is_none();
    let why = if let Some(e) = &unrecorded {
        format!(
            "the record of its checks could not be written ({})",
            gate(e, secrets)
        )
    } else if !lines_ok {
        "a line did not take effect".to_string()
    } else if !in_time {
        "the checks ended too close to the device's own deadline to confirm".to_string()
    } else {
        checks::held_because(&compared)
    };
    // Held only because a read is the engineer's to compare: nothing
    // failed, and the record says so. The hold itself stands.
    let for_comparison =
        lines_ok && in_time && unrecorded.is_none() && checks::held_for_comparison(&compared);
    change.targets[i].verification = verification;
    change.targets[i].checks = Some(compared);
    if !passed {
        let t = &mut change.targets[i];
        if let Some(at) = t.confirm_by_ms {
            t.status = TargetStatus::DeviceRollingBack;
            t.message = if for_comparison {
                format!("Held for your comparison, not confirmed: {why}. Nothing failed; keep it, or roll it back. {}", timer_runs(t, at))
            } else {
                format!("Held, not confirmed: {why}. {}", timer_runs(t, at))
            };
            schedule_expiry_check(host, change.id.clone(), t, at);
        } else {
            t.status = TargetStatus::VerifyFailed;
            t.message = if for_comparison {
                format!("Held for your comparison: {why}. Nothing failed. The change is on the device and stays there: keep it, or roll it back, each proposed for your approval.")
            } else {
                format!("Held: {why}. The change is still on the device, and stays there until you approve the rollback proposed for it.")
            };
        }
        crate::applog::warn(
            "change",
            &format!(
                "change {} on device {}: held by its checks",
                change.id,
                i + 1
            ),
        );
        return false;
    }
    // Where the device runs a timer, it is read first: a confirm is sent
    // only while the timer this push started still waits, and while there
    // is time left before the deadline frozen for it. A device that rolled
    // back while the checks were read is recorded as such, and nothing is
    // confirmed on it.
    if change.targets[i].confirm_by_ms.is_some() {
        let status = match platform.timer_status_command() {
            Some(command) => cli
                .run_within(command, allowance(safety::LIGHT_MS))
                .await
                .ok(),
            None => None,
        };
        change.targets[i]
            .push
            .extend(gate_exchanges(cli.take(), secrets));
        // IOS XR's trial waits in this very session, which has not left
        // configuration mode: it waits as long as its commit is still the
        // newest, which is all the list can say.
        let pending = match platform {
            Platform::CiscoIosXr => status
                .as_deref()
                .and_then(|o| platform::xr_trial_newest(&checkpoint, o)),
            _ => status
                .as_deref()
                .and_then(|o| platform::timer_pending(platform, o)),
        };
        let ours = status
            .as_deref()
            .filter(|_| pending == Some(true))
            .and_then(|o| platform::timer_is_ours(platform, &checkpoint, o, &change.id));
        let in_time = change.targets[i]
            .confirm_by_ms
            .is_some_and(|by| now_ms() < by - safety::MARGIN_MS);
        if !(pending == Some(true) && ours == Some(true) && in_time) {
            let first = match (pending, ours) {
                (Some(true), Some(true)) => "Not confirmed: its checks passed, but too little time was left before the device's own deadline to confirm it.",
                (Some(true), Some(false)) => "Not confirmed: its checks passed, but the confirm timer waiting on the device is not the one this push started, and confirming it would keep someone else's change.",
                (Some(true), None) => "Not confirmed: its checks passed, but whether the confirm timer waiting on the device is the one this push started could not be told, and confirming it could keep someone else's change.",
                (Some(false), _) => "Not confirmed: its checks passed, but the device's confirm timer was no longer waiting when it was read before confirming.",
                (None, _) => "Not confirmed: its checks passed, but the device's confirm timer could not be read before confirming, and Corelens confirms only a timer it has read waiting.",
            };
            let said = json!({ "seq": change.targets[i].seq, "ok": false, "sent": false, "pending": pending, "ours": ours, "beforeDeadline": in_time });
            note_logged(
                host,
                change,
                "change.confirm",
                ledger::CORELENS,
                said,
                secrets,
            );
            return unconfirmed(host, &mut cli, change, i, &before, status, first, secrets).await;
        }
    }
    let confirmed = platform::confirm(&mut cli, platform, &mut checkpoint, &change.id).await;
    let said = match &confirmed {
        Ok(_) => json!({ "seq": change.targets[i].seq, "ok": true }),
        Err(f) => json!({ "seq": change.targets[i].seq, "ok": false, "why": f.why }),
    };
    note_logged(
        host,
        change,
        "change.confirm",
        ledger::CORELENS,
        said,
        secrets,
    );
    match confirmed {
        Ok(ex) => {
            let t = &mut change.targets[i];
            t.push.extend(gate_exchanges(ex, secrets));
            t.checkpoint = Some(checkpoint);
            t.timer_settled();
            t.status = TargetStatus::Verified;
            t.message = match (platform, platform::save_command_in(platform, &before)) {
                (Platform::FortiOs, Some(_)) => "Pushed, verified and committed. Not saved: this unit saves only by hand (cfg-save manual), so a restart puts back its saved configuration until the change is saved, and saving is a separate approval.".into(),
                (_, Some(_)) => "Pushed and verified. Not saved: saving is a separate approval.".into(),
                (_, None) => "Pushed, verified and committed.".into(),
            };
            true
        }
        Err(f) => {
            // What the device holds after a confirm that failed is read,
            // not assumed: its timer may have run out already.
            change.targets[i]
                .push
                .extend(gate_exchanges(f.transcript, secrets));
            let status = match platform.timer_status_command() {
                Some(command) => cli.run(command).await.ok(),
                None => None,
            };
            change.targets[i]
                .push
                .extend(gate_exchanges(cli.take(), secrets));
            let first = format!(
                "Verified, but confirming failed ({}).",
                gate(&f.why, secrets)
            );
            unconfirmed(host, &mut cli, change, i, &before, status, &first, secrets).await
        }
    }
}

/// The time a device waiting on its confirm timer has, as its record says
/// it: the frozen deadline by Corelens's clock.
pub(super) fn timer_runs(t: &Target, at: i64) -> String {
    let minutes = t
        .timer
        .as_ref()
        .map(|x| format!("{}-minute ", x.minutes))
        .unwrap_or_default();
    if t.platform == Platform::CiscoIosXr {
        return format!(
            "Corelens leaves the session that made the commit without confirming it, and the device puts the configuration from before the commit back by itself when that session ends, or at the latest when its {minutes}timer runs out, due at {} by Corelens's clock; Corelens reads it back then. On IOS XR a commit waiting to be confirmed belongs to the session that made it, so the change cannot be kept from another.",
            when(at)
        );
    }
    format!(
        "Unless the change is kept first, the device puts the configuration from before the push back by itself when its {minutes}timer runs out, due at {} by Corelens's clock, and Corelens reads it back then. Rolling back now and keeping the change are each proposed for your approval.",
        when(at)
    )
}

/// How long after the push starts the device's deadline is, by Corelens's
/// clock, for a timer of `minutes`. A test can make it short.
pub(super) fn deadline_after_ms(state: &AppState, minutes: u32) -> i64 {
    #[cfg(test)]
    if let Some(ms) = state
        .db
        .lock()
        .ok()
        .and_then(|c| db::all_settings(&c).ok())
        .and_then(|s| {
            s.get("testDeviceDeadlineMs")
                .and_then(|v| v.parse::<i64>().ok())
        })
    {
        return ms;
    }
    let _ = state;
    i64::from(minutes) * 60_000
}

/// A device whose change was not confirmed, as its timer's status read
/// (`status`) and its running configuration, read now, say: rolled back by
/// the device; confirmed by something else; or still waiting on its timer,
/// which is read back when it is due. `first` says why it was not
/// confirmed. Only reads are sent. Whether to go on with the batch.
#[allow(clippy::too_many_arguments)]
pub(super) async fn unconfirmed(
    host: &Host<'_>,
    cli: &mut Cli<'_, '_>,
    change: &mut Change,
    i: usize,
    before: &str,
    status: Option<String>,
    first: &str,
    secrets: &redact::Secrets,
) -> bool {
    let platform = change.targets[i].platform;
    let now = read_running_cli(cli, platform).await;
    change.targets[i]
        .push
        .extend(gate_exchanges(cli.take(), secrets));
    let pending = status
        .as_deref()
        .and_then(|o| platform::timer_pending(platform, o));
    let said = status_said(platform, status.as_deref(), secrets);
    let t = &mut change.targets[i];
    let hold = |t: &mut Target, middle: String| {
        t.status = TargetStatus::DeviceRollingBack;
        let at = t.confirm_by_ms.unwrap_or_else(now_ms);
        t.message = format!("{first} {middle} {}", timer_runs(t, at));
        schedule_expiry_check(host, change.id.clone(), t, at);
    };
    let now = match now {
        Ok(n) => n,
        Err(e) => {
            hold(
                t,
                format!(
                    "{said}; the running configuration could not be read afterwards ({}).",
                    gate(&e, secrets)
                ),
            );
            return false;
        }
    };
    match (as_it_was(Some(before), t, &now, secrets), pending) {
        (Some(true), _) => {
            t.status = TargetStatus::RolledBack;
            t.timer_settled();
            t.message = format!("{first} Rolled back by the device: its confirm timer ran out before Corelens confirmed the change. {said}; the running configuration is as it was before the change. Nothing was confirmed.");
        }
        (_, Some(true)) => hold(t, format!("{said}.")),
        (Some(false), Some(false)) => {
            t.status = TargetStatus::Verified;
            t.timer_settled();
            let cause = confirmed_by(platform, status.as_deref(), secrets).unwrap_or_else(|| "something other than Corelens confirmed it".into());
            t.message = format!("{first} {said}, and the running configuration still holds the change: {cause}. Corelens sent no confirm. The batch stops here, since something else is changing this device.");
        }
        (_, None) => hold(t, format!("Whether the timer still waits could not be told ({said}), and the running configuration still holds the change.")),
        (None, Some(false)) => {
            t.status = TargetStatus::VerifyFailed;
            t.timer_settled();
            t.message = format!("{first} {said}, and whether the change is still on the device cannot be told from here: what it set is a value Corelens does not keep in its record. Nothing was sent but reads; check the device. {}", rollback_hint(platform));
        }
    }
    false
}

/// A timer status read as the record quotes it, the device's own times
/// included, or that it could not be read.
pub(super) fn status_said(
    platform: Platform,
    status: Option<&str>,
    secrets: &redact::Secrets,
) -> String {
    match (platform.timer_status_command(), status) {
        (Some(c), Some(o)) => {
            let lines: Vec<String> = gate(o, secrets)
                .lines()
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|l| !l.is_empty())
                .take(4)
                .collect();
            format!(
                "`{c}` (times as the device gives them) reads: {}",
                if lines.is_empty() {
                    "nothing".to_string()
                } else {
                    lines.join("; ")
                }
            )
        }
        (Some(c), None) => format!("`{c}` could not be read"),
        (None, _) => "the platform has no read for its timer".to_string(),
    }
}

/// What confirmed a change whose timer stopped waiting with the change
/// still on the device, where the status read can say: on Junos the newest
/// commit, any administrator's, confirms a waiting `commit confirmed`.
pub(super) fn confirmed_by(
    platform: Platform,
    status: Option<&str>,
    secrets: &redact::Secrets,
) -> Option<String> {
    match platform {
        Platform::Junos => {
            let lower = status?.to_ascii_lowercase();
            let (entry, _) = platform::junos_newest_commit(&lower)?;
            Some(format!(
                "the newest commit on the device reads `{}`, and on Junos any commit confirms a waiting commit confirmed, another administrator's too",
                gate(&entry.split_whitespace().collect::<Vec<_>>().join(" "), secrets)
            ))
        }
        _ => None,
    }
}

/// A line the device refused during a push. What this session typed
/// before it comes out again, and nothing else: Junos and FortiOS have
/// already discarded this session's candidate or transaction in the push,
/// and EOS has aborted its configuration session,
/// and on the Cisco-style platforms the lines typed before the refusal are
/// taken out by their reverse, worked out from those lines alone. The copy
/// kept before the push is never restored for this, since restoring it
/// would also undo whatever else changed on the device since it was made.
/// The approval dialog says so before the change is approved.
#[allow(clippy::too_many_arguments)]
pub(super) async fn refused_line(
    host: &Host<'_>,
    cli: &mut Cli<'_, '_>,
    change: &mut Change,
    i: usize,
    before: &str,
    commands: &[String],
    checkpoint: &mut Checkpoint,
    failed: platform::Failed,
    deadline: Option<i64>,
    admin: &platform::Admin,
    secrets: &redact::Secrets,
) {
    let platform = change.targets[i].platform;
    let entered = platform::entered_before_refusal(commands, &failed.transcript);
    // A key made by a line taken before the refusal is not in the running
    // configuration: nothing read there says it is gone, and nothing
    // typed from there takes it away.
    let outside = kept_outside_said(&entered, secrets);
    change.targets[i]
        .push
        .extend(gate_exchanges(failed.transcript, secrets));
    let why = gate(&failed.why, secrets);
    // A configuration that could not be read is not known: never taken for
    // the one from before the push, so nothing is confirmed on it and
    // nothing is typed from it.
    let now = read_running_cli(cli, platform).await;
    let mut back = now
        .as_ref()
        .is_ok_and(|now| diff::line_diff(before, now).is_empty());
    // On PAN-OS nothing was committed, but a line left in the candidate
    // would be committed by whoever commits next: whose changes are pending
    // is read again.
    let left = if platform == Platform::PanOs {
        let read = platform::panos_pending_read(cli, admin, false).await;
        change.targets[i]
            .rollback
            .extend(gate_exchanges(cli.take(), secrets));
        Some(read.map(|names| names.iter().any(|n| n == &admin.name)))
    } else {
        None
    };
    // A value ASA prints as `*****` reads the same whatever it was set to:
    // a line typed before the refusal that set one may have changed it, and
    // the configuration read cannot say whether it did.
    let hidden: Vec<&String> = if platform == Platform::CiscoAsa {
        entered.iter().filter(|l| sets_masked(before, l)).collect()
    } else {
        Vec::new()
    };
    let t = &mut change.targets[i];
    if let Some(left) = left.filter(|l| !matches!(l, Ok(false))) {
        t.status = TargetStatus::RollbackFailed;
        t.message = match left {
            Ok(_) => format!("A line was refused ({why}) and nothing was committed, but `{}` still lists {} with pending changes after `{}`: lines this session typed may still be in the candidate configuration, where the next commit on the device would commit them. Check the candidate on the device.", platform::PANOS_PENDING, admin.name, admin.revert()),
            Err(e) => format!("A line was refused ({why}) and nothing was committed, but whether the lines this session typed were reverted from the candidate configuration could not be read ({}). Check the candidate on the device.", gate(&e, secrets)),
        };
    } else if !hidden.is_empty() && now.is_ok() {
        back = false;
        t.status = TargetStatus::RollbackFailed;
        t.message = format!(
            "A line was refused ({why}). Before it, {} set a value the ASA shows only as *****, so whether it is still changed cannot be read, and its reverse would type the mask itself. Nothing was taken out; restore that value by hand.",
            hidden.iter().map(|l| format!("`{}`", gate_line(l.trim(), secrets))).collect::<Vec<_>>().join(", ")
        );
    } else if let Err(e) = &now {
        t.status = TargetStatus::RollbackFailed;
        t.message = format!(
            "The push stopped ({why}), and the running configuration could not be read afterwards ({}), so whether the lines typed before that are still on the device is not known. Nothing was taken out and nothing was confirmed; check the device, or Plan rollback on the change proposes a rollback for your approval.",
            gate(e, secrets)
        );
    } else if back && platform == Platform::PanOs {
        t.status = TargetStatus::PushFailed;
        t.message = format!("A line was refused and nothing was left changed: {why}. Nothing was committed, and only this login's changes were reverted from the candidate (`{}`); other administrators' pending changes were left as they were.", admin.revert());
    } else if back && outside.is_some() {
        t.status = TargetStatus::PushFailed;
        t.message = format!(
            "A line was refused ({why}). The running configuration is as it was before the push."
        );
    } else if back {
        t.status = TargetStatus::PushFailed;
        t.message = format!("A line was refused and nothing was left changed: {why}");
    } else if platform.reverses_lines() {
        let parsed = diff::parse(before);
        let dialect = platform.dialect();
        let reverse = diff::reverse_in(
            dialect,
            &parsed,
            &diff::apply_in(dialect, &parsed, &entered),
        );
        let reverse = match reverse {
            Ok(r) if r.iter().any(|l| diff::masked(l)) => Err(
                "its reverse holds a value the device shows only as *****, which is never typed"
                    .to_string(),
            ),
            r => r,
        };
        if let Err(not) = &reverse {
            t.status = TargetStatus::RollbackFailed;
            t.message = format!("A line was refused ({why}), and the lines typed before it cannot be taken out line by line: {not}. Nothing was taken out; check the device by hand.");
        } else if reverse.as_ref().is_ok_and(Vec::is_empty) {
            t.status = TargetStatus::RollbackFailed;
            t.message = format!("A line was refused ({why}), and the running configuration differs from before the push in a way the lines typed before it do not account for. Nothing was taken out; check the device by hand.");
        } else {
            let reverse = reverse.unwrap_or_default();
            match platform::type_lines(cli, &reverse).await {
                Ok(ex) => {
                    t.rollback.extend(gate_exchanges(ex, secrets));
                    let again = read_running_cli(cli, platform).await.unwrap_or_default();
                    back = diff::line_diff(before, &again).is_empty();
                    let t = &mut change.targets[i];
                    if back {
                        t.status = TargetStatus::PushFailed;
                        t.message = format!("A line was refused ({why}); the {} typed before it {} rolled back by {} reverse, and nothing else was touched.", counted(entered.len(), "line", "lines"), if entered.len() == 1 { "was" } else { "were" }, if entered.len() == 1 { "its" } else { "their" });
                    } else {
                        t.status = TargetStatus::RollbackFailed;
                        t.message = format!("A line was refused ({why}); the lines typed before it were taken out by their reverse, but the running configuration still differs from before the push. Check the device by hand.");
                    }
                }
                Err(rb) => {
                    t.rollback.extend(gate_exchanges(rb.transcript, secrets));
                    t.status = TargetStatus::RollbackFailed;
                    t.message = format!("A line was refused ({why}), and taking out the lines typed before it failed: {}. Nothing else was tried; check the device by hand.", gate(&rb.why, secrets));
                }
            }
        }
    } else {
        t.status = TargetStatus::RollbackFailed;
        t.message = format!("A line was refused ({why}); this session's lines were discarded, but the running configuration still differs from before the push. Check the device by hand.");
    }
    if let Some(said) = &outside {
        let t = &mut change.targets[i];
        t.message = format!("{} {said}", t.message);
    }
    // The revert timer this push started is still running. With the device
    // back as it was, it is confirmed, which keeps nothing of the change;
    // otherwise it is left to put the configuration from before the push
    // back, and the device waits on it.
    if let Checkpoint::Flash {
        revert_timer: true, ..
    } = checkpoint
    {
        let t = &mut change.targets[i];
        let confirmed = if back {
            platform::confirm(cli, platform, checkpoint, &change.id)
                .await
                .ok()
        } else {
            None
        };
        match confirmed {
            Some(ex) => t.rollback.extend(gate_exchanges(ex, secrets)),
            None => {
                let _ = cli.take();
                let at = deadline
                    .unwrap_or_else(|| now_ms() + i64::from(safety::LEGACY_MINUTES) * 60_000);
                t.confirm_by_ms = Some(at);
                t.status = TargetStatus::DeviceRollingBack;
                t.message = format!("{} The revert timer this push started still runs, and puts back the configuration from before the push when it runs out; Corelens reads the device then, and nothing else reaches it until that is settled.", t.message);
                schedule_expiry_check(host, change.id.clone(), t, at);
            }
        }
        change.targets[i].checkpoint = Some(checkpoint.clone());
    }
}

/// The "every line took effect" check, from what the running configuration
/// read after the push holds (`read`). A setting IOS does not print in the
/// running configuration at its value is taken where `show ip ssh` reads it
/// so: as the post-checks read it (`ssh_after`), or read here once where
/// they did not. A line that acts outside the running configuration is not
/// looked for there, and the check says so.
#[allow(clippy::too_many_arguments)]
pub(super) async fn lines_took_effect(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    before: &str,
    commands: &[String],
    shown: &[String],
    read: Result<(), Vec<String>>,
    ssh_after: Option<ssh_server::SshServer>,
    secrets: &redact::Secrets,
) -> Check {
    let missing = read.err().unwrap_or_default();
    let mut confirmed: Vec<(String, String)> = Vec::new();
    let mut still: Vec<String> = Vec::new();
    let readable = |m: &String| !ssh_server::wanted(m).is_empty();
    let ssh_after = match ssh_after {
        Some(s) => Some(s),
        None if platform == Platform::CiscoIos && missing.iter().any(readable) => cli
            .run("show ip ssh")
            .await
            .ok()
            .and_then(|o| ssh_server::read(&o)),
        None => None,
    };
    for m in missing {
        match ssh_after
            .as_ref()
            .filter(|s| ssh_server::confirms(s, &m) == Some(true))
        {
            Some(s) => {
                let read: Vec<String> = ssh_server::wanted(&m)
                    .into_iter()
                    .filter(|(_, v)| v.is_some())
                    .map(|(f, _)| format!("{f} {}", s.get(f).unwrap_or("")))
                    .collect();
                confirmed.push((m, read.join(", ")));
            }
            None => still.push(m),
        }
    }
    let outside = kept_outside(commands);
    let configured = diff::configuration_lines(commands).len();
    let outside_said = if outside.is_empty() {
        String::new()
    } else {
        format!(
            " {} acts outside the running configuration (a key pair kept by the device), so it is not looked for there; the device's reply to it was not a refusal.",
            outside
                .iter()
                .map(|l| format!("`{}`", gate_line(l, secrets)))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let confirmed_said = if confirmed.is_empty() {
        String::new()
    } else {
        format!(
            " {} {} not printed in the running configuration at {} value, and `show ip ssh` reads it as set ({}).",
            confirmed
                .iter()
                .map(|(l, _)| format!("`{}`", gate_line(l, secrets)))
                .collect::<Vec<_>>()
                .join(", "),
            if confirmed.len() == 1 { "is" } else { "are" },
            if confirmed.len() == 1 { "its" } else { "their" },
            gate(
                &confirmed
                    .iter()
                    .map(|(_, r)| r.as_str())
                    .collect::<Vec<_>>()
                    .join("; "),
                secrets
            )
        )
    };
    if still.is_empty() {
        // A value the ASA prints as `*****` is there, but what it was set
        // to cannot be read back: said, not claimed.
        let masked = if platform == Platform::CiscoAsa {
            commands.iter().filter(|l| sets_masked(before, l)).count()
        } else {
            0
        };
        let unread = if masked > 0 {
            format!(" {masked} of them set a value the ASA shows only as *****: the setting is there, but its value cannot be read back.")
        } else {
            String::new()
        };
        let first = lines_there(configured, confirmed.len());
        return Check {
            command: TOOK_EFFECT.into(),
            ok: true,
            output: format!("{first}{unread}{confirmed_said}{outside_said}"),
        };
    }
    let missing: Vec<String> = still
        .iter()
        .map(|m| shown_line(commands, shown, m, secrets))
        .collect();
    Check {
        command: TOOK_EFFECT.into(),
        ok: false,
        output: format!(
            "Not in the running configuration: {}{confirmed_said}{outside_said}",
            gate(&missing.join("; "), secrets)
        ),
    }
}

/// The lines among `lines` that act outside the running configuration
/// ([`diff::outside_running`]): a key pair made, removed or loaded.
pub(super) fn kept_outside(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| diff::outside_running(l))
        .map(str::to_string)
        .collect()
}

/// What a record says of the lines among `lines` the device took that act
/// outside the running configuration, or `None` where there are none: what
/// they did stays on the device whatever the running configuration says,
/// and Corelens removes none of it.
pub(super) fn kept_outside_said(lines: &[String], secrets: &redact::Secrets) -> Option<String> {
    let kept = kept_outside(lines);
    if kept.is_empty() {
        return None;
    }
    let named = kept
        .iter()
        .map(|l| format!("`{}`", gate_line(l, secrets)))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("{named} was taken by the device: what it made or changed (a key pair) is kept outside the running configuration and is still on the device. Corelens never removes a key by itself; see it with `show crypto key mypubkey rsa`, and remove it by hand if it is not wanted."))
}

/// Whether `line`, typed on an ASA whose configuration was `before`, sets
/// a value the device prints as `*****`: the setting it changes is shown
/// masked, before or after.
pub(super) fn sets_masked(before: &str, line: &str) -> bool {
    let typed = line.trim().strip_prefix("no ").unwrap_or(line.trim());
    let words: Vec<&str> = typed.split_whitespace().collect();
    let secret = |w: &str| {
        [
            "pre-shared-key",
            "key",
            "password",
            "ldap-login-password",
            "secret",
        ]
        .contains(&w.to_ascii_lowercase().as_str())
    };
    diff::masked(typed)
        || words.iter().any(|w| secret(w))
        || before.lines().any(|l| {
            let held: Vec<&str> = l.split_whitespace().collect();
            held.iter()
                .position(|w| w.contains(diff::ASA_MASK))
                .is_some_and(|at| {
                    at > 0
                        && words.len() >= at
                        && words[..at]
                            .iter()
                            .zip(&held[..at])
                            .all(|(a, b)| a.eq_ignore_ascii_case(b))
                })
        })
}

/// An allowance of the timer's, as a time limit.
pub(super) fn allowance(ms: i64) -> Duration {
    Duration::from_millis(u64::try_from(ms).unwrap_or(0))
}

/// [`read_running_cli`] within `ms`, as a read under the device's timer is.
pub(super) async fn read_running_within(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    ms: i64,
) -> Result<String, String> {
    read_running_limited(cli, platform, Some(allowance(ms))).await
}

pub(super) async fn read_running_cli(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
) -> Result<String, String> {
    read_running_limited(cli, platform, None).await
}

/// The running configuration as the session reads it for its change: the
/// blocks the change touches where the session was given them
/// ([`platform::baseline_reads`]), each read in turn; the whole of it
/// otherwise, and where a block is refused on its own. All of it within
/// `limit`, where one is given.
async fn read_running_limited(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    limit: Option<Duration>,
) -> Result<String, String> {
    let started = std::time::Instant::now();
    let left = || limit.map(|l| l.saturating_sub(started.elapsed()));
    if let Some(reads) = cli.baseline() {
        let mut parts = Vec::new();
        for read in &reads {
            let out = match left() {
                Some(l) => cli.run_within(read, l).await?,
                None => cli.run(read).await?,
            };
            if platform::refused(&out).is_some() {
                parts.clear();
                break;
            }
            parts.push(out);
        }
        if parts.len() == reads.len() {
            let _ = cli.take();
            return Ok(platform::joined_blocks(&parts));
        }
    }
    let out = match left() {
        Some(l) => cli.run_within(platform.running_command(), l).await?,
        None => cli.run(platform.running_command()).await?,
    };
    let _ = cli.take();
    if platform == Platform::PanOs && platform::refused(&out).is_none() {
        return platform::panos_text::as_set_lines(&out);
    }
    Ok(out.replace("\r\n", "\n"))
}

/// After an unconfirmed commit's timer, reads the device back with
/// [`read_back_when_due`], which only reads; `t` records when.
pub(super) fn schedule_expiry_check(host: &Host<'_>, id: String, t: &mut Target, at_ms: i64) {
    t.read_back_at_ms = Some(at_ms + READ_BACK_GRACE_MS);
    let seq = t.seq;
    #[cfg(test)]
    if let Some(hub) = host.changes {
        if let Ok(mut due) = hub.read_backs.lock() {
            if due.len() >= KEPT_BEFORE {
                due.remove(0);
            }
            due.push((id.clone(), seq));
        }
    }
    let Some(app) = host.app.clone() else { return };
    let port = host.ssh_port;
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let hub = app.state::<ChangeHub>();
        let emit = |c: &Change| {
            let _ = app.emit(EVENT, c);
        };
        let noop = |_: &super::super::Activity| {};
        let host = Host {
            state: state.inner(),
            templates: None,
            ssh_port: port,
            emit: &noop,
            changes: Some(hub.inner()),
            emit_change: &emit,
            source: super::super::Source::Operator,
            app: Some(app.clone()),
        };
        read_back_when_due(&host, &id, seq, at_ms, READ_BACK_GRACE_MS).await;
    });
}
