use super::*;

/// The engineer's decision on a proposal: the devices approved (by
/// `seq`), and for each high-risk one, its name typed again in
/// `typed`, in the same order as `approve`. Nothing approved is a denial.
#[tauri::command(async)]
pub fn change_decide(
    state: State<'_, AppState>,
    hub: State<'_, ChangeHub>,
    id: String,
    approve: Vec<u32>,
    typed: Vec<String>,
    note: Option<String>,
    request: Option<record::Edit>,
) -> CmdResult<()> {
    decide_with_request(
        state.inner(),
        hub.inner(),
        &id,
        approve,
        &typed,
        note,
        request,
    )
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
    decide_with_request(state, hub, id, approve, typed, note, None)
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
