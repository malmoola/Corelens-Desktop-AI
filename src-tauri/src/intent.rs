//! Intent checks in the application and over the assistants' tool.
//!
//! The assertions live in the project document under `assertions`, the
//! page's to edit and save. Corelens judges them over a collection run on
//! demand (`corelens-intent`), with no model and no device, and keeps no
//! verdict: a run is kept and judging it again gives the same answer.
//!
//! - The page sends its current assertions with `intent_evaluate`, and
//!   with a second run gets which assertions passed there and fail now.
//! - When a collection or an import finishes, [`EVENT`] asks the page to
//!   judge the new run against the one before it.
//! - The `intents` tool lets an assistant list and evaluate the assertions
//!   as last saved, and draft one. A draft is only ever offered: it names
//!   devices the newest run has, is judged once, is kept in memory and shown
//!   to the engineer, and goes into the document only when the engineer
//!   adds it there. Drafting needs an investigation the engineer approved,
//!   and is refused while the application is read-only.

use std::collections::HashMap;
use std::sync::Mutex;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::State;

use corelens_intent::{Assertion, Check, Endpoint, Evaluated, Over, Via};

use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::mcp::{ledger, redact, Host};
use crate::vault_commands::db_err;

/// Asks the page to judge a run that just finished: `{ projectId, runId, previous }`.
pub const EVENT: &str = "corelens://intents";
/// Tells the page an assistant offered a draft: `{ projectId, id }`.
pub const DRAFTS_EVENT: &str = "corelens://intent-drafts";
/// The most drafts kept for one project; the oldest go first.
const MAX_DRAFTS: usize = 20;

// ------------------------------------------------------------ the run

/// A run that can be judged: not a dry run, not still going, and holding
/// at least one device.
fn judgeable(r: &cdb::RunSummary) -> bool {
    !r.plan_only && r.devices > 0 && r.status != "running"
}

/// What the run's times mean, in words.
fn times_of(source: &str) -> &'static str {
    if source == "import" {
        "when the files were imported"
    } else {
        "Corelens's clock when the reply arrived"
    }
}

/// A collection run as the checks read it: every device's rows with their
/// command, log line, time and hash, and why each table a device holds no
/// row of is empty.
pub(crate) fn run_input(
    conn: &Connection,
    run: &cdb::RunSummary,
    catalogs: &[corelens_catalog::Catalog],
) -> Result<corelens_intent::Run, String> {
    let devices = cdb::query_input(conn, &run.id).map_err(db_err)?;
    let summaries = cdb::list_devices(conn, &run.id).map_err(db_err)?;
    let mut coverage = std::collections::BTreeMap::new();
    for d in &devices {
        let log = cdb::list_log(conn, &run.id, Some(&d.device_id)).map_err(db_err)?;
        let summary = summaries.iter().find(|s| s.device_id == d.device_id);
        for (table, _) in cdb::TABLES {
            if !d.rows(table).is_empty() {
                continue;
            }
            let c = crate::cite::coverage_of(
                &run.source,
                run.started_ms,
                0,
                &log,
                summary,
                table,
                catalogs,
            )?;
            coverage.insert((d.device_id.clone(), (*table).to_string()), c);
        }
    }
    let source = if run.source == "import" {
        corelens_intent::RunSource::Import
    } else {
        corelens_intent::RunSource::Live
    };
    Ok(corelens_intent::Run {
        id: run.id.clone(),
        source,
        started_ms: run.started_ms,
        devices,
        coverage,
    })
}

fn catalogs_for(app: Option<&tauri::AppHandle>) -> std::sync::Arc<Vec<corelens_catalog::Catalog>> {
    let dir = match app {
        Some(app) => crate::collection::catalog_dir(app).ok(),
        None => crate::collection::repo_root()
            .map(|r| r.join("resources/catalog"))
            .filter(|p| p.exists()),
    };
    dir.and_then(|d| crate::collection::catalogs_in(&d).ok())
        .unwrap_or_default()
}

/// A verdict made safe to show or send: each value cleaned of what its
/// keyword announces, then the whole checked; one that still looks as if
/// it holds a secret is replaced by an unjudged verdict that says so, and
/// the others survive.
fn safe(e: &Evaluated, secrets: &redact::Secrets) -> Value {
    let v = ledger::gated(serde_json::to_value(e).unwrap_or(Value::Null), secrets);
    let text = v.to_string();
    match redact::gate(&text, secrets) {
        Ok(clean) if clean == text => v,
        Ok(clean) => serde_json::from_str(&clean).unwrap_or_else(|_| withheld(e)),
        Err(redact::Withheld) => withheld(e),
    }
}

fn withheld(e: &Evaluated) -> Value {
    json!({ "id": e.id, "kind": e.kind, "run": e.run, "verdict": "unjudged", "reason": format!("withheld: the result of {} held something that looks like a secret", e.id), "gaps": [], "withheld": true })
}

/// An assertion that passed in the earlier run and fails in the later.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub id: String,
    pub from: String,
    pub to: String,
}

/// What changed between two judgements of the same assertions: each one
/// whose verdict is not what it was, by id.
pub fn transitions(before: &[Evaluated], after: &[Evaluated]) -> Vec<Transition> {
    let word = |e: &Evaluated| {
        if e.verdict.is_pass() {
            "pass"
        } else if e.verdict.is_fail() {
            "fail"
        } else {
            "unjudged"
        }
    };
    after
        .iter()
        .filter_map(|a| {
            let b = before.iter().find(|b| b.id == a.id)?;
            (word(a) != word(b)).then(|| Transition {
                id: a.id.clone(),
                from: word(b).into(),
                to: word(a).into(),
            })
        })
        .collect()
}

/// One run's verdicts as the page shows them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Judged {
    pub run: String,
    pub source: String,
    pub started_ms: i64,
    /// What the times of its cites mean.
    pub times: &'static str,
    pub results: Vec<Value>,
    /// Against the earlier run asked for: each verdict that is not what it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub against: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<Transition>,
}

fn run_of(conn: &Connection, project_id: &str, id: &str) -> Result<cdb::RunSummary, String> {
    cdb::list_runs(conn, project_id)
        .map_err(db_err)?
        .into_iter()
        .find(|r| r.id == id.trim())
        .ok_or_else(|| format!("{} is not a collection run of the open project.", id.trim()))
}

fn judge(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    project_id: &str,
    run_id: &str,
    assertions: &[Assertion],
    against: Option<&str>,
) -> Result<Judged, String> {
    let catalogs = catalogs_for(app);
    let secrets = crate::mcp::vault_secrets(state);
    let (run, earlier) = crate::db::reading(&state.db, |conn| {
        let run = run_input(conn, &run_of(conn, project_id, run_id)?, &catalogs)?;
        let earlier = match against.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => Some(run_input(conn, &run_of(conn, project_id, id)?, &catalogs)?),
            None => None,
        };
        Ok((run, earlier))
    })?;
    let now = corelens_intent::evaluate(&run, assertions);
    let changed = earlier
        .as_ref()
        .map(|e| transitions(&corelens_intent::evaluate(e, assertions), &now))
        .unwrap_or_default();
    Ok(Judged {
        run: run.id.clone(),
        source: if run.source == corelens_intent::RunSource::Import {
            "import".into()
        } else {
            "live".into()
        },
        started_ms: run.started_ms,
        times: times_of(if run.source == corelens_intent::RunSource::Import {
            "import"
        } else {
            "live"
        }),
        results: now.iter().map(|e| safe(e, &secrets)).collect(),
        against: earlier.map(|e| e.id),
        transitions: changed,
    })
}

/// The page's assertions judged over a run of the open project, and,
/// with `against`, what changed since that earlier run. Reads only what
/// the runs hold: no device is asked and no model is used.
#[tauri::command(async)]
pub fn intent_evaluate(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    run_id: String,
    assertions: Value,
    against: Option<String>,
) -> Result<Judged, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    let doc = corelens_intent::Document::from_value(&assertions)?;
    judge(
        &state,
        Some(&app),
        &project_id,
        &run_id,
        &doc.assertions,
        against.as_deref(),
    )
}

/// A collection or an import of `project_id` finished as `run_id`: the
/// page is asked to judge it against the judgeable run before it. Nothing
/// is judged or kept here.
pub fn run_finished(
    app: &tauri::AppHandle,
    state: &AppState,
    epoch: u64,
    project_id: &str,
    run_id: &str,
) {
    let runs = match state.db.lock() {
        Ok(conn) => cdb::list_runs(&conn, project_id).unwrap_or_default(),
        Err(_) => return,
    };
    if let Some(previous) = previous_of(&runs, run_id) {
        crate::commands::emit_in(
            app,
            epoch,
            EVENT,
            json!({ "projectId": project_id, "runId": run_id, "previous": previous }),
        );
    }
}

/// For a run that finished and can be judged, the judgeable run before it
/// that finished too (newest first, as `list_runs` gives them), if any;
/// `None` for a run that is not to be judged. What a run that was stopped
/// had not read cannot be judged, and would read as a verdict that changed.
fn previous_of(runs: &[cdb::RunSummary], run_id: &str) -> Option<Option<String>> {
    let at = runs.iter().position(|r| r.id == run_id)?;
    if runs[at].status != "finished" || !judgeable(&runs[at]) {
        return None;
    }
    Some(
        runs.iter()
            .filter(|r| r.id != run_id && r.started_ms <= runs[at].started_ms)
            .find(|r| judgeable(r) && r.status == "finished")
            .map(|r| r.id.clone()),
    )
}

// ------------------------------------------------------------ drafts

/// An assertion an assistant drafted, as the engineer is shown it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub id: String,
    pub project_id: String,
    /// The typed assertion, as the document would hold it.
    pub assertion: Value,
    /// Its verdict over the run it was drafted against.
    pub evaluated: Value,
    pub run: String,
    /// Who drafted it.
    pub drafted_by: String,
    pub at_ms: i64,
}

/// The drafts the window has been offered, by project. Held in the
/// window's state, never written down and never shared with another
/// window's.
#[derive(Default)]
pub struct Drafts(Mutex<HashMap<String, Vec<Draft>>>);

/// The drafts an assistant offered in the open project and the engineer
/// has neither added nor discarded.
#[tauri::command(async)]
pub fn intent_drafts(state: State<'_, AppState>, project_id: String) -> Result<Vec<Draft>, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    Ok(drafts_of(&state, &project_id))
}

pub(crate) fn drafts_of(state: &AppState, project_id: &str) -> Vec<Draft> {
    state
        .drafts
        .0
        .lock()
        .map(|d| d.get(project_id).cloned().unwrap_or_default())
        .unwrap_or_default()
}

/// A draft no longer offered: the engineer added it to the document, or
/// discarded it.
#[tauri::command(async)]
pub fn intent_draft_discard(
    state: State<'_, AppState>,
    project_id: String,
    id: String,
) -> Result<(), String> {
    crate::commands::not_another_project(&state, &project_id)?;
    if let Ok(mut d) = state.drafts.0.lock() {
        if let Some(list) = d.get_mut(&project_id) {
            list.retain(|x| x.id != id);
        }
    }
    Ok(())
}

// ------------------------------------------------------------ the tool

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IntentArgs {
    op: String,
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    ids: Option<Vec<String>>,
    #[serde(default)]
    assertion: Option<Value>,
    #[serde(default)]
    investigation_id: Option<String>,
}

/// The assertions as the document was last saved, and when.
fn saved(state: &AppState, project_id: &str) -> Result<(corelens_intent::Document, i64), String> {
    let conn = state.db.lock().map_err(db_err)?;
    let package = crate::db::load_project(&conn, project_id)
        .map_err(db_err)?
        .ok_or("The project open in Corelens could not be read.")?;
    let doc = match package.document.get("assertions") {
        None | Some(Value::Null) => corelens_intent::Document::default(),
        Some(v) => corelens_intent::Document::from_value(v)?,
    };
    Ok((doc, package.meta.updated_at))
}

/// Every kind and its fields, for an assistant writing a draft.
const KIND_GUIDE: &str = "vlan_defined_where_carried, trunk_ends_agree, native_vlan_agrees, no_half_duplex, link_ends_agree: devices? (names; every device when left out). \
fact: table, devices?, where? [{column, op: eq|ne|contains|present|absent, value?}], count {op: eq|ne|lt|le|gt|ge, n}. \
reachable, isolated: from, to, vrf?, protocol? (tcp, udp, icmp or a number), port?. only_through: the same and via {device: name} or {zone: name}. \
An end is {device: name}, {address: ip}, {prefix: cidr} or {vlan: number}. name?: the engineer's own words for it.";

const UNSAVED: &str = "These are the assertions as the project was last saved; the engineer's window may hold changes not saved yet.";

/// The newest judgeable run of the project, or the one named.
fn chosen_run(state: &AppState, project_id: &str, named: Option<&str>) -> Result<String, String> {
    let conn = state.db.lock().map_err(db_err)?;
    let runs = cdb::list_runs(&conn, project_id).map_err(db_err)?;
    match named.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => runs.iter().find(|r| r.id == id).map(|r| r.id.clone()).ok_or_else(|| format!("intents: {id} is not a collection run of the open project; history list_runs lists them.")),
        None => runs.iter().find(|r| judgeable(r)).map(|r| r.id.clone()).ok_or_else(|| "The open project has no collection run to judge. The engineer collects first (Discover → Collect).".into()),
    }
}

/// Every device name an assertion gives.
fn names_in(check: &Check) -> Vec<String> {
    let mut out: Vec<String> = check.devices().to_vec();
    let end = |e: &Endpoint, out: &mut Vec<String>| {
        if let Endpoint::Device(d) = e {
            out.push(d.clone());
        }
    };
    match check {
        Check::Reachable { from, to, .. } | Check::Isolated { from, to, .. } => {
            end(from, &mut out);
            end(to, &mut out);
        }
        Check::OnlyThrough { from, to, via, .. } => {
            end(from, &mut out);
            end(to, &mut out);
            if let Via::Device(d) = via {
                out.push(d.clone());
            }
        }
        _ => {}
    }
    out
}

/// The `intents` tool: `list` and `evaluate` the saved assertions, or
/// `draft` one for the engineer to add.
pub(crate) fn intents_tool(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
) -> Result<String, String> {
    let a: IntentArgs = crate::mcp::tools::args("intents", arguments)?;
    let state = host.state;
    match a.op.as_str() {
        "list" => {
            if a.run.is_some()
                || a.ids.is_some()
                || a.assertion.is_some()
                || a.investigation_id.is_some()
            {
                return Err("intents: list takes nothing else.".into());
            }
            let (doc, at) = saved(state, project_id)?;
            let out = json!({ "savedAt": at, "saved": crate::mcp::audit_time(at), "note": UNSAVED, "assertions": doc.assertions, "kinds": KIND_GUIDE });
            Ok(ledger::gated(out, &crate::mcp::vault_secrets(state)).to_string())
        }
        "evaluate" => {
            if a.assertion.is_some() || a.investigation_id.is_some() {
                return Err("intents: evaluate takes run and ids; assertion is draft's.".into());
            }
            let (doc, at) = saved(state, project_id)?;
            let mut chosen = doc.assertions;
            if let Some(ids) = &a.ids {
                if let Some(missing) = ids.iter().find(|id| !chosen.iter().any(|x| &x.id == *id)) {
                    return Err(format!(
                        "intents: no saved assertion has the id {missing}. Its ids: {}.",
                        chosen
                            .iter()
                            .map(|x| x.id.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                chosen.retain(|x| ids.contains(&x.id));
            }
            if chosen.is_empty() {
                return Ok(json!({ "savedAt": at, "saved": crate::mcp::audit_time(at), "note": UNSAVED, "results": [], "says": "The project holds no assertions as last saved." }).to_string());
            }
            let run = chosen_run(state, project_id, a.run.as_deref())?;
            let judged = judge(state, host.app.as_ref(), project_id, &run, &chosen, None)?;
            fitted(
                json!({ "savedAt": at, "saved": crate::mcp::audit_time(at), "note": UNSAVED, "run": judged.run, "source": judged.source, "times": judged.times, "results": judged.results }),
                ANSWER_CHARS,
            )
        }
        "draft" => draft(host, project_id, a),
        other => Err(format!(
            "intents: op is list, evaluate or draft, not \"{other}\"."
        )),
    }
}

/// The most an assistant's answer holds, under the tool result's own cap
/// so the answer stays whole JSON.
const ANSWER_CHARS: usize = corelens_mcp::tools::MAX_RESULT_CHARS * 5 / 6;

/// The lists of a verdict that can run to thousands of entries.
const LONG_LISTS: &[&str] = &["failures", "evidence", "gaps", "notJudged"];

/// `out` as JSON of at most `budget` characters. Every verdict is kept;
/// where the answer is too long, each long list of a verdict, and each
/// failure's cites, keep their first entries and give their total beside
/// them (`failuresTotal`, `citesTotal`...), and `more` says how to see the
/// rest. Only if the verdicts alone are too long are the last of them left
/// out, counted and named.
fn fitted(mut out: Value, budget: usize) -> Result<String, String> {
    let mut text = out.to_string();
    if text.len() <= budget {
        return Ok(text);
    }
    let mut cut = false;
    while text.len() > budget {
        let share = budget as f64 / text.len() as f64;
        let mut shrunk = false;
        if let Some(results) = out.get_mut("results").and_then(Value::as_array_mut) {
            for r in results.iter_mut() {
                shrunk |= trim_lists(r, share);
            }
        }
        if let Some(r) = out.get_mut("result") {
            shrunk |= trim_lists(r, share);
        }
        if !shrunk {
            let Some(results) = out.get_mut("results").and_then(Value::as_array_mut) else {
                break;
            };
            if results.len() <= 1 {
                break;
            }
            let left: Vec<String> = results
                .drain(results.len() / 2..)
                .filter_map(|r| r.get("id").and_then(Value::as_str).map(String::from))
                .collect();
            let mut all = out
                .get("notShown")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            all.splice(0..0, left.into_iter().map(Value::String));
            out["notShown"] = Value::Array(all);
        }
        cut = true;
        text = out.to_string();
    }
    if cut {
        out["more"] = json!("This answer was too long to give whole. Where a list has a total beside it (failuresTotal, citesTotal, evidenceTotal, gapsTotal, notJudgedTotal), only its first entries are shown; notShown lists assertions not shown at all. Evaluate fewer at a time with ids, or narrow an assertion to devices, to see the rest.");
        text = out.to_string();
    }
    Ok(text)
}

/// Shortens `r`'s long lists, and its failures' cites, to `share` of their
/// length, keeping at least one entry of each; whether any got shorter.
fn trim_lists(r: &mut Value, share: f64) -> bool {
    let mut shrunk = false;
    let Some(o) = r.as_object_mut() else {
        return false;
    };
    if let Some(failures) = o.get_mut("failures").and_then(Value::as_array_mut) {
        for f in failures.iter_mut() {
            if let Some(fo) = f.as_object_mut() {
                shrunk |= trim_one(fo, "cites", share);
            }
        }
    }
    for list in LONG_LISTS {
        shrunk |= trim_one(o, list, share);
    }
    shrunk
}

fn trim_one(o: &mut serde_json::Map<String, Value>, key: &str, share: f64) -> bool {
    let Some(list) = o.get_mut(key).and_then(Value::as_array_mut) else {
        return false;
    };
    let len = list.len();
    let keep = (((len as f64) * share * 0.9) as usize).max(1);
    if keep >= len {
        return false;
    }
    list.truncate(keep);
    let total = format!("{key}Total");
    if o.get(&total).is_none() {
        o.insert(total, json!(len));
    }
    true
}

fn draft(host: &Host<'_>, project_id: &str, a: IntentArgs) -> Result<String, String> {
    let state = host.state;
    // Offering something for the document is not a read.
    crate::licence::permit(state, crate::licence::Action::AiTool)?;
    if a.ids.is_some() || a.run.is_some() {
        return Err("intents: draft takes assertion and investigation_id; it is judged over the newest run.".into());
    }
    // An assistant over the bridge drafts only inside an investigation the
    // engineer approved. The in-app chat needs none: a draft is an offer the
    // engineer alone can add, and it touches no device. Where the chat
    // names an open one, the draft is counted as use of it.
    let args = json!({ "investigation_id": a.investigation_id });
    let ticket = match host.source {
        crate::mcp::Source::Mcp { .. } => Some(crate::mcp::investigations::admit(host, project_id, &args, &[]).map_err(|e| format!("An assistant drafts an assertion only inside an investigation the engineer approved. {e}"))?),
        crate::mcp::Source::Chat { .. } if a.investigation_id.is_some() => {
            crate::mcp::investigations::admit(host, project_id, &args, &[]).ok()
        }
        _ => None,
    };
    let mut raw = a
        .assertion
        .ok_or("intents: draft needs assertion: the typed assertion, with its kind.")?;
    let kind = raw
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !corelens_intent::KINDS.contains(&kind.as_str()) {
        return Err(format!("intents: the kind \"{kind}\" is not one Corelens judges. The kinds and their fields: {KIND_GUIDE}"));
    }
    let id = format!("draft-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    match raw.as_object_mut() {
        Some(o) => {
            o.insert("id".into(), Value::String(id.clone()));
        }
        None => return Err("intents: assertion is an object.".into()),
    }
    let assertion = Assertion::from_value(&raw).map_err(|e| format!("intents: the assertion does not read as a {kind} ({e}). The kinds and their fields: {KIND_GUIDE}"))?;
    let run_id = chosen_run(state, project_id, None)?;
    let catalogs = catalogs_for(host.app.as_ref());
    let run = {
        let conn = state.db.lock().map_err(db_err)?;
        let summary = run_of(&conn, project_id, &run_id)?;
        run_input(&conn, &summary, &catalogs)?
    };
    let over = Over::new(&run);
    for name in names_in(&assertion.check) {
        if over.device(&name).is_none() {
            let candidates = crate::timetravel::likest_names(&name, over.names.iter().cloned());
            return Err(format!("intents: run {} has no device called {name}; nothing was drafted. Devices it could mean: {}.", run.id, candidates.join(", ")));
        }
    }
    let evaluated = over.judge(&assertion);
    let secrets = crate::mcp::vault_secrets(state);
    let shown = safe(&evaluated, &secrets);
    let typed = ledger::gated(
        serde_json::to_value(&assertion).map_err(|e| e.to_string())?,
        &secrets,
    );
    let d = Draft {
        id: id.clone(),
        project_id: project_id.to_string(),
        assertion: typed.clone(),
        evaluated: shown.clone(),
        run: run.id.clone(),
        drafted_by: host.source.describe(),
        at_ms: crate::db::now_ms(),
    };
    if let Ok(mut all) = state.drafts.0.lock() {
        let list = all.entry(project_id.to_string()).or_default();
        list.push(d);
        let over_by = list.len().saturating_sub(MAX_DRAFTS);
        list.drain(..over_by);
    }
    drop(ticket);
    if let Some(app) = &host.app {
        use tauri::Emitter;
        let _ = app.emit(DRAFTS_EVENT, json!({ "projectId": project_id, "id": id }));
    }
    fitted(
        json!({
            "draft": id,
            "says": "Drafted and shown to the engineer in Corelens, who adds it to the project or discards it. It is not in the project's assertions until they add it and save; nothing was written.",
            "assertion": typed,
            "run": run.id,
            "times": times_of(if run.source == corelens_intent::RunSource::Import { "import" } else { "live" }),
            "result": shown,
        }),
        ANSWER_CHARS,
    )
}

#[cfg(test)]
mod tests;
