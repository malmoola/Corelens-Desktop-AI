//! Discovery started by the AI: a proposal the engineer approves, every run.
//!
//! The AI names the engine (the catalog collection, the crawl or the ping
//! sweep), where to start, how far to follow, which saved login to use and
//! why. Nothing starts until the engineer approves it in a dialog; the page
//! then starts the run exactly as Discover would, with the session engine
//! chosen in Settings, and hands the run back. Every engine here only
//! reads: a collection and a crawl send only commands the read-only
//! allowlist passes, and a sweep pings and asks names, never scans ports.
//!
//! The AI never sees a secret. A saved login is named by its label, and the
//! labels and kinds are all it is told when it names one that is not there.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::oneshot;

use super::{Host, Raw};

/// The event the page hears the waiting proposals on.
pub const EVENT: &str = "corelens://discovery-proposals";
/// The app setting that lets the AI propose discovery ("1"); off unless the
/// engineer ticks it in Settings > AI.
pub const AI_TOOLS_KEY: &str = "aiDiscoveryTools";

/// How long a proposal waits for the engineer.
const WAIT_MINUTES: u64 = 15;
const MAX_TARGETS: usize = 64;

/// What the AI asks to run.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub id: String,
    pub project_id: String,
    /// `collect`, `crawl` or `sweep`.
    pub engine: String,
    /// Addresses or ranges; a sweep's are subnets.
    pub targets: Vec<String>,
    pub credential_id: Option<String>,
    pub credential_label: Option<String>,
    pub max_hops: u32,
    pub max_devices: usize,
    /// The subnets a follow stays inside; empty, only the hop and device
    /// limits hold it.
    pub within: Vec<String>,
    pub why: String,
    /// The provider and model, or the assistant, that asked.
    pub asked_by: String,
    pub created_ms: i64,
}

/// What came of a proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub approved: bool,
    /// The collection run's id, where the engine gives one.
    pub run: Option<String>,
    /// Why it could not start, where it was approved and did not.
    pub problem: Option<String>,
    pub note: String,
}

type Sink = Arc<dyn Fn(&[Proposal]) + Send + Sync>;

/// The proposals waiting for the engineer.
#[derive(Default)]
pub struct Waits {
    waiting: Mutex<Vec<(Proposal, Option<oneshot::Sender<Outcome>>)>>,
    sink: Mutex<Option<Sink>>,
}

impl Waits {
    /// Tells `sink` the waiting list whenever it changes.
    pub fn report_to(&self, sink: impl Fn(&[Proposal]) + Send + Sync + 'static) {
        if let Ok(mut s) = self.sink.lock() {
            *s = Some(Arc::new(sink));
        }
    }

    pub fn list(&self) -> Vec<Proposal> {
        self.waiting
            .lock()
            .map(|w| w.iter().map(|(p, _)| p.clone()).collect())
            .unwrap_or_default()
    }

    fn changed(&self) {
        let list = self.list();
        let sink = self.sink.lock().ok().and_then(|s| s.clone());
        if let Some(sink) = sink {
            sink(&list);
        }
    }

    fn add(&self, p: Proposal) -> oneshot::Receiver<Outcome> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut w) = self.waiting.lock() {
            w.push((p, Some(tx)));
        }
        self.changed();
        rx
    }

    fn withdraw(&self, id: &str) {
        let had = self
            .waiting
            .lock()
            .map(|mut w| {
                let before = w.len();
                w.retain(|(p, _)| p.id != id);
                before != w.len()
            })
            .unwrap_or(false);
        if had {
            self.changed();
        }
    }

    /// The engineer's decision, and what came of starting the run.
    pub fn decide(&self, id: &str, outcome: Outcome) -> Result<(), String> {
        let tx = {
            let mut w = self.waiting.lock().map_err(|_| "busy")?;
            let at = w
                .iter()
                .position(|(p, _)| p.id == id)
                .ok_or("That discovery is no longer waiting for a decision.")?;
            w.remove(at).1
        };
        self.changed();
        tx.ok_or("That discovery is no longer waiting for a decision.")?
            .send(outcome)
            .map_err(|_| "That discovery is no longer waiting for a decision.".to_string())
    }
}

/// Takes a waiting proposal away if the call that made it is dropped (the
/// chat stopped): nothing is left for the engineer to approve for nobody.
struct Withdraw<'a> {
    waits: &'a Waits,
    id: String,
}

impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        self.waits.withdraw(&self.id);
    }
}

/// Why the AI may not propose discovery now, if it may not.
pub fn refused(conn: &rusqlite::Connection) -> Option<String> {
    let on = crate::db::all_settings(conn)
        .unwrap_or_default()
        .get(AI_TOOLS_KEY)
        .map(String::as_str)
        == Some("1");
    (!on).then(|| {
        "Discovery is not open to the AI. The engineer can allow it in Settings > AI > \"Let the AI run discovery\" (each run is still approved by them); until then, tell them to start it from Discover themselves.".to_string()
    })
}

fn raw(result: Result<String, String>) -> Raw {
    Raw {
        result,
        device: String::new(),
        address: String::new(),
        command: String::new(),
    }
}

/// A target as the engines take it: an address, a name, or a range.
fn target_ok(t: &str, sweep: bool) -> Result<(), String> {
    let t = t.trim();
    if t.is_empty()
        || t.len() > 255
        || t.chars()
            .any(|c| c.is_whitespace() || c == ';' || c == '|' || c == '`')
    {
        return Err(format!("{t:?} is not an address, a name or a range."));
    }
    if let Some((net, len)) = t.split_once('/') {
        let len: u8 = len.parse().map_err(|_| format!("{t} is not a range."))?;
        net.parse::<std::net::Ipv4Addr>()
            .map_err(|_| format!("{t} is not an IPv4 range."))?;
        // A sweep pings every address; a collection logs into a range only
        // where its login port answers.
        let widest = if sweep { 16 } else { 20 };
        if len < widest {
            return Err(format!("{t} is wider than /{widest}, the widest a {} takes. Split it, or ask the engineer which part.", if sweep { "sweep" } else { "collection" }));
        }
    } else if sweep {
        return Err(format!(
            "A sweep takes subnets such as 192.0.2.0/24, not {t}."
        ));
    }
    Ok(())
}

/// `propose_discovery`: ask the engineer to approve one discovery run, wait
/// for the answer, and say what came of it.
pub async fn propose(host: &Host<'_>, project: &str, arguments: &Value) -> Raw {
    let state = host.state;
    let (logins, denied) = match state.db.lock() {
        Ok(conn) => (
            crate::db::list_credentials(&conn, project).unwrap_or_default(),
            refused(&conn),
        ),
        Err(_) => return raw(Err("The local database is busy; ask again.".into())),
    };
    if let Some(no) = denied {
        return raw(Err(no));
    }
    let Some(waits) = host.changes.map(|h| &h.discoveries) else {
        return raw(Err(
            "Discovery can only be approved in the Corelens window, and it is not open.".into(),
        ));
    };
    let Some(args) = arguments.as_object() else {
        return raw(Err("propose_discovery takes an object: engine, targets, credential, max_hops, max_devices, why.".into()));
    };
    let engine = args
        .get("engine")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !["collect", "crawl", "sweep"].contains(&engine.as_str()) {
        return raw(Err("engine is collect (the catalog collection: reads each device's tables, the usual choice), crawl (follows CDP/LLDP neighbours from one seed) or sweep (pings subnets and names what answers).".into()));
    }
    let sweep = engine == "sweep";
    let targets: Vec<String> = match args.get("targets") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .split([',', '\n'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    };
    if targets.is_empty() {
        return raw(Err("targets is missing: ask the engineer where to start (switch addresses, or subnets for a sweep) rather than guessing.".into()));
    }
    if targets.len() > MAX_TARGETS {
        return raw(Err(format!("At most {MAX_TARGETS} targets in one run.")));
    }
    for t in &targets {
        if let Err(e) = target_ok(t, sweep) {
            return raw(Err(e));
        }
    }
    if engine == "crawl" && targets.len() > 1 {
        return raw(Err("A crawl starts from one seed and follows its neighbours. Give one target, or use collect for a list.".into()));
    }
    let why = args
        .get("why")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if why.is_empty() {
        return raw(Err("why is missing: say in a sentence what the run is for, as the engineer will read it before approving.".into()));
    }
    let ssh: Vec<&(String, String, String, String, String, bool)> =
        logins.iter().filter(|c| c.2 == "ssh").collect();
    let labels = || {
        ssh.iter()
            .map(|c| format!("\"{}\"", c.1))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (credential_id, credential_label) = if sweep {
        (None, None)
    } else {
        let asked = args
            .get("credential")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if asked.is_empty() {
            return raw(Err(if ssh.is_empty() {
                "This project has no saved SSH login. Ask the engineer to save one in Settings > Credentials; never ask them to type a password into the chat.".to_string()
            } else {
                format!("credential is missing: ask the engineer which saved login to use. Saved SSH logins: {}.", labels())
            }));
        }
        match ssh
            .iter()
            .find(|c| c.0 == asked || c.1.eq_ignore_ascii_case(asked))
        {
            Some(c) => (Some(c.0.clone()), Some(c.1.clone())),
            None => {
                return raw(Err(format!(
                    "No saved SSH login is called {asked:?}. Saved SSH logins: {}.",
                    if ssh.is_empty() {
                        "none".to_string()
                    } else {
                        labels()
                    }
                )))
            }
        }
    };
    let within: Vec<String> = args
        .get("within")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    for w in &within {
        let ok = w.split_once('/').is_some_and(|(net, len)| {
            net.parse::<std::net::Ipv4Addr>().is_ok()
                && len.parse::<u8>().is_ok_and(|l| (8..=32).contains(&l))
        });
        if !ok {
            return raw(Err(format!(
                "within takes subnets such as 192.0.2.0/24; {w:?} is not one."
            )));
        }
    }
    let max_hops = args
        .get("max_hops")
        .and_then(Value::as_u64)
        .unwrap_or(if engine == "crawl" { 2 } else { 0 })
        .min(6) as u32;
    let max_devices = args
        .get("max_devices")
        .and_then(Value::as_u64)
        .unwrap_or(50)
        .clamp(1, 500) as usize;
    let asked_by = match &host.source {
        super::Source::Chat { provider, model } => format!("{provider} {model}").trim().to_string(),
        super::Source::Mcp { client } => client.clone().unwrap_or_default(),
        _ => String::new(),
    };
    let id = format!("disc-{}", crate::db::now_ms());
    let proposal = Proposal {
        id: id.clone(),
        project_id: project.to_string(),
        engine: engine.clone(),
        targets: targets.clone(),
        credential_id,
        credential_label: credential_label.clone(),
        max_hops,
        max_devices,
        within,
        why,
        asked_by,
        created_ms: crate::db::now_ms(),
    };
    let rx = waits.add(proposal);
    let _guard = Withdraw {
        waits,
        id: id.clone(),
    };
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(WAIT_MINUTES * 60), rx).await;
    let what = format!(
        "{engine} of {}{}",
        targets.join(", "),
        credential_label
            .map(|l| format!(" with the saved login \"{l}\""))
            .unwrap_or_default()
    );
    raw(match outcome {
        Err(_) => Err(format!("The engineer did not answer within {WAIT_MINUTES} minutes; the {what} was not started.")),
        Ok(Err(_)) => Err(format!("The proposal was withdrawn; the {what} was not started.")),
        Ok(Ok(o)) if !o.approved => Err(format!(
            "The engineer declined the {what}.{}",
            if o.note.trim().is_empty() { String::new() } else { format!(" Their note: {}", o.note.trim()) }
        )),
        Ok(Ok(o)) => match o.problem {
            Some(p) => Err(format!("The engineer approved the {what}, but it could not start: {p}")),
            None => Ok(format!(
                "Approved; the {what} started{}. Follow it with get_discovery_status{}; tell the engineer what it reached and what failed when it ends.",
                o.run.as_deref().map(|r| format!(" as run {r}")).unwrap_or_default(),
                o.run.as_deref().map(|r| format!(" (run {r})")).unwrap_or_default(),
            )),
        },
    })
}

/// `get_discovery_status`: what is running now, and how the newest (or the
/// named) collection run went, device by device.
pub fn status(host: &Host<'_>, project: &str, arguments: &Value) -> Raw {
    let state = host.state;
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return raw(Err("The local database is busy; ask again.".into())),
    };
    if let Some(no) = refused(&conn) {
        return raw(Err(no));
    }
    let mut out = String::new();
    let running: Vec<String> = state
        .jobs
        .list()
        .into_iter()
        .filter(|j| {
            matches!(
                j.kind,
                crate::jobs::Kind::Collect
                    | crate::jobs::Kind::Crawl
                    | crate::jobs::Kind::Sweep
                    | crate::jobs::Kind::SweepIdentify
            )
        })
        .map(|j| {
            format!(
                "{:?} {:?}: {} ({}{})",
                j.kind,
                j.state,
                j.phase,
                j.done,
                j.total.map(|t| format!(" of {t}")).unwrap_or_default()
            )
            .to_ascii_lowercase()
        })
        .collect();
    out.push_str(&if running.is_empty() {
        "Nothing is running now.\n".to_string()
    } else {
        format!("Running now: {}.\n", running.join("; "))
    });

    let wanted = arguments
        .get("run")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let runs = crate::collection_db::list_runs(&conn, project).unwrap_or_default();
    let run = match wanted {
        Some(id) => runs.iter().find(|r| r.id == id),
        None => runs.iter().find(|r| !r.plan_only),
    };
    match run {
        None if wanted.is_some() => {
            return raw(Err(format!(
                "This project has no collection run {}.",
                wanted.unwrap_or_default()
            )))
        }
        None => out.push_str("This project has no collection run yet.\n"),
        Some(r) => {
            out.push_str(&format!(
                "Collection run {} from {}: {}; seed {}.\n",
                r.id,
                crate::mcp::audit::when(r.started_ms),
                r.status,
                r.seed.lines().take(5).collect::<Vec<_>>().join(", ")
            ));
            let devices = crate::collection_db::list_devices(&conn, &r.id).unwrap_or_default();
            let (failed, reached): (Vec<_>, Vec<_>) =
                devices.iter().partition(|d| d.failure.is_some());
            out.push_str(&format!("Reached {} devices", reached.len()));
            if !reached.is_empty() {
                out.push_str(": ");
                out.push_str(
                    &reached
                        .iter()
                        .take(60)
                        .map(|d| {
                            format!(
                                "{} ({}{})",
                                d.host,
                                d.os.as_deref().unwrap_or("os not known"),
                                d.role
                                    .as_deref()
                                    .map(|r| format!(", {r}"))
                                    .unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            }
            out.push_str(".\n");
            if !failed.is_empty() {
                out.push_str(&format!("Failed on {}:\n", failed.len()));
                for d in failed.iter().take(60) {
                    out.push_str(&format!(
                        "- {}: {}\n",
                        d.host,
                        d.failure.as_deref().unwrap_or("")
                    ));
                }
            }
            if let Ok(left) = crate::collection_db::left_out(&conn, &r.id) {
                if let Some(limit) = left.device_limit {
                    out.push_str(&format!(
                        "The device limit ({limit}) ended it with addresses still waiting.\n"
                    ));
                }
                let mut why: HashMap<&str, usize> = HashMap::new();
                for n in &left.not_followed {
                    *why.entry(n.reason.as_str()).or_default() += 1;
                }
                if !why.is_empty() {
                    let mut v: Vec<_> = why.into_iter().collect();
                    v.sort();
                    out.push_str(&format!(
                        "Not followed: {}.\n",
                        v.iter()
                            .map(|(r, n)| format!("{n} ({r})"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
        }
    }
    if let Some(s) = crate::sweep_store::list(&conn, project)
        .ok()
        .and_then(|l| l.into_iter().next())
    {
        out.push_str(&format!(
            "Newest sweep {} of {}: {} of {} addresses answered{}.\n",
            s.id,
            s.subnets.join(", "),
            s.alive,
            s.scanned,
            if s.complete {
                ""
            } else {
                " (stopped before the end)"
            }
        ));
    }
    raw(Ok(out))
}

/// The waiting proposals, for a window that opens after one was made.
#[tauri::command]
pub fn discovery_proposals(hub: tauri::State<'_, super::changes::ChangeHub>) -> Vec<Proposal> {
    hub.discoveries.list()
}

/// The engineer's answer to a proposal, after the page tried to start it
/// when it was approved: the run it started, or why it could not.
#[tauri::command]
pub fn discovery_decide(
    hub: tauri::State<'_, super::changes::ChangeHub>,
    id: String,
    approve: bool,
    run_id: Option<String>,
    problem: Option<String>,
    note: Option<String>,
) -> Result<(), String> {
    let clip = |s: Option<String>, most: usize| {
        s.map(|s| s.chars().take(most).collect::<String>())
            .filter(|s| !s.trim().is_empty())
    };
    hub.discoveries.decide(
        &id,
        Outcome {
            approved: approve,
            run: clip(run_id, 200),
            problem: clip(problem, 2_000),
            note: clip(note, 2_000).unwrap_or_default(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::{execute, Activity, Source};
    use serde_json::json;

    fn allow(state: &crate::commands::AppState, key: &str) {
        crate::db::set_setting(&state.db.lock().unwrap(), key, Some("1")).unwrap();
    }

    #[test]
    fn the_new_tools_are_refused_until_the_engineer_allows_them() {
        let state = super::super::roundtrip::app_state();
        let emit = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let chat = Host {
            state: &state,
            templates: None,
            ssh_port: 22,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source: Source::Chat {
                provider: "ollama".into(),
                model: "m".into(),
            },
            app: None,
        };
        let call =
            |tool: &str, args: Value| tauri::async_runtime::block_on(execute(&chat, tool, args));
        let ask = json!({ "engine": "collect", "targets": ["192.0.2.10"], "credential": "reader", "why": "test" });
        for (tool, args) in [
            ("list_connected_devices", json!({})),
            ("export_connected_devices", json!({})),
            ("propose_discovery", ask.clone()),
            ("get_discovery_status", json!({})),
        ] {
            let out = call(tool, args);
            assert!(
                out.is_error && out.text.contains("Settings > AI"),
                "{tool}: {}",
                out.text
            );
        }
        allow(&state, crate::connected::AI_TOOLS_KEY);
        let out = call("list_connected_devices", json!({}));
        assert!(
            !out.text.contains("Settings > AI") && out.text.contains("no finished collection run"),
            "{}",
            out.text
        );
        // The other tick still holds discovery back.
        assert!(call("get_discovery_status", json!({}))
            .text
            .contains("Settings > AI"));
        allow(&state, AI_TOOLS_KEY);
        let out = call("get_discovery_status", json!({}));
        assert!(
            !out.is_error && out.text.contains("Nothing is running now"),
            "{}",
            out.text
        );
        // Without the window nothing can approve it, so nothing waits.
        let out = call("propose_discovery", ask);
        assert!(
            out.is_error && out.text.contains("Corelens window"),
            "{}",
            out.text
        );
    }

    #[test]
    fn a_proposal_waits_for_the_engineer_and_names_no_secret() {
        let state = super::super::roundtrip::app_state();
        allow(&state, AI_TOOLS_KEY);
        let hub = crate::mcp::changes::ChangeHub::default();
        let emit = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let chat = Host {
            state: &state,
            templates: None,
            ssh_port: 22,
            emit: &emit,
            changes: Some(&hub),
            emit_change: &emit_change,
            source: Source::Chat {
                provider: "ollama".into(),
                model: "m".into(),
            },
            app: None,
        };
        // An unknown login is refused with the saved labels, and nothing waits.
        let out = tauri::async_runtime::block_on(execute(
            &chat,
            "propose_discovery",
            json!({ "engine": "collect", "targets": ["192.0.2.10"], "credential": "nobody", "why": "test" }),
        ));
        assert!(
            out.is_error && out.text.contains("\"reader\""),
            "{}",
            out.text
        );
        assert!(hub.discoveries.list().is_empty());

        let (out, seen) = tauri::async_runtime::block_on(async {
            let asked = execute(
                &chat,
                "propose_discovery",
                json!({ "engine": "collect", "targets": ["192.0.2.10"], "credential": "reader", "max_hops": 1, "why": "List what is plugged into the test switch." }),
            );
            let answer = async {
                loop {
                    if let Some(p) = hub.discoveries.list().into_iter().next() {
                        hub.discoveries
                            .decide(
                                &p.id,
                                Outcome {
                                    approved: true,
                                    run: Some("col-ai-1".into()),
                                    problem: None,
                                    note: String::new(),
                                },
                            )
                            .unwrap();
                        return p;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            };
            tokio::join!(asked, answer)
        });
        assert!(
            !out.is_error && out.text.contains("col-ai-1"),
            "{}",
            out.text
        );
        assert_eq!(
            (
                seen.engine.as_str(),
                seen.max_hops,
                seen.credential_label.as_deref()
            ),
            ("collect", 1, Some("reader"))
        );
        assert!(hub.discoveries.list().is_empty());

        // Declined: the call says so, with the engineer's note.
        let (out, _) = tauri::async_runtime::block_on(async {
            let asked = execute(
                &chat,
                "propose_discovery",
                json!({ "engine": "sweep", "targets": ["192.0.2.0/24"], "why": "Find what answers." }),
            );
            let answer = async {
                loop {
                    if let Some(p) = hub.discoveries.list().into_iter().next() {
                        hub.discoveries
                            .decide(
                                &p.id,
                                Outcome {
                                    approved: false,
                                    run: None,
                                    problem: None,
                                    note: "not now".into(),
                                },
                            )
                            .unwrap();
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            };
            tokio::join!(asked, answer)
        });
        assert!(
            out.is_error && out.text.contains("declined") && out.text.contains("not now"),
            "{}",
            out.text
        );
    }

    #[test]
    fn targets_are_addresses_names_or_narrow_enough_ranges() {
        assert!(target_ok("192.0.2.10", false).is_ok());
        assert!(target_ok("sw-test-1.example.net", false).is_ok());
        assert!(target_ok("192.0.2.0/24", false).is_ok());
        assert!(target_ok("10.0.0.0/16", false).is_err());
        assert!(target_ok("10.0.0.0/16", true).is_ok());
        assert!(target_ok("10.0.0.0/8", true).is_err());
        assert!(target_ok("192.0.2.10", true).is_err());
        assert!(target_ok("192.0.2.10; reload", false).is_err());
        assert!(target_ok("", false).is_err());
    }

    #[test]
    fn a_decision_reaches_the_waiting_call_once_and_the_list_empties() {
        let w = Waits::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        w.report_to(move |l| h.lock().unwrap().push(l.len()));
        let p = Proposal {
            id: "disc-1".into(),
            project_id: "p1".into(),
            engine: "collect".into(),
            targets: vec!["192.0.2.10".into()],
            credential_id: Some("cred-1".into()),
            credential_label: Some("Read-only".into()),
            max_hops: 0,
            max_devices: 50,
            within: Vec::new(),
            why: "List what is plugged into the test switch.".into(),
            asked_by: "test".into(),
            created_ms: 0,
        };
        let mut rx = w.add(p);
        assert_eq!(w.list().len(), 1);
        w.decide(
            "disc-1",
            Outcome {
                approved: true,
                run: Some("col-9".into()),
                problem: None,
                note: String::new(),
            },
        )
        .unwrap();
        assert_eq!(rx.try_recv().unwrap().run.as_deref(), Some("col-9"));
        assert!(w.list().is_empty());
        assert!(w
            .decide(
                "disc-1",
                Outcome {
                    approved: false,
                    run: None,
                    problem: None,
                    note: String::new()
                }
            )
            .is_err());
        assert_eq!(*heard.lock().unwrap(), vec![1, 0]);
    }

    #[test]
    fn a_withdrawn_proposal_leaves_the_list() {
        let w = Waits::default();
        let _rx = w.add(Proposal {
            id: "disc-2".into(),
            project_id: "p1".into(),
            engine: "sweep".into(),
            targets: vec!["192.0.2.0/24".into()],
            credential_id: None,
            credential_label: None,
            max_hops: 0,
            max_devices: 50,
            within: Vec::new(),
            why: "Find what answers.".into(),
            asked_by: String::new(),
            created_ms: 0,
        });
        drop(Withdraw {
            waits: &w,
            id: "disc-2".into(),
        });
        assert!(w.list().is_empty());
    }
}
