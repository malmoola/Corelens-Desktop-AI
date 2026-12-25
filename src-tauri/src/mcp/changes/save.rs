use super::*;

/// `propose_save_config`, with the id the caller chose.
pub async fn propose_save_as(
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
    raw.result = propose_save_inner(host, project_id, arguments, &mut raw, Some(id)).await;
    raw
}

/// `propose_save_config`.
pub async fn propose_save(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = propose_save_inner(host, project_id, arguments, &mut raw, None).await;
    raw
}

pub(super) async fn propose_save_inner(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    raw: &mut Raw,
    id: Option<String>,
) -> Result<String, String> {
    crate::policy::permit_changes()?;
    let hub = host
        .changes
        .ok_or("Saving configurations is not available from here.")?;
    let args: SaveArgs = tools::args("propose_save_config", arguments)?;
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
    let login = super::super::login_for(host.state, project_id, &args.target, host.ssh_port)?;
    not_held(
        host.state,
        login.device.label(),
        &login.address,
        login.port,
        None,
    )?;
    let id = id.unwrap_or_else(new_id);
    let proposer = host.source.describe();
    ledger::note_logged(
        host.state,
        &secrets,
        Some(project_id),
        "change.proposed",
        &proposer,
        json!({ "change": id, "kind": Kind::Save, "source": host.source.kind(), "reason": args.reason.trim(), "devices": [args.target] }),
    );
    let mut s = open_login(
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
    let place = s.place();
    raw.address = place.clone();
    // Only FortiOS's save depends on what is configured, and only there is
    // the running configuration read before it is known whether there is
    // anything to save.
    if s.platform.save_command().is_none() && s.platform != Platform::FortiOs {
        s.wire.close().await;
        return Ok(format!("{} ({}) runs {}: a committed change is already its saved configuration, so there is nothing to save.", s.label, place, s.platform.name()));
    }
    // What saving would write over: the startup configuration against the
    // running one. That running read is what the engineer approves saving,
    // and the save is held to it.
    let running = match read_running(&mut s).await {
        Ok(r) => r,
        Err(e) => {
            s.wire.close().await;
            return Err(gate(&e, &secrets));
        }
    };
    let save_cmd = match (s.platform, platform::save_command_in(s.platform, &running)) {
        (_, Some(cmd)) => cmd,
        (Platform::FortiOs, None) => {
            s.wire.close().await;
            return match platform::fortios_cfg_save(&running) {
                platform::CfgSave::Revert(timeout) => Err(format!("{} ({}) is not saved by Corelens: {}.", s.label, place, platform::fortios_revert_refused(timeout))),
                _ => Ok(format!("{} ({}) runs FortiOS and saves every committed change as it is made (cfg-save automatic), so there is nothing to save.", s.label, place)),
            };
        }
        (_, None) => {
            s.wire.close().await;
            return Ok(format!("{} ({}) runs {}: a committed change is already its saved configuration, so there is nothing to save.", s.label, place, s.platform.name()));
        }
    };
    raw.command = save_cmd.into();
    // FortiOS does not print the configuration it saved: the dialog shows
    // what would be saved, and says so.
    let predicted = if s.platform == Platform::FortiOs {
        let mut shown = vec![DiffLine { mark: " ".into(), text: "(FortiOS does not show its saved configuration to compare with: saving writes the running configuration below as it was read for this proposal)".into() }];
        shown.extend(gate(&running, &secrets).lines().map(|l| DiffLine {
            mark: " ".into(),
            text: l.to_string(),
        }));
        s.wire.close().await;
        shown
    } else {
        let startup = s
            .wire
            .run("show startup-config")
            .await
            .unwrap_or_default()
            .replace("\r\n", "\n");
        s.wire.close().await;
        diff::line_diff(&gate(&startup, &secrets), &gate(&running, &secrets))
    };
    let created = now_ms();
    let platform = s.platform;
    hub.keep_before(&id, 0, running.clone());
    let mut change = Change {
        id,
        project_id: Some(project_id.to_string()),
        kind: Kind::Save,
        source: host.source.kind().into(),
        proposer: host.source.describe(),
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
            platform,
            platform_name: platform.name().into(),
            commands: vec![save_cmd.into()],
            touches_secret: false,
            verify_commands: Vec::new(),
            verify_ratings: Vec::new(),
            assessment: Assessment { class: risk::Class::Medium, hard_blocks: Vec::new(), summary: "Makes the running configuration the one the device starts with; the saved configuration it replaces is gone.".into() },
            predicted,
            predicted_is_model: false,
            rollback_plan: "None: the startup configuration is overwritten.".into(),
            status: TargetStatus::Pending,
            message: String::new(),
            checkpoint: None,
            snapshot: gate(&running, &secrets),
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
                change.targets[0].status = TargetStatus::SaveFailed;
                change.targets[0].message =
                    "Nothing was saved: the decision could not be recorded.".into();
                record(host, &change);
                return Ok(summary(&change));
            }
        }
    }
    change.status = ChangeStatus::Running;
    let _pushing = hub.pushing(project_id);
    change.targets[0].status = TargetStatus::Running;
    change.targets[0].message = "Saving…".into();
    record(host, &change);
    let ok = save_on(host, hub, project_id, &mut change, &secrets).await;
    change.status = if ok {
        ChangeStatus::Done
    } else {
        ChangeStatus::Failed
    };
    record(host, &change);
    note_device(host, &change, 0, "change.save", &secrets);
    note_finished(host, &change, &secrets);
    Ok(summary(&change))
}

/// Saves the running configuration the engineer approved saving, and only
/// that: the device is read again in the session that saves, and where a
/// change waits on its timer, or what is running moved since the proposal,
/// nothing is written.
pub(super) async fn save_on(
    host: &Host<'_>,
    hub: &ChangeHub,
    project_id: &str,
    change: &mut Change,
    secrets: &redact::Secrets,
) -> bool {
    let lock = hub.device_lock(&change.targets[0].address).await;
    let _held = lock.lock().await;
    let target = change.targets[0].device.clone();
    if let Err(e) = not_held(
        host.state,
        &target,
        &change.targets[0].address,
        change.targets[0].port,
        Some(&change.id),
    ) {
        change.targets[0].status = TargetStatus::SaveFailed;
        change.targets[0].message = format!("Nothing was saved: {e}");
        return false;
    }
    // Nothing is sent before the ledger holds that the save started.
    let started = json!({ "seq": 0, "device": change.targets[0].device, "address": change.targets[0].address, "port": change.targets[0].port });
    if let Err(e) = note(
        host,
        change,
        "change.save_started",
        ledger::CORELENS,
        started,
        secrets,
    ) {
        change.targets[0].status = TargetStatus::SaveFailed;
        change.targets[0].message = format!(
            "Nothing was saved: {e}, and nothing is written to a device before it is recorded."
        );
        return false;
    }
    let mut s = match open_approved(
        host,
        project_id,
        &change.targets[0],
        For {
            change: &change.id,
            step: "save",
            secrets,
        },
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            change.targets[0].status = TargetStatus::SaveFailed;
            change.targets[0].message = gate(&e, secrets);
            return false;
        }
    };
    let platform = s.platform;
    let mut cli = Cli::new(&mut s.wire);
    let refused = match confirm_waiting(&mut cli, platform).await {
        Some(said) => Some(format!("Nothing was saved: {}. Saving now would write it to the startup configuration, where its timer cannot take it back, so only reads were sent.", gate(&said, secrets))),
        None => match read_running_cli(&mut cli, platform).await {
            Err(e) => Some(format!("Nothing was saved: the running configuration could not be read to compare with what the proposal showed ({}). Propose the save again.", gate(&e, secrets))),
            Ok(now) if moved_since_proposal(host, &change.id, &change.targets[0], &now, secrets) => {
                Some("Nothing was saved: the running configuration changed after the save was proposed, so what saving would write is no longer what was approved; propose the save again.".to_string())
            }
            Ok(_) => None,
        },
    };
    let reads = gate_exchanges(cli.take(), secrets);
    if let Some(why) = refused {
        drop(cli);
        s.wire.close().await;
        let t = &mut change.targets[0];
        t.push = reads;
        t.status = TargetStatus::SaveFailed;
        t.message = why;
        return false;
    }
    // The save the engineer approved, as the dialog showed it.
    let command = change.targets[0]
        .commands
        .first()
        .cloned()
        .unwrap_or_default();
    let r = platform::save(&mut cli, &command).await;
    let t = &mut change.targets[0];
    t.push = reads;
    let ok = match r {
        Ok(ex) => {
            t.push.extend(gate_exchanges(ex, secrets));
            t.status = TargetStatus::Saved;
            t.message = "Saved: the running configuration is now the startup configuration.".into();
            true
        }
        Err(f) => {
            t.push.extend(gate_exchanges(f.transcript, secrets));
            t.status = TargetStatus::SaveFailed;
            t.message = format!("Saving failed: {}", gate(&f.why, secrets));
            false
        }
    };
    drop(cli);
    say_unrecorded(t, s.wire.failures());
    s.wire.close().await;
    ok
}
