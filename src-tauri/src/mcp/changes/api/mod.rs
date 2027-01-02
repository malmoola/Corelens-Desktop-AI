//! Changes made through a vendor's API rather than a command line: the
//! Meraki Dashboard, an FMC, a cloud-delivered FMC.
//!
//! A proposal ([`model::Proposal`]) comes from the assistant
//! (`propose_api_change`) or from Diagnose network's fix plan
//! ([`propose_api`]). It waits in the window for the engineer, who can do
//! one of three things with it:
//!
//! - **Download** it ([`proposal_download`]): a Markdown or PDF document an
//!   administrator carries out by hand. Corelens sends nothing; the ledger
//!   records that it was downloaded and not applied, and the proposal stays
//!   open.
//! - **Approve** it ([`api_change_decide`]), with the name of what it
//!   touches typed. Once the decision is in the ledger, Corelens reads the
//!   state of each object the change touches and keeps it, sends the steps
//!   in order through the write module of that API (which takes only the
//!   approval made here), deploys to the affected devices on an FMC and
//!   follows the deployment to its end, then reads the state again and
//!   compares it with what was expected. A step refused or left without a
//!   clear answer, a deployment that fails, or a read-back that does not
//!   match puts the state read before back (and deploys again on an FMC).
//!   A read-back that cannot be read leaves the change unverified, not
//!   rolled back. Nothing is ever sent twice.
//! - **Deny** it.
//!
//! A change that went through can be rolled back by the engineer
//! ([`api_change_rollback`]), again with the name typed.
//!
//! The bodies as given and the state read before are kept in memory for
//! the apply and a rollback; the record, the ledger and the document hold
//! them through the gate, with every field a secret by its name (a PSK, a
//! RADIUS secret, a password, a token, a key) masked, so no key, token or
//! password is written down.

pub mod document;
pub mod model;
pub mod store;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use self::model::*;
use super::secret_lines::SLOT;
use crate::commands::{open_project, AppState};
use crate::mcp::{ledger, redact, tools, Host, Raw, Source};
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

/// Where the page hears of an API change.
pub const EVENT: &str = "corelens://api-change";
/// Every API change's id starts with this, so it is never mistaken for a
/// command-line change's.
pub const ID_PREFIX: &str = "api-";
/// How long an FMC deployment is followed before the record says it is
/// still running.
const DEPLOY_WAIT: Duration = Duration::from_secs(20 * 60);
const MAX_STEPS: usize = 50;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// What is kept in memory only: the bodies as proposed and the state read
/// before, unredacted, for the apply and a rollback.
#[derive(Default)]
pub struct ApiHub {
    proposed: Mutex<HashMap<String, Vec<ApiStep>>>,
    before: Mutex<HashMap<String, Vec<(usize, Value)>>>,
    /// Changes being applied or rolled back now.
    busy: Mutex<HashSet<String>>,
}

impl ApiHub {
    fn take_busy(&self, id: &str) -> Result<(), String> {
        let mut b = self.busy.lock().map_err(db_err)?;
        if !b.insert(id.to_string()) {
            return Err("That change is already being applied or rolled back.".into());
        }
        Ok(())
    }

    fn done(&self, id: &str) {
        if let Ok(mut b) = self.busy.lock() {
            b.remove(id);
        }
    }
}

pub(crate) fn emit(app: &AppHandle, c: &ApiChange) {
    let _ = app.emit(EVENT, c);
}

fn gate_line(text: &str, secrets: &redact::Secrets) -> String {
    redact::gate(text, secrets).unwrap_or_else(|_| redact::MARK.to_string())
}

/// Whether a JSON field's name says its value is a secret: a password, a
/// pre-shared key, a RADIUS secret, a token, an API key.
pub(crate) fn secret_key(name: &str) -> bool {
    let k: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    k == "key"
        || [
            "password",
            "passwd",
            "passphrase",
            "secret",
            "psk",
            "token",
            "community",
        ]
        .iter()
        .any(|w| k.contains(w))
        || [
            "apikey",
            "privatekey",
            "presharedkey",
            "sharedkey",
            "authkey",
            "authenticationkey",
            "encryptionkey",
            "regkey",
            "registrationkey",
            "keystring",
            "authpass",
            "privpass",
            "passcode",
            "pwd",
        ]
        .iter()
        .any(|w| k.ends_with(w))
}

/// Every field a secret by its name, masked; a null or a yes/no is no
/// secret and stays, and so does the slot where the engineer types one.
fn mask_secret_fields(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| {
                    let v = match v {
                        Value::Null | Value::Bool(_) => v,
                        Value::String(s) if s == SLOT => Value::String(s),
                        _ if secret_key(&k) => Value::String(redact::MARK.to_string()),
                        v => mask_secret_fields(v),
                    };
                    (k, v)
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(mask_secret_fields).collect()),
        other => other,
    }
}

/// A body, a state read or an expected value as the record, the ledger and
/// the document may hold it: every field a secret by its name masked, and
/// the rest through the gate.
pub(crate) fn sealed(v: Value, secrets: &redact::Secrets) -> Value {
    ledger::gated(mask_secret_fields(v), secrets)
}

/// A value without the fields that are secrets by their name: what a
/// read-back is compared with, since an API does not return them.
fn without_secret_fields(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| !secret_key(k))
                .map(|(k, v)| (k.clone(), without_secret_fields(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(without_secret_fields).collect()),
        other => other.clone(),
    }
}

/// The secret fields a body sets, named by their place as a person reads
/// it: `radiusServers[].secret`.
fn secret_fields(v: &Value, at: &str, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                let here = if at.is_empty() {
                    k.clone()
                } else {
                    format!("{at}.{k}")
                };
                if secret_key(k) && !v.is_null() && !v.is_boolean() {
                    if !out.contains(&here) {
                        out.push(here);
                    }
                } else {
                    secret_fields(v, &here, out);
                }
            }
        }
        Value::Array(a) => {
            for v in a {
                secret_fields(v, &format!("{at}[]"), out);
            }
        }
        _ => {}
    }
}

/// The fields of a body that wait for a secret the engineer types (the
/// slot in place of a value), each as a JSON pointer and as a person reads
/// it; a refusal for a field that is a secret by its name and holds any
/// other value (whoever proposes never sees a secret, so it may be made
/// up), and for the slot in a field that is not a secret.
fn body_slots(
    v: &Value,
    pointer: &str,
    field: &str,
    out: &mut Vec<(String, String)>,
) -> Result<(), BadField> {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                let p = format!("{pointer}/{}", k.replace('~', "~0").replace('/', "~1"));
                let f = if field.is_empty() {
                    k.clone()
                } else {
                    format!("{field}.{k}")
                };
                if secret_key(k) && !v.is_null() && !v.is_boolean() && !v.is_object() {
                    if v.as_str() == Some(SLOT) {
                        out.push((p, f));
                        continue;
                    }
                    return Err(BadField::Given(f));
                }
                body_slots(v, &p, &f, out)?;
            }
            Ok(())
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                body_slots(v, &format!("{pointer}/{i}"), &format!("{field}[{i}]"), out)?;
            }
            Ok(())
        }
        Value::String(s) if s.contains(SLOT) => Err(BadField::NotSecret(field.to_string())),
        _ => Ok(()),
    }
}

/// Why a body's field is refused: a secret given with the proposal, or
/// the slot in a field that is no secret.
enum BadField {
    Given(String),
    NotSecret(String),
}

/// The slots of a proposal's steps, or why it is refused.
fn proposal_slots(p: &Proposal) -> Result<Vec<SecretSlot>, String> {
    let mut out = Vec::new();
    for (i, s) in p.steps.iter().enumerate() {
        let mut found = Vec::new();
        if let Some(b) = &s.body {
            match body_slots(b, "", "", &mut found) {
                Ok(()) => {}
                Err(BadField::NotSecret(field)) => return Err(format!("Step {} puts {SLOT} in {field}, which is not a secret: a value typed at approval goes only in a field that is a password, key, token or community string.", i + 1)),
                Err(BadField::Given(field)) => return Err(format!("Step {} sets {field} to a value given with the proposal. Whoever proposes a change never sees a secret (Corelens takes them out of everything it shows), so that value was not read and may be made up. Put {SLOT} in its place for the engineer to type in the approval dialog, or leave the field out.", i + 1)),
            }
        }
        if [&s.path, &s.what].iter().any(|t| t.contains(SLOT))
            || s.read.as_deref().is_some_and(|r| r.contains(SLOT))
        {
            return Err(format!("Step {} names {SLOT} outside its body: it takes a value typed at approval only in a body's secret field.", i + 1));
        }
        out.extend(found.into_iter().map(|(pointer, field)| SecretSlot {
            step: i,
            pointer,
            field,
        }));
    }
    Ok(out)
}

/// `steps` with every slot filled with the value typed for it, after each
/// slot is checked to have exactly one value a body can carry.
pub(crate) fn fill_slots(
    steps: &[ApiStep],
    slots: &[SecretSlot],
    values: &[SecretSlotValue],
) -> Result<Vec<ApiStep>, String> {
    for v in values {
        if !slots
            .iter()
            .any(|s| s.step == v.step && s.pointer == v.pointer)
        {
            return Err(format!(
                "A value was typed for step {}, which takes none there.",
                v.step + 1
            ));
        }
    }
    let mut out = steps.to_vec();
    for s in slots {
        let typed: Vec<&SecretSlotValue> = values
            .iter()
            .filter(|v| v.step == s.step && v.pointer == s.pointer)
            .collect();
        let [v] = typed.as_slice() else {
            return Err(format!(
                "Step {} waits for {}, which only you type: type it in the dialog to approve.",
                s.step + 1,
                s.field
            ));
        };
        let value = v.value.as_str();
        let why = if value.is_empty() {
            Some("is empty")
        } else if value.chars().count() > 256 {
            Some("is longer than 256 characters")
        } else if value.chars().any(char::is_control) {
            Some("holds a control character")
        } else if super::secret_lines::holds_mark(value) || value.contains(SLOT) {
            Some("is a mark Corelens writes, not a value")
        } else {
            None
        };
        if let Some(why) = why {
            return Err(format!(
                "The value typed for {} in step {} {why}; type another.",
                s.field,
                s.step + 1
            ));
        }
        let field = out
            .get_mut(s.step)
            .and_then(|st| st.body.as_mut())
            .and_then(|b| b.pointer_mut(&s.pointer))
            .ok_or_else(|| format!("Step {} no longer has {}.", s.step + 1, s.field))?;
        *field = Value::String(value.to_string());
    }
    Ok(out)
}

/// Whether `want` is found in `got`: an object's fields each found in the
/// other's field of the same name, a list element by element at the same
/// length, anything else equal. What an API adds to its answer (an id, its
/// own defaults) is not a mismatch.
fn within(want: &Value, got: &Value) -> bool {
    match (want, got) {
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .all(|(k, v)| b.get(k).is_some_and(|g| within(v, g))),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| within(x, y))
        }
        _ => want == got,
    }
}

/// What a rollback of this proposal cannot put back, in plain words.
fn rollback_limits(p: &Proposal) -> Vec<String> {
    let mut out = Vec::new();
    for (i, st) in p.steps.iter().enumerate() {
        let n = i + 1;
        if st.deletes_from_ordered_list(p.target) {
            out.push(format!("Step {n} deletes a rule from an ordered list. A rollback does not re-create it, since a POST adds a rule at the end of the list and not in its place: re-create it in its place by hand."));
            continue;
        }
        match st.method {
            Method::Put => {
                let mut fields = Vec::new();
                if let Some(b) = &st.body {
                    secret_fields(b, "", &mut fields);
                }
                for f in fields {
                    out.push(format!("Step {n} sets {f}, a secret a read of the API does not return: a rollback cannot put its earlier value back. Set it by hand after a rollback."));
                }
            }
            Method::Delete => out.push(format!("Step {n} is undone by re-creating the object from what was read before it; a secret it held (a key, a password), which a read does not return, is not put back.")),
            Method::Post => {}
        }
    }
    out
}

fn gated_steps(steps: &[ApiStep], secrets: &redact::Secrets) -> Vec<ApiStep> {
    steps
        .iter()
        .map(|s| ApiStep {
            method: s.method,
            path: gate_line(&s.path, secrets),
            body: s.body.clone().map(|b| sealed(b, secrets)),
            read: s.read.as_deref().map(|r| gate_line(r, secrets)),
            what: gate_line(&s.what, secrets),
        })
        .collect()
}

/// A path a step may name: under the API's base, nothing that could name
/// another host or climb out of it, plainly or percent-encoded.
fn path_ok(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 512
        && !path.contains("://")
        && !path.contains("..")
        && !path.contains('%')
        && !path.contains(['\\', '#'])
        // An empty or `.` part is dropped on the way, so the path sent would
        // not be the one shown.
        && !model::without_query(path)
            .trim_start_matches('/')
            .trim_end_matches('/')
            .split('/')
            .any(|part| part == "." || part.is_empty())
        && !path.starts_with("//")
        && !path.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Refuses text an engineer would not see as it is sent: characters that
/// show nothing or turn a line round, and a run of blanks that pushes what
/// follows out of sight.
fn shown_as_sent(p: &Proposal) -> Result<(), String> {
    fn bad(text: &str) -> bool {
        text.chars().any(crate::mcp::ledger_file::unseen) || text.contains(&" ".repeat(20))
    }
    fn walk(v: &Value) -> bool {
        match v {
            Value::String(text) => bad(text),
            Value::Array(a) => a.iter().any(walk),
            Value::Object(m) => m.iter().any(|(k, v)| bad(k) || walk(v)),
            _ => false,
        }
    }
    for (i, s) in p.steps.iter().enumerate() {
        if s.body.as_ref().is_some_and(walk) || bad(&s.what) {
            return Err(format!("Step {} holds a line end, an invisible character or a long run of blanks, so the engineer would not see it as it is sent. Leave it out.", i + 1));
        }
    }
    let t = &p.touches;
    let names = [&t.organization, &t.network, &t.device, &t.object]
        .into_iter()
        .flatten()
        .chain([&t.name, &p.title])
        .chain(p.deploy_to.iter().flat_map(|d| [&d.id, &d.name]))
        .chain(
            p.settings
                .iter()
                .flat_map(|s| [&s.name, &s.before, &s.after]),
        );
    if names.into_iter().any(|text| bad(text)) {
        return Err("A name, the title or a setting of the change holds a line end, an invisible character or a long run of blanks. Write it on one line.".into());
    }
    Ok(())
}

/// The first step whose redaction takes out more than a secret field the
/// engineer fills in: approved, it would send what the dialog does not show.
fn hidden_in(given: &[ApiStep], shown: &[ApiStep]) -> Option<usize> {
    given.iter().zip(shown).position(|(g, s)| {
        g.path != s.path || g.what != s.what || g.read != s.read || g.body != s.body
    })
}

/// Whether the host the change names is one the login may be sent to: an
/// address or a name and nothing else, and for the cloud-delivered FMC one
/// of Cisco's own.
fn host_ok(p: &Proposal) -> Result<(), String> {
    let Some(host) = p.host.as_deref().filter(|_| p.target.deploys()) else {
        return Ok(());
    };
    let ok = match p.target {
        ApiTarget::Cdfmc => corelens_collect::api::cdfmc_host(host).is_some(),
        _ => corelens_collect::api::authority_ok(host),
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{host:?} is not an address or a host name of an FMC (with an optional :port)."
        ))
    }
}

fn check(p: &Proposal) -> Result<(), String> {
    shown_as_sent(p)?;
    if p.title.trim().is_empty() || p.why.trim().is_empty() {
        return Err("An API change needs a title and why.".into());
    }
    if p.credential_id.trim().is_empty() {
        return Err("An API change names the saved login it is made with (credential_id).".into());
    }
    if p.target.deploys() && p.host.as_deref().is_none_or(|h| h.trim().is_empty()) {
        return Err("An FMC change names the FMC's host.".into());
    }
    host_ok(p)?;
    if p.steps.is_empty() || p.steps.len() > MAX_STEPS {
        return Err(format!("An API change has 1 to {MAX_STEPS} steps."));
    }
    for s in &p.steps {
        if !path_ok(&s.path) || s.read.as_deref().is_some_and(|r| !path_ok(r)) {
            return Err(format!(
                "{} is not a path under the API this change may use.",
                s.path
            ));
        }
        if s.method != Method::Delete && s.body.is_none() {
            return Err(format!("{} {} needs a body.", s.method.as_str(), s.path));
        }
        // A deployment goes through deploy_to alone, whose devices are
        // checked by name against the FMC and shown before approval.
        if p.target.deploys()
            && [Some(s.path.as_str()), s.read.as_deref()]
                .into_iter()
                .flatten()
                .any(|p| {
                    without_query(p)
                        .split('/')
                        .any(|part| part.to_ascii_lowercase().starts_with("deployment"))
                })
        {
            return Err(format!("{} is the FMC's deployment, which is not a step of a change: name the devices in deploy_to, and Corelens checks them with the FMC and shows what else would be sent.", s.path));
        }
        // What a rollback puts back is what was read: for a PUT or a
        // DELETE, that is the object the step changes, and no other.
        if let (Method::Put | Method::Delete, Some(r)) = (s.method, s.read.as_deref()) {
            if !r.trim().is_empty()
                && without_query(r).trim_end_matches('/')
                    != without_query(&s.path).trim_end_matches('/')
            {
                return Err(format!(
                    "{} {} reads {r} first, but a rollback puts back what was read: read {} itself (a query may be added).",
                    s.method.as_str(),
                    s.path,
                    without_query(&s.path)
                ));
            }
        }
    }
    for e in &p.expect {
        if !path_ok(&e.path) {
            return Err(format!("{} is not a path to read back.", e.path));
        }
        if e.pointer.split('/').any(secret_key) || mask_secret_fields(e.value.clone()) != e.value {
            return Err(format!(
                "The check of {}{} names a secret, which Corelens does not keep to compare: leave it out.",
                e.path, e.pointer
            ));
        }
    }
    Ok(())
}

/// Keeps a proposal and tells the ledger. Called by the assistant's tool
/// and by a fix plan; it reaches nothing outside this computer.
pub fn propose_api(
    state: &AppState,
    hub: &ApiHub,
    project_id: &str,
    source: &Source,
    proposal: Proposal,
) -> Result<ApiChange, String> {
    crate::licence::permit(state, crate::licence::Action::Proposal)?;
    check(&proposal)?;
    // A mark the gate left, sent back, would set the secret to the mark;
    // a placeholder for a person, a name to the placeholder.
    let step_texts: Vec<String> = proposal
        .steps
        .iter()
        .map(|s| serde_json::to_string(s).unwrap_or_default())
        .collect();
    if step_texts
        .iter()
        .any(|s| super::secret_lines::holds_placeholder(s))
    {
        return Err(format!("A step holds {}, the placeholder Corelens writes where it held back a personal identifier (a user's or a client's name, an e-mail address) from what it shows; sent, it would set that name to the placeholder itself. Leave that field out of the body, or have the engineer set it by hand.", redact::PERSON));
    }
    if step_texts
        .iter()
        .any(|s| super::secret_lines::holds_mark(s))
    {
        return Err(format!("A step holds {}, the mark Corelens leaves where it took a password, key or community string out of what it shows; sent, it would set that secret to the mark itself. Leave that field out of the body, or have the engineer set it by hand.", redact::MARK));
    }
    // A secret field holds the slot the engineer fills, or nothing.
    let secret_slots = proposal_slots(&proposal)?;
    let secrets = crate::mcp::vault_secrets(state);
    if proposal
        .expect
        .iter()
        .any(|e| ledger::gated(e.value.clone(), &secrets) != e.value)
    {
        return Err("A check of the state after holds a secret, which Corelens does not keep to compare: leave it out.".into());
    }
    let steps = gated_steps(&proposal.steps, &secrets);
    if let Some(i) = hidden_in(&proposal.steps, &steps) {
        return Err(format!("Step {} holds something Corelens takes for a password, key or community string and would hide from the engineer, who approves only what is shown. Leave it out, or put {SLOT} in the secret's field for the engineer to type.", i + 1));
    }
    let touches_secret = steps
        .iter()
        .filter_map(|s| s.body.as_ref())
        .any(|b| b.to_string().contains(SLOT));
    let limits = rollback_limits(&proposal);
    let g = |s: &str| gate_line(s, &secrets);
    let kept = Proposal {
        steps,
        title: g(&proposal.title),
        why: g(&proposal.why),
        evidence: proposal.evidence.iter().map(|e| g(e)).collect(),
        settings: proposal
            .settings
            .iter()
            .map(|s| {
                // A setting that is a secret by its name shows neither value.
                let hide = |v: &str| {
                    if secret_key(&s.name) && !v.trim().is_empty() {
                        redact::MARK.to_string()
                    } else {
                        g(v)
                    }
                };
                Setting {
                    name: g(&s.name),
                    before: hide(&s.before),
                    after: hide(&s.after),
                }
            })
            .collect(),
        expect: proposal
            .expect
            .iter()
            .map(|e| Expect {
                path: g(&e.path),
                pointer: g(&e.pointer),
                value: sealed(e.value.clone(), &secrets),
            })
            .collect(),
        risk: g(&proposal.risk),
        blast_radius: g(&proposal.blast_radius),
        manual_steps: proposal.manual_steps.iter().map(|m| g(m)).collect(),
        undo_steps: proposal.undo_steps.iter().map(|m| g(m)).collect(),
        ..proposal.clone()
    };
    let now = now_ms();
    let c = ApiChange {
        id: format!(
            "{ID_PREFIX}{}",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        ),
        project_id: Some(project_id.to_string()),
        source: source.kind().to_string(),
        proposer: source.describe(),
        created_ms: now,
        proposal: kept,
        touches_secret,
        status: ApiStatus::Pending,
        decided_ms: None,
        decided_by: String::new(),
        note: String::new(),
        downloads: Vec::new(),
        before: Vec::new(),
        before_touches_secret: false,
        after: Vec::new(),
        created: Vec::new(),
        applied: 0,
        uncertain: Vec::new(),
        rollback_limits: limits,
        redeploy_pending: false,
        exchanges: Vec::new(),
        secret_slots,
        deployment: None,
        verification: Vec::new(),
        rollback_deployment: None,
        updated_ms: now,
    };
    ledger::note(
        state,
        &secrets,
        Some(project_id),
        "api_change_proposed",
        &c.proposer,
        json!({
            "id": c.id,
            "target": c.proposal.target,
            "touches": c.proposal.touches,
            "title": c.proposal.title,
            "steps": c.proposal.steps.iter().map(|s| json!({ "method": s.method.as_str(), "path": s.path })).collect::<Vec<_>>(),
            "deployTo": c.proposal.deploy_to,
        }),
    )
    .map_err(|e| format!("The proposal was not kept: {e}"))?;
    {
        let conn = state.db.lock().map_err(db_err)?;
        store::put(&conn, &c).map_err(db_err)?;
    }
    if let Ok(mut m) = hub.proposed.lock() {
        m.insert(c.id.clone(), proposal.steps);
    }
    Ok(c)
}

/// `propose_api_change`, for an MCP client or the chat. Returns at once:
/// the engineer approves, downloads or denies it in the window.
pub async fn tool(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = async {
        let app = host
            .app
            .as_ref()
            .ok_or("API changes are decided in the Corelens window, which is not open here.")?;
        let mut proposal: Proposal = tools::args("propose_api_change", arguments)?;
        // A Meraki change is held to the project's Meraki scope before it
        // is kept, so one outside it never waits for a decision.
        if proposal.target == ApiTarget::Meraki {
            // The networks its calls reach, by the Dashboard's own names,
            // are what the dialog says it touches.
            let reached =
                crate::meraki_scope::check_api_change_for(host.state, Some(project_id), &proposal)
                    .await?;
            if !reached.is_empty() {
                proposal.touches.network = Some(reached.join(", "));
            }
        }
        let hub = app.state::<ApiHub>();
        let c = propose_api(host.state, hub.inner(), project_id, &host.source, proposal)?;
        emit(app, &c);
        Ok(format!(
            "Proposed as {} ({} on {}). It waits in Corelens: the engineer approves it (typing {}), downloads it as a document to carry out by hand, or denies it. Nothing has been sent.",
            c.id,
            c.proposal.title,
            c.proposal.target.label(),
            c.confirm_name()
        ))
    }
    .await;
    raw.device = arguments
        .pointer("/touches/name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    raw
}

fn load(state: &AppState, id: &str) -> CmdResult<ApiChange> {
    let conn = state.db.lock().map_err(db_err)?;
    store::get(&conn, id)
        .map_err(db_err)?
        .ok_or_else(|| "That API change is no longer kept.".to_string())
}

fn keep(state: &AppState, app: &AppHandle, c: &mut ApiChange) {
    c.updated_ms = now_ms();
    // A note can quote a reply; nothing typed at approval is kept in it.
    c.note = crate::applog::scrub(&c.note);
    if let Ok(conn) = state.db.lock() {
        if let Err(e) = store::put(&conn, c) {
            crate::applog::warn("change", &format!("API change {} not kept: {e}", c.id));
        }
    }
    emit(app, c);
}

fn of_open_project(state: &AppState, c: &ApiChange) -> CmdResult<String> {
    let project = open_project(state).ok_or("Open the project the change belongs to first.")?;
    if c.project_id.as_deref() != Some(project.as_str()) {
        return Err("That change is not one of the open project's.".into());
    }
    Ok(project)
}

/// The open project's API changes, newest first.
#[tauri::command(async)]
pub fn api_change_list(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> CmdResult<Vec<ApiChange>> {
    let Some(project) = open_project(&state) else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    store::list(&conn, Some(&project), limit.unwrap_or(200).clamp(1, 2000)).map_err(db_err)
}

/// A proposal as a document to carry out by hand, `md` or `pdf`: an API
/// change's, or a command-line change's. Sends nothing; the ledger records
/// that it was downloaded and not applied, and the proposal stays open.
#[tauri::command(async)]
pub fn proposal_download(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    format: String,
) -> CmdResult<Vec<u8>> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    if format != "md" && format != "pdf" {
        return Err("The format is md or pdf.".into());
    }
    let project = open_project(&state).ok_or("Open the project the proposal belongs to first.")?;
    let secrets = crate::mcp::vault_secrets(&state);
    let name = {
        let conn = state.db.lock().map_err(db_err)?;
        crate::db::load_project(&conn, &project)
            .map_err(db_err)?
            .map(|p| p.meta.name)
            .unwrap_or_default()
    };
    let md = if id.starts_with(ID_PREFIX) {
        let mut c = load(&state, &id)?;
        of_open_project(&state, &c)?;
        let md = document::markdown(&name, &c, &secrets);
        c.downloads.push(Download {
            at_ms: now_ms(),
            format: format.clone(),
        });
        record_download(&state, &secrets, &project, &id, &format)?;
        keep(&state, &app, &mut c);
        md
    } else {
        let c = {
            let conn = state.db.lock().map_err(db_err)?;
            super::store::get(&conn, &id)
                .map_err(db_err)?
                .ok_or("That proposal is no longer kept.")?
        };
        if c.project_id.as_deref() != Some(project.as_str()) {
            return Err("That proposal is not one of the open project's.".into());
        }
        let c = super::record::for_export(c, &secrets);
        let mut md = super::record::export_md(&name, std::slice::from_ref(&c));
        md.push_str("\n---\n\nThis proposal was not applied by Corelens when it was downloaded; it remains open in Corelens until it is approved there or denied.\n");
        record_download(&state, &secrets, &project, &id, &format)?;
        md
    };
    match format.as_str() {
        "pdf" => crate::diagnose::pdf::report_pdf(&md, None),
        _ => Ok(md.into_bytes()),
    }
}

fn record_download(
    state: &AppState,
    secrets: &redact::Secrets,
    project: &str,
    id: &str,
    format: &str,
) -> CmdResult<()> {
    ledger::note(
        state,
        secrets,
        Some(project),
        "proposal_downloaded",
        ledger::ENGINEER,
        json!({ "id": id, "format": format, "note": "proposal downloaded, not applied" }),
    )
    .map(|_| ())
    .map_err(|e| format!("The download was not recorded, so it is not given: {e}"))
}

/// Takes the change for this caller alone, then reads it again: a decision
/// or a rollback made while this one waited is seen, and nothing is sent
/// on a record that has moved on. `may` says whether the record as it is
/// now allows what the caller is about to do.
fn claim(
    state: &AppState,
    hub: &ApiHub,
    id: &str,
    may: impl Fn(&ApiChange) -> Result<(), String>,
) -> CmdResult<ApiChange> {
    hub.take_busy(id)?;
    let c = load(state, id).and_then(|c| may(&c).map(|_| c));
    if c.is_err() {
        hub.done(id);
    }
    c
}

/// The engineer's decision on an API change: approve, with the name of what
/// it touches typed exactly as shown, or deny.
#[tauri::command(async)]
pub fn api_change_decide(
    app: AppHandle,
    id: String,
    approve: bool,
    typed: Option<String>,
    note: Option<String>,
    values: Option<Vec<SecretSlotValue>>,
    approver: Option<String>,
) -> CmdResult<ApiChange> {
    let state = app.state::<AppState>();
    let hub = app.state::<ApiHub>();
    let c = load(&state, &id)?;
    let project = of_open_project(&state, &c)?;
    let pending = |c: &ApiChange| {
        if c.status == ApiStatus::Pending {
            Ok(())
        } else {
            Err("That change was already decided.".to_string())
        }
    };
    pending(&c)?;
    let secrets = crate::mcp::vault_secrets(&state);
    if !approve {
        let mut c = claim(&state, &hub, &id, pending)?;
        let denied = ledger::note(
            &state,
            &secrets,
            Some(&project),
            "api_change_decided",
            ledger::ENGINEER,
            json!({ "id": c.id, "decision": "denied", "note": note.clone().unwrap_or_default() }),
        );
        if let Err(e) = denied {
            hub.done(&id);
            return Err(e);
        }
        c.status = ApiStatus::Denied;
        c.decided_ms = Some(now_ms());
        c.decided_by = "operator".into();
        c.note = note.unwrap_or_default();
        if let Ok(mut m) = hub.proposed.lock() {
            m.remove(&c.id);
        }
        keep(&state, &app, &mut c);
        hub.done(&id);
        return Ok(c);
    }
    crate::licence::permit(&state, crate::licence::Action::Change)?;
    let expected = c.confirm_name();
    let typed = typed.unwrap_or_default();
    if typed.trim() != expected {
        return Err(format!("Type {expected} to approve this change."));
    }
    // A second person's name, where an administrator's policy asks for one.
    let second = crate::policy::second_approver(&id, approver.as_deref(), &ledger::os_account())?;
    crate::policy::take_approver(&id);
    let mut c = claim(&state, &hub, &id, pending)?;
    let steps = match hub.proposed.lock().map_err(db_err)?.get(&c.id).cloned() {
        Some(s) => s,
        None if !c.touches_secret => c.proposal.steps.clone(),
        None => {
            hub.done(&id);
            return Err("This proposal held a secret, which Corelens keeps in memory only, and Corelens has restarted since. Download it to carry it out by hand, or ask for it again.".into());
        }
    };
    // The fields waiting for a secret get the one typed for them, in
    // memory only; the record and the ledger never hold it (a secret field
    // is masked by its name), and the app's log is held to it.
    let mut values = values.unwrap_or_default();
    let filled = fill_slots(&steps, &c.secret_slots, &values);
    for v in &mut values {
        if filled.is_ok() {
            crate::applog::remember_secret(&v.value);
        }
        zeroize::Zeroize::zeroize(&mut v.value);
    }
    let steps = match filled {
        Ok(s) => s,
        Err(e) => {
            hub.done(&id);
            return Err(e);
        }
    };
    let typed_for: Vec<&str> = c.secret_slots.iter().map(|s| s.field.as_str()).collect();
    if let Err(e) = ledger::note(
        &state,
        &secrets,
        Some(&project),
        "api_change_decided",
        ledger::ENGINEER,
        {
            let mut body = json!({ "id": c.id, "decision": "approved", "nameTyped": true, "secretTypedFor": typed_for });
            if let Some(name) = &second {
                body["secondApprover"] = json!(name);
            }
            body
        },
    ) {
        hub.done(&c.id);
        return Err(format!(
            "Nothing was sent: the approval could not be recorded ({e})."
        ));
    }
    c.status = ApiStatus::Running;
    c.decided_ms = Some(now_ms());
    c.decided_by = "operator".into();
    keep(&state, &app, &mut c);
    let shown = c.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        apply(&app2, c, steps, typed, expected).await;
        app2.state::<ApiHub>().done(&id);
    });
    Ok(shown)
}

/// For an FMC change waiting for its decision: each device it would be
/// deployed to as the FMC names it, and what else already waits on it,
/// which the deployment sends too. Reads only.
#[tauri::command]
pub async fn api_change_preflight(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<Vec<DeployCheck>> {
    crate::licence::permit(&state, crate::licence::Action::Change)?;
    let c = load(&state, &id)?;
    of_open_project(&state, &c)?;
    let objects: Vec<(usize, &str)> = c
        .proposal
        .steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.method != Method::Post)
        .map(|(i, s)| (i, without_query(&s.path)))
        .collect();
    if !c.proposal.target.deploys() || (c.proposal.deploy_to.is_empty() && objects.is_empty()) {
        return Ok(Vec::new());
    }
    let session = Session::open(&state, &c, &c.proposal.steps).await?;
    let mut out = if c.proposal.deploy_to.is_empty() {
        Vec::new()
    } else {
        session.deploy_check(&c.proposal.deploy_to).await?
    };
    // What each step changes, by the FMC's own name for it: the path holds
    // an id, and the proposal's words are the proposer's.
    for (step, path) in objects {
        let named = session.read(path).await.ok().and_then(|o| {
            let of = |k: &str| o.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
            let name = of("name")?;
            Some(match of("type") {
                Some(t) => format!("{name} ({t})"),
                None => name.to_string(),
            })
        });
        out.push(DeployCheck {
            id: path.to_string(),
            shown: String::new(),
            named,
            listed: false,
            pending: Vec::new(),
            step: Some(step),
        });
    }
    Ok(out)
}

/// Puts back the state read before a change that went through, on the
/// engineer's word, with the name typed again, and a second approver's
/// name where an administrator's policy asks for one.
#[tauri::command(async)]
pub fn api_change_rollback(
    app: AppHandle,
    id: String,
    typed: String,
    approver: Option<String>,
) -> CmdResult<ApiChange> {
    let state = app.state::<AppState>();
    let hub = app.state::<ApiHub>();
    let c = load(&state, &id)?;
    let project = of_open_project(&state, &c)?;
    let may = |c: &ApiChange| {
        if c.may_roll_back() {
            Ok(())
        } else {
            Err("That change has nothing Corelens can put back.".to_string())
        }
    };
    may(&c)?;
    let expected = c.confirm_name();
    if typed.trim() != expected {
        return Err(format!("Type {expected} to roll this change back."));
    }
    // A rollback sends to the controller as an approval does, so it needs
    // the same second person where the policy asks for one.
    let second = crate::policy::second_approver(&id, approver.as_deref(), &ledger::os_account())?;
    crate::policy::take_approver(&id);
    let mut c = claim(&state, &hub, &id, may)?;
    let kept_before = hub.before.lock().ok().and_then(|m| m.get(&c.id).cloned());
    let before = match kept_before {
        Some(b) => b,
        None if !c.before_touches_secret => {
            c.before.iter().map(|s| (s.step, s.body.clone())).collect()
        }
        None => {
            hub.done(&id);
            return Err("The state read before this change held a secret, which Corelens keeps in memory only, and Corelens has restarted since. Undo it by hand, as its document says.".into());
        }
    };
    let steps = hub
        .proposed
        .lock()
        .ok()
        .and_then(|m| m.get(&c.id).cloned())
        .unwrap_or_else(|| c.proposal.steps.clone());
    let secrets = crate::mcp::vault_secrets(&state);
    if let Err(e) = ledger::note(
        &state,
        &secrets,
        Some(&project),
        "api_change_rollback_approved",
        ledger::ENGINEER,
        {
            let mut body = json!({ "id": c.id, "nameTyped": true });
            if let Some(name) = &second {
                body["secondApprover"] = json!(name);
            }
            body
        },
    ) {
        hub.done(&c.id);
        return Err(format!(
            "Nothing was sent: the rollback could not be recorded ({e})."
        ));
    }
    let was = c.status;
    c.status = ApiStatus::Running;
    keep(&state, &app, &mut c);
    let shown = c.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app2.state::<AppState>();
        match Session::open(&state, &c, &steps).await {
            Err(e) => {
                c.status = was;
                c.note = format!("The rollback was not started; nothing was sent: {e}");
            }
            Ok(session) => match approval(&c, &typed, &expected) {
                None => {
                    c.status = was;
                    c.note = "The rollback was not started; nothing was sent: the approval did not match.".into();
                }
                Some(ok) => {
                    let keep_here = |c: &mut ApiChange| keep(&state, &app2, c);
                    match put_back(&state, &session, &ok, &mut c, &steps, &before, &keep_here).await
                    {
                        Ok(()) => {
                            c.status = ApiStatus::RolledBack;
                            c.note = "Rolled back: the state read before the change was put back."
                                .into();
                            if !c.rollback_limits.is_empty() {
                                c.note.push_str(" What a rollback cannot put back is listed with the change: do that by hand.");
                            }
                        }
                        Err(e) => {
                            c.status = ApiStatus::RollbackFailed;
                            c.note = format!("The rollback did not complete: {e}. Roll back again to carry on from where it stopped, or undo the rest by hand, as the change's document says.");
                        }
                    }
                }
            },
        }
        note_outcome(&state, &c, "api_change_rolled_back");
        keep(&state, &app2, &mut c);
        app2.state::<ApiHub>().done(&id);
    });
    Ok(shown)
}

// ------------------------------------------------------------------ apply

/// A signed-in API.
enum Session {
    Meraki(corelens_meraki::Client),
    Fmc {
        client: corelens_collect::api::ApiClient,
        auth: corelens_collect::api::fmc_write::Auth,
    },
}

/// The approval the write module of the change's API takes.
enum Approval {
    Meraki(corelens_meraki::write::Approved),
    Fmc(corelens_collect::api::fmc_write::Approved),
}

/// Why a call did not give what was asked.
#[derive(Debug, Clone)]
enum Fail {
    /// The API answered no, or nothing was sent: nothing changed.
    Refused(String),
    /// The API answered that the object is not there.
    NotFound(String),
    /// No clear answer: the request may or may not have been carried out.
    Unknown(String),
}

impl Fail {
    fn text(&self) -> &str {
        match self {
            Fail::Refused(t) | Fail::NotFound(t) | Fail::Unknown(t) => t,
        }
    }

    fn meraki(e: corelens_meraki::Error) -> Fail {
        use corelens_meraki::Error as E;
        let t = e.to_string();
        match e {
            E::Api { status: 404, .. } => Fail::NotFound(t),
            E::Api { status, .. } if status < 500 => Fail::Refused(t),
            E::Unauthorised | E::Refused(_) => Fail::Refused(t),
            E::Api { .. } | E::Network(_) | E::Decode(_) => Fail::Unknown(t),
        }
    }

    fn fmc(e: corelens_collect::api::ApiError) -> Fail {
        use corelens_collect::api::ApiError as E;
        let t = e.to_string();
        match &e {
            E::Status(404, _) => Fail::NotFound(t),
            E::Status(s, _) if *s < 500 => Fail::Refused(t),
            E::Auth(_) | E::Tls(_) | E::PinMismatch { .. } | E::NotApproved { .. } => {
                Fail::Refused(t)
            }
            // Only a request that went out is in doubt; the write module
            // says so of every one it sent and had no answer to.
            E::Transport(m) if !m.contains("may or may not") => Fail::Refused(t),
            E::Status(..) | E::Transport(_) | E::Body(_) => Fail::Unknown(t),
        }
    }
}

/// Made here, after the decision is recorded, and nowhere else.
fn approval(c: &ApiChange, typed: &str, expected: &str) -> Option<Approval> {
    match c.proposal.target {
        ApiTarget::Meraki => {
            corelens_meraki::write::Approved::after_approval(&c.id, typed, expected)
                .map(Approval::Meraki)
        }
        ApiTarget::Fmc | ApiTarget::Cdfmc => {
            corelens_collect::api::fmc_write::Approved::after_approval(&c.id, typed, expected)
                .map(Approval::Fmc)
        }
    }
}

/// Where the devices an FMC change names are not the devices the FMC has
/// under those ids: in words, one each.
fn deploy_mismatch(checks: &[DeployCheck]) -> Option<String> {
    let wrong: Vec<String> = checks
        .iter()
        .filter(|d| !d.matches())
        .map(|d| match &d.named {
            None => format!("the FMC has no device {} (shown as {})", d.id, d.shown),
            Some(n) => format!(
                "device {} is {n} on the FMC, not {} as the change shows",
                d.id, d.shown
            ),
        })
        .collect();
    (!wrong.is_empty()).then(|| wrong.join("; "))
}

impl Session {
    /// Signs in for a change whose calls are `steps`. A Meraki change is
    /// held to its project's Meraki scope here, with the calls about to be
    /// sent, before anything is.
    async fn open(state: &AppState, c: &ApiChange, steps: &[ApiStep]) -> Result<Session, String> {
        let project = c.project_id.as_deref();
        let cred = c.proposal.credential_id.as_str();
        match c.proposal.target {
            ApiTarget::Meraki => {
                let sent = Proposal {
                    steps: steps.to_vec(),
                    ..c.proposal.clone()
                };
                crate::meraki_scope::check_api_change_for(state, project, &sent).await?;
                let key = crate::meraki::key_of(state, cred)?;
                crate::vault_commands::note_use(
                    state,
                    project,
                    cred,
                    "API change",
                    corelens_meraki::BASE,
                );
                Ok(Session::Meraki(corelens_meraki::Client::new(key)))
            }
            ApiTarget::Fmc | ApiTarget::Cdfmc => {
                use corelens_collect::api::{
                    api_host_for, conntest, fmc, fmc_write, pin_id, ApiClient, AwaitsApproval,
                    PinPolicy,
                };
                let host = c
                    .proposal
                    .host
                    .as_deref()
                    .ok_or("The change names no FMC.")?;
                host_ok(&c.proposal)?;
                let login = crate::vault_commands::api_credentials(state, cred)?;
                let client = if c.proposal.target == ApiTarget::Cdfmc {
                    // A public site: one of Cisco's own hosts, its certificate
                    // checked as any browser would. No kept fingerprint counts.
                    fmc_write::cloud_client(host, 60)
                        .map_err(|e| format!("{e}. Nothing was sent."))?
                } else {
                    let api_host = api_host_for(host, login.port);
                    let (pin_host, pin_port) = pin_id(&api_host);
                    let known = crate::discovery::load_host_keys(state)?
                        .lock()
                        .ok()
                        .and_then(|k| k.known(&pin_host, pin_port));
                    let Some(fingerprint) = known else {
                        // Its certificate is read, with nothing sent, so that
                        // there is one for the person to look at.
                        let certificate = conntest::reach(&api_host, conntest::REACH_TIMEOUT)
                            .await
                            .map_err(|u| u.message)?;
                        crate::api_certificates::wait_for(
                            state,
                            &project
                                .map(str::to_string)
                                .or_else(|| crate::commands::open_project(state))
                                .unwrap_or_default(),
                            &AwaitsApproval {
                                host: pin_host,
                                port: pin_port,
                                certificate,
                            },
                        );
                        return Err(format!("{api_host}'s certificate has not been approved yet, so nothing was sent. Check its fingerprint and approve it in the project's Settings, Host keys, then approve this change again."));
                    };
                    ApiClient::new(&api_host, PinPolicy::Pinned(fingerprint), 60)
                        .map_err(|e| e.to_string())?
                };
                crate::vault_commands::note_use(state, project, cred, "API change", &client.host);
                let auth = if c.proposal.target == ApiTarget::Fmc {
                    fmc_write::Auth::Token(
                        fmc::login(&client, &login.username, &login.secret)
                            .await
                            .map_err(|e| e.to_string())?,
                    )
                } else {
                    fmc_write::cloud_auth(&client, &login.secret)
                        .await
                        .map_err(|e| e.to_string())?
                };
                Ok(Session::Fmc { client, auth })
            }
        }
    }

    async fn read(&self, path: &str) -> Result<Value, Fail> {
        match self {
            Session::Meraki(c) => c.get::<Value>(path, &[]).await.map_err(Fail::meraki),
            Session::Fmc { client, auth } => {
                corelens_collect::api::fmc_write::read(client, auth, path)
                    .await
                    .map_err(Fail::fmc)
            }
        }
    }

    async fn send(
        &self,
        ok: &Approval,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Fail> {
        match (self, ok) {
            (Session::Meraki(c), Approval::Meraki(a)) => {
                use corelens_meraki::write::{send, Method as M};
                let m = match method {
                    Method::Put => M::Put,
                    Method::Post => M::Post,
                    Method::Delete => M::Delete,
                };
                send(c, a, m, path, body).await.map_err(Fail::meraki)
            }
            (Session::Fmc { client, auth }, Approval::Fmc(a)) => {
                use corelens_collect::api::fmc_write::{send, Method as M};
                let m = match method {
                    Method::Put => M::Put,
                    Method::Post => M::Post,
                    Method::Delete => M::Delete,
                };
                send(client, auth, a, m, path, body)
                    .await
                    .map_err(Fail::fmc)
            }
            _ => Err(Fail::Refused("the approval is not for this API".into())),
        }
    }

    async fn deploy(&self, ok: &Approval, devices: &[String]) -> Result<Deployment, String> {
        match (self, ok) {
            (Session::Fmc { client, auth }, Approval::Fmc(a)) => {
                corelens_collect::api::fmc_write::deploy(client, auth, a, devices, DEPLOY_WAIT)
                    .await
                    .map(|d| Deployment {
                        task: d.task,
                        status: d.status,
                        ok: d.ok,
                        said: d.said,
                        nothing_pending: d.nothing_pending,
                    })
                    .map_err(|e| e.to_string())
            }
            _ => Err("nothing deploys through this API".into()),
        }
    }

    /// Each device named, as the FMC names it, with what waits on it.
    async fn deploy_check(&self, devices: &[DeployDevice]) -> Result<Vec<DeployCheck>, String> {
        let Session::Fmc { client, auth } = self else {
            return Ok(Vec::new());
        };
        let ids: Vec<String> = devices.iter().map(|d| d.id.clone()).collect();
        let found = corelens_collect::api::fmc_write::deploy_check(client, auth, &ids)
            .await
            .map_err(|e| e.to_string())?;
        Ok(devices
            .iter()
            .zip(found)
            .map(|(d, f)| DeployCheck {
                id: d.id.clone(),
                shown: d.name.clone(),
                named: f.named,
                listed: f.listed,
                pending: f.pending,
                step: None,
            })
            .collect())
    }

    fn is_fmc(&self) -> bool {
        matches!(self, Session::Fmc { .. })
    }
}

fn exchange(c: &mut ApiChange, phase: &str, method: &str, path: &str, ok: bool, said: &str) {
    c.exchanges.push(Exchange {
        at_ms: now_ms(),
        phase: phase.into(),
        method: method.into(),
        path: path.into(),
        ok,
        // A reply can quote what was sent; a secret typed at approval is
        // held to the app log's list of secrets it never writes.
        said: redact::cut(&crate::applog::scrub(said), 500),
    });
}

fn note_outcome(state: &AppState, c: &ApiChange, kind: &str) {
    let secrets = crate::mcp::vault_secrets(state);
    ledger::note_logged(
        state,
        &secrets,
        c.project_id.as_deref(),
        kind,
        ledger::CORELENS,
        json!({
            "id": c.id,
            "status": c.status.as_str(),
            "note": c.note,
            "applied": c.applied,
            "exchanges": c.exchanges,
            "deployment": c.deployment,
            "verification": c.verification,
            "rollbackDeployment": c.rollback_deployment,
        }),
    );
}

/// A read state made fit to send back: what an FMC writes into its own
/// answers (`links`, `metadata`) is taken out, and on a POST the old id too.
fn restorable(session: &Session, body: &Value, recreate: bool) -> Value {
    let mut v = body.clone();
    if let (true, Some(m)) = (session.is_fmc(), v.as_object_mut()) {
        m.remove("links");
        m.remove("metadata");
        if recreate {
            m.remove("id");
        }
    }
    v
}

/// The collection a path's object is in: `/a/b/{id}` -> `/a/b`.
fn parent(path: &str) -> String {
    let p = without_query(path).trim_end_matches('/');
    p.rsplit_once('/')
        .map(|(a, _)| a.to_string())
        .unwrap_or_default()
}

/// Undoes the steps still standing (the first `applied`), last first,
/// each once: a step undone is counted off at once, so a rollback stopped
/// part way and started again carries on where it stopped and sends
/// nothing twice. Then deploys again where the API deploys. Stops at the
/// first refusal and says which.
async fn put_back(
    state: &AppState,
    session: &Session,
    ok: &Approval,
    c: &mut ApiChange,
    steps: &[ApiStep],
    before: &[(usize, Value)],
    keep: &(dyn Fn(&mut ApiChange) + Sync),
) -> Result<(), String> {
    let secrets = crate::mcp::vault_secrets(state);
    let mut undid = c.redeploy_pending;
    while c.applied > 0 {
        let i = c.applied - 1;
        let st = steps
            .get(i)
            .ok_or_else(|| format!("step {} is not in the change", i + 1))?;
        let shown = gate_line(&st.path, &secrets);
        if st.deletes_from_ordered_list(c.proposal.target) {
            return Err(format!("step {} ({shown}) deleted a rule from an ordered list, which Corelens does not re-create: a POST would add it at the end of the list, not in its place. Re-create it in its place by hand", i + 1));
        }
        let kept = before.iter().find(|(s, _)| *s == i).map(|(_, v)| v);
        let (method, path, body) = match st.method {
            Method::Put => {
                let b = kept.ok_or_else(|| format!("no state was read before step {}", i + 1))?;
                (
                    Method::Put,
                    st.path.clone(),
                    Some(restorable(session, b, false)),
                )
            }
            Method::Post => {
                let id = c
                    .created
                    .iter()
                    .find(|(s, _)| *s == i)
                    .map(|(_, id)| id.clone())
                    .ok_or_else(|| format!("step {} did not say what it created", i + 1))?;
                (
                    Method::Delete,
                    format!("{}/{}", without_query(&st.path).trim_end_matches('/'), id),
                    None,
                )
            }
            Method::Delete => {
                let b = kept.ok_or_else(|| format!("no state was read before step {}", i + 1))?;
                if c.uncertain.contains(&i) {
                    // Whether the DELETE was made is read before anything
                    // is re-created.
                    let at = st.read_path().unwrap_or(&st.path).to_string();
                    let at_shown = gate_line(&at, &secrets);
                    match session.read(&at).await {
                        Ok(_) => {
                            exchange(
                                c,
                                "rollback",
                                "GET",
                                &at_shown,
                                true,
                                "still there: the DELETE was not made",
                            );
                            c.applied = i;
                            keep(c);
                            continue;
                        }
                        Err(Fail::NotFound(e)) => {
                            exchange(
                                c,
                                "rollback",
                                "GET",
                                &at_shown,
                                true,
                                &format!("gone: the DELETE was made ({e})"),
                            );
                        }
                        Err(e) => {
                            exchange(c, "rollback", "GET", &at_shown, false, e.text());
                            return Err(format!(
                                "whether step {} ({shown}) was made could not be read: {}",
                                i + 1,
                                e.text()
                            ));
                        }
                    }
                }
                (
                    Method::Post,
                    parent(&st.path),
                    Some(restorable(session, b, true)),
                )
            }
        };
        let answer = session.send(ok, method, &path, body.as_ref()).await;
        let path_shown = gate_line(&path, &secrets);
        match answer {
            Ok(_) => {
                exchange(
                    c,
                    "rollback",
                    method.as_str(),
                    &path_shown,
                    true,
                    "put back",
                );
                c.applied = i;
                undid = true;
                keep(c);
            }
            Err(e) => {
                exchange(c, "rollback", method.as_str(), &path_shown, false, e.text());
                keep(c);
                let how = match e {
                    Fail::Unknown(_) => "got no clear answer",
                    _ => "was refused",
                };
                return Err(format!(
                    "{} {path_shown} {how}: {}",
                    method.as_str(),
                    e.text()
                ));
            }
        }
    }
    if c.proposal.target.deploys() && undid {
        let ids: Vec<String> = c.proposal.deploy_to.iter().map(|d| d.id.clone()).collect();
        let d = session.deploy(ok, &ids).await;
        exchange(
            c,
            "rollback",
            "POST",
            "/deployment/deploymentrequests",
            d.as_ref().is_ok_and(|d| d.ok),
            &match &d {
                Ok(d) => d.said.clone(),
                Err(e) => e.clone(),
            },
        );
        match d {
            Ok(d) if d.ok => {
                c.redeploy_pending = false;
                c.rollback_deployment = Some(d);
            }
            Ok(d) => {
                let said = d.said.clone();
                c.redeploy_pending = true;
                c.rollback_deployment = Some(d);
                keep(c);
                return Err(format!(
                    "the state was put back but its deployment did not end well: {said}"
                ));
            }
            Err(e) => {
                c.redeploy_pending = true;
                keep(c);
                return Err(format!(
                    "the state was put back but could not be deployed: {e}"
                ));
            }
        }
        keep(c);
    }
    Ok(())
}

/// What the read-back must show, each with whether it is compared as a
/// part of what is read (`true`) or whole. The proposal's expectations are
/// compared whole. Where it gave none, each field a PUT set is read again
/// from its object and must be found there: what the API adds to its answer
/// (an id) is no mismatch, and a field a secret by its name, which an API
/// does not return, is not compared, nor is a field holding a vault
/// secret, so no secret is kept in the record's comparison.
fn expectations(
    c: &ApiChange,
    steps: &[ApiStep],
    secrets: &redact::Secrets,
) -> Vec<(Expect, bool)> {
    if !c.proposal.expect.is_empty() {
        return c
            .proposal
            .expect
            .iter()
            .map(|e| (e.clone(), false))
            .collect();
    }
    let mut out = Vec::new();
    for st in steps.iter().filter(|s| s.method == Method::Put) {
        let Some(Value::Object(m)) = &st.body else {
            continue;
        };
        let path = st.read_path().unwrap_or(&st.path).to_string();
        for (k, v) in m {
            if secret_key(k) || ledger::gated(v.clone(), secrets) != *v {
                continue;
            }
            out.push((
                Expect {
                    path: path.clone(),
                    pointer: format!("/{}", k.replace('~', "~0").replace('/', "~1")),
                    value: without_secret_fields(v),
                },
                true,
            ));
        }
    }
    out
}

async fn apply(
    app: &AppHandle,
    mut c: ApiChange,
    steps: Vec<ApiStep>,
    typed: String,
    expected: String,
) {
    let state = app.state::<AppState>();
    let hub = app.state::<ApiHub>();
    let fail = |c: &mut ApiChange, status: ApiStatus, note: String| {
        c.status = status;
        c.note = note;
    };

    let session = match Session::open(&state, &c, &steps).await {
        Ok(s) => s,
        Err(e) => {
            fail(&mut c, ApiStatus::Failed, format!("Nothing was sent: {e}"));
            note_outcome(&state, &c, "api_change_failed");
            keep(&state, app, &mut c);
            return;
        }
    };
    let Some(ok) = approval(&c, &typed, &expected) else {
        fail(
            &mut c,
            ApiStatus::Failed,
            "Nothing was sent: the approval did not match.".into(),
        );
        keep(&state, app, &mut c);
        return;
    };

    let keep_here = |c: &mut ApiChange| keep(&state, app, c);
    carry_out(&state, hub.inner(), &session, &ok, c, &steps, &keep_here).await;
}

/// An approved change once signed in: on an FMC the devices it deploys to
/// checked against the FMC's names for them, the state before read and
/// kept, the steps sent in order and each once, the deployment on an FMC,
/// the read-back, and on a refusal, an answer that never came or a
/// mismatch the state before put back. `keep` is told the record each time
/// it changes. Returns the record as it ended.
async fn carry_out(
    state: &AppState,
    hub: &ApiHub,
    session: &Session,
    ok: &Approval,
    mut c: ApiChange,
    steps: &[ApiStep],
    keep: &(dyn Fn(&mut ApiChange) + Sync),
) -> ApiChange {
    let secrets = crate::mcp::vault_secrets(state);
    let fail = |c: &mut ApiChange, status: ApiStatus, note: String| {
        c.status = status;
        c.note = note;
    };

    // The devices a deployment would reach are the ones the engineer saw.
    if c.proposal.target.deploys() && !c.proposal.deploy_to.is_empty() {
        let checked = session.deploy_check(&c.proposal.deploy_to).await;
        let why = match &checked {
            Err(e) => Some(format!(
                "the devices to deploy to could not be read from the FMC ({e})"
            )),
            Ok(d) => deploy_mismatch(d),
        };
        if let Some(why) = why {
            fail(
                &mut c,
                ApiStatus::Failed,
                format!("Nothing was sent: {why}."),
            );
            note_outcome(state, &c, "api_change_failed");
            keep(&mut c);
            return c;
        }
    }

    // The state before, read and kept: what a rollback puts back.
    let mut before: Vec<(usize, Value)> = Vec::new();
    for (i, st) in steps.iter().enumerate() {
        let Some(path) = st.read_path() else { continue };
        match session.read(path).await {
            Ok(v) => {
                let g = sealed(v.clone(), &secrets);
                c.before_touches_secret |= g != v;
                c.before.push(Snapshot {
                    step: i,
                    path: gate_line(path, &secrets),
                    body: g,
                });
                exchange(
                    &mut c,
                    "before",
                    "GET",
                    &gate_line(path, &secrets),
                    true,
                    "read",
                );
                before.push((i, v));
            }
            Err(e) => {
                exchange(
                    &mut c,
                    "before",
                    "GET",
                    &gate_line(path, &secrets),
                    false,
                    e.text(),
                );
                // A step on what an earlier POST of the same change creates
                // has nothing to read until that POST is made.
                let after_post = matches!(e, Fail::NotFound(_))
                    && steps[..i].iter().any(|p| {
                        p.method == Method::Post && {
                            let list = without_query(&p.path).trim_end_matches('/');
                            without_query(path).starts_with(&format!("{list}/"))
                        }
                    });
                let note = if after_post {
                    format!("Nothing was sent: step {} changes {path}, which is not there yet: an earlier step of this change creates it, and the state before each step is read before any is sent. Propose the creation and the change to what it creates as separate changes.", i + 1)
                } else {
                    format!(
                        "Nothing was sent: the state before could not be read at {path} ({}).",
                        e.text()
                    )
                };
                fail(&mut c, ApiStatus::Failed, note);
                note_outcome(state, &c, "api_change_failed");
                keep(&mut c);
                return c;
            }
        }
    }
    if let Ok(mut m) = hub.before.lock() {
        m.insert(c.id.clone(), before.clone());
    }
    if let Err(e) = ledger::note(
        state,
        &secrets,
        c.project_id.as_deref(),
        "api_change_push_started",
        ledger::CORELENS,
        json!({ "id": c.id, "before": c.before }),
    ) {
        fail(
            &mut c,
            ApiStatus::Failed,
            format!("Nothing was sent: the start could not be recorded ({e})."),
        );
        keep(&mut c);
        return c;
    }
    keep(&mut c);

    // The steps, in order, each once.
    let mut refused: Option<String> = None;
    // A POST whose answer never came: what it may have created has no id.
    let mut post_in_doubt: Option<String> = None;
    for (i, st) in steps.iter().enumerate() {
        let answer = session
            .send(ok, st.method, &st.path, st.body.as_ref())
            .await;
        let shown = gate_line(&st.path, &secrets);
        match answer {
            Ok(v) => {
                c.applied = i + 1;
                if st.method == Method::Post {
                    if let Some(id) = v.get("id").and_then(|x| {
                        x.as_str()
                            .map(str::to_string)
                            .or_else(|| x.as_u64().map(|n| n.to_string()))
                    }) {
                        c.created.push((i, id));
                    }
                }
                exchange(&mut c, "apply", st.method.as_str(), &shown, true, "done");
            }
            Err(e) => {
                exchange(&mut c, "apply", st.method.as_str(), &shown, false, e.text());
                let n = i + 1;
                let m = st.method.as_str();
                refused = Some(match (&e, st.method) {
                    (Fail::Unknown(t), Method::Put | Method::Delete) => {
                        // It may have been made: it is undone with the rest.
                        c.applied = n;
                        c.uncertain.push(i);
                        format!("step {n} ({m} {shown}) got no clear answer ({t}), so it may have been made")
                    }
                    (Fail::Unknown(t), Method::Post) => {
                        c.uncertain.push(i);
                        post_in_doubt = Some(format!("step {n} ({m} {shown}) may have created an object Corelens cannot name, since its answer never came: look for it in the vendor's interface and delete it by hand if it is there"));
                        format!("step {n} ({m} {shown}) got no clear answer ({t})")
                    }
                    (e, _) => format!("step {n} ({m} {shown}) was refused: {}", e.text()),
                });
                keep(&mut c);
                break;
            }
        }
        keep(&mut c);
    }

    let mut why = refused;

    // The deployment, on an FMC.
    let mut not_deployed: Option<String> = None;
    if why.is_none() && c.proposal.target.deploys() {
        let ids: Vec<String> = c.proposal.deploy_to.iter().map(|d| d.id.clone()).collect();
        match session.deploy(ok, &ids).await {
            Ok(d) => {
                exchange(
                    &mut c,
                    "deploy",
                    "POST",
                    "/deployment/deploymentrequests",
                    d.ok,
                    &d.said,
                );
                if !d.ok {
                    why = Some(format!("the deployment did not end well: {}", d.said));
                } else if d.nothing_pending {
                    not_deployed = Some(d.said.clone());
                }
                c.deployment = Some(d);
            }
            Err(e) => {
                exchange(
                    &mut c,
                    "deploy",
                    "POST",
                    "/deployment/deploymentrequests",
                    false,
                    &e,
                );
                why = Some(format!("the deployment could not be requested: {e}"));
            }
        }
        keep(&mut c);
    }

    // The read-back.
    let mut unread: Option<String> = None;
    if why.is_none() {
        let mut read: HashMap<String, Result<Value, Fail>> = HashMap::new();
        for (e, part) in expectations(&c, steps, &secrets) {
            if !read.contains_key(&e.path) {
                let got = session.read(&e.path).await;
                if let Ok(v) = &got {
                    c.after.push(Snapshot {
                        step: 0,
                        path: gate_line(&e.path, &secrets),
                        body: sealed(v.clone(), &secrets),
                    });
                }
                exchange(
                    &mut c,
                    "verify",
                    "GET",
                    &gate_line(&e.path, &secrets),
                    got.is_ok(),
                    got.as_ref().err().map(Fail::text).unwrap_or("read"),
                );
                read.insert(e.path.clone(), got);
            }
            let (found, good, missing) = match read.get(&e.path) {
                Some(Ok(v)) => {
                    let found = if e.pointer.is_empty() {
                        v.clone()
                    } else {
                        v.pointer(&e.pointer).cloned().unwrap_or(Value::Null)
                    };
                    let good = if part {
                        within(&e.value, &found)
                    } else {
                        found == e.value
                    };
                    (found, good, false)
                }
                Some(Err(f)) => {
                    unread.get_or_insert_with(|| {
                        format!("{} ({})", gate_line(&e.path, &secrets), f.text())
                    });
                    (Value::Null, false, true)
                }
                None => (Value::Null, false, true),
            };
            c.verification.push(Verified {
                path: gate_line(&e.path, &secrets),
                pointer: e.pointer.clone(),
                expected: sealed(e.value.clone(), &secrets),
                found: sealed(found, &secrets),
                ok: good,
                unread: missing,
            });
        }
        if let Some(bad) = c.verification.iter().find(|v| !v.ok && !v.unread) {
            why = Some(format!(
                "the read-back did not match at {}{}",
                bad.path, bad.pointer
            ));
        }
    }

    match why {
        None => {
            let deployed = c.proposal.target.deploys() && not_deployed.is_none();
            let made = if deployed {
                "Made and deployed"
            } else {
                "Made"
            };
            match (&unread, &not_deployed) {
                (None, None) => {
                    c.status = ApiStatus::Verified;
                    c.note = if deployed {
                        "Made, deployed, and read back as expected.".into()
                    } else {
                        "Made and read back as expected.".into()
                    };
                    note_outcome(state, &c, "api_change_verified");
                }
                (Some(at), _) => {
                    c.status = ApiStatus::Unverified;
                    c.note = format!("{made}, but {at} could not be read back, so whether it holds is not known. Corelens did not roll it back: read it in the vendor's interface, and Roll back if it is wrong.");
                    if let Some(said) = &not_deployed {
                        c.note.push_str(&format!(" Not deployed: {said}"));
                    }
                    note_outcome(state, &c, "api_change_unverified");
                }
                (None, Some(said)) => {
                    c.status = ApiStatus::NotDeployed;
                    c.note = format!("Made on the FMC and read back as expected, but not deployed: {said} Deploy it from Deploy > Deployment once the devices are right, or Roll back.");
                    note_outcome(state, &c, "api_change_not_deployed");
                }
            }
        }
        Some(why) if c.applied == 0 => {
            match post_in_doubt {
                Some(doubt) => fail(
                    &mut c,
                    ApiStatus::RollbackFailed,
                    format!("{why}. Nothing else was changed, but {doubt}."),
                ),
                None => fail(
                    &mut c,
                    ApiStatus::Failed,
                    format!("Nothing was changed: {why}."),
                ),
            }
            note_outcome(state, &c, "api_change_failed");
        }
        Some(why) => {
            match put_back(state, session, ok, &mut c, steps, &before, keep).await {
                Ok(()) => match post_in_doubt {
                    Some(doubt) => fail(&mut c, ApiStatus::RollbackFailed, format!("{why}; the steps before it were put back, but {doubt}.")),
                    None => fail(&mut c, ApiStatus::Failed, format!("{why}; the state read before was put back.")),
                },
                Err(e) => fail(&mut c, ApiStatus::RollbackFailed, format!("{why}; putting the state back did not complete: {e}. Roll back to carry on from where it stopped, or undo the rest by hand, as the change's document says.")),
            }
            note_outcome(state, &c, "api_change_failed");
        }
    }
    keep(&mut c);
    c
}

/// Proposes one step of a diagnosis's fix plan as an API change, and marks
/// the step with it: the fix plan's review then offers it beside the
/// command-line proposals, to approve, download or deny.
pub fn propose_for_plan_step(
    state: &AppState,
    hub: &ApiHub,
    project_id: &str,
    run_id: &str,
    step: &mut corelens_diagnose::model::PlanStep,
    proposal: Proposal,
) -> Result<ApiChange, String> {
    let source = Source::Diagnose {
        run: run_id.to_string(),
    };
    let c = propose_api(state, hub, project_id, &source, proposal)?;
    step.api_proposal_id = Some(c.id.clone());
    step.status = corelens_diagnose::model::StepStatus::Proposed;
    Ok(c)
}
