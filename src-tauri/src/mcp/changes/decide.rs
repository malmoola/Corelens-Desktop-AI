use super::*;

/// A secret the engineer typed in the approval dialog, for line `line` of
/// device `seq`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotArg {
    pub seq: u32,
    pub line: usize,
    pub value: String,
}

/// The engineer's decision on a proposal: the devices approved (by
/// `seq`), and for each high-risk one, its name typed again in
/// `typed`, in the same order as `approve`; the secrets typed for the
/// lines that wait for one (`values`), and the devices whose change
/// Corelens cannot undo, ticked as accepted (`irreversible`). Nothing
/// approved is a denial.
#[allow(clippy::too_many_arguments)]
#[tauri::command(async)]
pub fn change_decide(
    state: State<'_, AppState>,
    hub: State<'_, ChangeHub>,
    id: String,
    approve: Vec<u32>,
    typed: Vec<String>,
    note: Option<String>,
    request: Option<record::Edit>,
    values: Option<Vec<SlotArg>>,
    irreversible: Option<Vec<u32>>,
) -> CmdResult<()> {
    let values = values
        .unwrap_or_default()
        .into_iter()
        .map(|v| SlotValue {
            seq: v.seq,
            line: v.line,
            value: zeroize::Zeroizing::new(v.value),
        })
        .collect();
    decide_with_request(
        state.inner(),
        hub.inner(),
        &id,
        approve,
        &typed,
        note,
        request,
        Extras {
            values,
            accepted: irreversible.unwrap_or_default(),
        },
    )
}

/// What the dialog gives beside the devices approved and their names: the
/// secrets typed and the devices whose change cannot be undone ticked as
/// accepted.
#[derive(Default, Debug)]
pub(crate) struct Extras {
    pub(crate) values: Vec<SlotValue>,
    pub(crate) accepted: Vec<u32>,
}

/// The engineer's decision, checked: a high-risk device, and one with a
/// hard block, is approved only with its name typed (in `typed`, in the
/// order of `approve`).
#[cfg(test)]
pub(crate) fn decide_as_operator(
    state: &AppState,
    hub: &ChangeHub,
    id: &str,
    approve: Vec<u32>,
    typed: &[String],
    note: Option<String>,
) -> CmdResult<()> {
    decide_with_request(
        state,
        hub,
        id,
        approve,
        typed,
        note,
        None,
        Extras::default(),
    )
}

/// [`decide_as_operator`], with the secrets typed and the ticks given in
/// the dialog.
#[cfg(test)]
pub(crate) fn decide_with_extras(
    state: &AppState,
    hub: &ChangeHub,
    id: &str,
    approve: Vec<u32>,
    typed: &[String],
    extras: Extras,
) -> CmdResult<()> {
    decide_with_request(state, hub, id, approve, typed, None, None, extras)
}

/// Every approved device whose change Corelens cannot undo is ticked as
/// accepted, and every line of an approved device that waits for a secret
/// has one, which a line editor takes as text. No value is ever quoted
/// back.
pub fn check_extras(change: &Change, approve: &[u32], extras: &Extras) -> Result<(), String> {
    for v in &extras.values {
        let t = change
            .targets
            .iter()
            .find(|t| t.seq == v.seq)
            .ok_or("A value was typed for a device the proposal does not have.")?;
        if !approve.contains(&v.seq) || !t.secret_slots.contains(&v.line) {
            return Err(format!(
                "A value was typed for line {} of {}, which takes none.",
                v.line + 1,
                t.device
            ));
        }
    }
    for seq in approve {
        let Some(t) = change.targets.iter().find(|t| t.seq == *seq) else {
            continue;
        };
        if t.irreversible() && !extras.accepted.contains(seq) {
            return Err(format!(
                "Corelens cannot undo the change on {}: tick \"I accept this cannot be undone by Corelens\" to approve it.",
                t.device
            ));
        }
        for line in &t.secret_slots {
            let typed = extras
                .values
                .iter()
                .filter(|v| v.seq == *seq && v.line == *line)
                .collect::<Vec<_>>();
            let [v] = typed.as_slice() else {
                return Err(format!(
                    "Line {} of {} waits for a value only you type: type it in the dialog to approve.",
                    line + 1,
                    t.device
                ));
            };
            if let Some(why) = secret_lines::value_refused(&v.value) {
                return Err(format!(
                    "The value typed for line {} of {} {why}; type another.",
                    line + 1,
                    t.device
                ));
            }
        }
    }
    Ok(())
}

/// Whether approving this device needs its name typed: any high-risk
/// device, and any with a hard block (which is always high risk).
pub fn needs_typed_name(t: &Target) -> bool {
    t.assessment.class == risk::Class::High || !t.assessment.hard_blocks.is_empty()
}

/// Whether approving this device of `change` needs its name typed: every
/// keep, whatever its risk, and on any other kind as [`needs_typed_name`]
/// says, which takes in every rollback that restores a whole configuration.
pub fn needs_typed_name_in(change: &Change, t: &Target) -> bool {
    change.kind == Kind::Keep || needs_typed_name(t)
}

/// Every approved device that needs it has its name typed again, exactly
/// as shown.
pub fn check_confirmations(
    change: &Change,
    approve: &[u32],
    typed: &[String],
) -> Result<(), String> {
    for (n, seq) in approve.iter().enumerate() {
        let t = change
            .targets
            .iter()
            .find(|t| t.seq == *seq)
            .ok_or("That proposal has no such device.")?;
        if needs_typed_name_in(change, t) && t.device.trim().is_empty() {
            // Nothing typed would be its name.
            return Err("This device has no name to type. Give it one in its inspector, then propose the change again.".into());
        }
        if needs_typed_name_in(change, t)
            && typed.get(n).map(|s| s.trim()) != Some(t.device.as_str())
        {
            if change.kind == Kind::Keep {
                return Err(format!("Keeping a change whose checks failed needs the device's name typed: type {}, to keep it.", t.device));
            }
            if change.kind == Kind::Rollback {
                return Err(format!(
                    "This rollback of {} is high risk: type its name, {}, to approve it.",
                    t.device, t.device
                ));
            }
            let raised = t
                .blast_radius
                .as_ref()
                .filter(|b| !b.raised.is_empty() && b.class_by_text != risk::Class::High);
            if let (Some(b), true) = (raised, t.assessment.hard_blocks.is_empty()) {
                let what = if b.has_unknown() {
                    "has lines whose reach Corelens cannot assess"
                } else {
                    "has lines that reach beyond the device"
                };
                return Err(format!(
                    "{} {what}: type its name, {}, to approve them.",
                    t.device, t.device
                ));
            }
            let why = if t.assessment.hard_blocks.is_empty() {
                "can stop traffic"
            } else {
                "can cut it off"
            };
            return Err(format!(
                "{} has lines that {why}: type its name, {}, to approve them.",
                t.device, t.device
            ));
        }
    }
    Ok(())
}

/// Reads one device of a change back, at the engineer's click: its timer
/// status and its running configuration, and nothing else.
#[tauri::command]
pub async fn change_read_back(app: AppHandle, id: String, seq: u32) -> CmdResult<Change> {
    let state = app.state::<AppState>();
    let hub = app.state::<ChangeHub>();
    let emit = |c: &Change| {
        let _ = app.emit(EVENT, c);
    };
    let noop = |_: &super::super::Activity| {};
    let host = Host {
        state: state.inner(),
        templates: None,
        ssh_port: 22,
        emit: &noop,
        changes: Some(hub.inner()),
        emit_change: &emit,
        source: super::super::Source::Operator,
        app: Some(app.clone()),
    };
    read_back_as(&host, &id, seq, When::Asked)
        .await
        .map(|(c, _)| c)
}
