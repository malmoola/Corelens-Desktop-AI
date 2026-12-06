//! Project-scoped probe scheduler.
//!
//! Exactly one session may be active at a time. Starting a session spawns one
//! task per enabled probe; stopping cancels the token, which every task awaits
//! alongside its own sleep, so cancellation is immediate rather than
//! "at the end of the current interval".

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, Mutex, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::http::{probe_http, probe_https};
use crate::icmp::probe_icmp;
use crate::net::{probe_dns, probe_tcp};
use crate::state::ProbeState;
use crate::types::{HealthStatus, ProbeConfig, ProbeKind, ProbeResult, StatusTransition};

pub const DEFAULT_MAX_CONCURRENCY: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Error,
}

/// Everything the frontend needs for one probe, in one payload.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProbeSnapshot {
    pub probe_id: String,
    pub object_kind: crate::types::ObjectKind,
    pub object_id: String,
    pub name: String,
    pub kind: ProbeKind,
    pub target: String,
    pub status: HealthStatus,
    pub last_rtt_ms: Option<f64>,
    pub last_success_ms: Option<i64>,
    pub last_failure_ms: Option<i64>,
    pub last_summary: Option<String>,
    pub consecutive_failures: u32,
    pub failure_threshold: u32,
}

/// Emitted to the UI and to the project event log.
///
/// camelCase like every other event enum crossing this boundary. It was
/// snake_case, which made the tag `session_state` while the interface looked
/// for `sessionState`, so a session the engine ended on its own — a project
/// switch, an error — left the toolbar reading "Running" for a session that
/// no longer existed. `sample` and `transition` are the same in both, which is
/// why only the third one went missing.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EngineEvent {
    Sample {
        session_id: String,
        result: ProbeResult,
        status: HealthStatus,
    },
    Transition {
        session_id: String,
        transition: StatusTransition,
    },
    SessionState {
        session_id: String,
        project_id: String,
        state: SessionState,
    },
}

struct Session {
    id: String,
    project_id: String,
    token: CancellationToken,
    tasks: JoinSet<()>,
    /// One token per probe, so a single target can be stopped while the
    /// session runs — how a deleted check leaves a live session.
    per_probe: HashMap<String, CancellationToken>,
    /// Shared with every probe task; kept so tasks added mid-session queue
    /// behind the same concurrency cap as the ones that started it.
    semaphore: Arc<Semaphore>,
    /// Grows for the stagger, so late joiners spread out like the others.
    spawned: usize,
}

pub struct Engine {
    session: Mutex<Option<Session>>,
    /// Probe id -> live state, readable by the UI without touching the tasks.
    pub states: Arc<Mutex<HashMap<String, ProbeState>>>,
    pub configs: Arc<Mutex<HashMap<String, ProbeConfig>>>,
    events: mpsc::UnboundedSender<EngineEvent>,
    max_concurrency: usize,
}

impl Engine {
    pub fn new(max_concurrency: usize) -> (Arc<Self>, mpsc::UnboundedReceiver<EngineEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let engine = Arc::new(Self {
            session: Mutex::new(None),
            states: Arc::new(Mutex::new(HashMap::new())),
            configs: Arc::new(Mutex::new(HashMap::new())),
            events: tx,
            max_concurrency: max_concurrency.clamp(1, 500),
        });
        (engine, rx)
    }

    pub async fn active_project(&self) -> Option<String> {
        self.session
            .lock()
            .await
            .as_ref()
            .map(|s| s.project_id.clone())
    }

    pub async fn session_state(&self) -> SessionState {
        if self.session.lock().await.is_some() {
            SessionState::Running
        } else {
            SessionState::Stopped
        }
    }

    /// Start a session for one project. Any prior session is stopped first, so
    /// switching projects can never leave orphaned probes running.
    pub async fn start(
        self: &Arc<Self>,
        session_id: String,
        project_id: String,
        probes: Vec<ProbeConfig>,
    ) -> Result<usize, String> {
        self.stop().await;

        let _ = self.events.send(EngineEvent::SessionState {
            session_id: session_id.clone(),
            project_id: project_id.clone(),
            state: SessionState::Starting,
        });

        let enabled: Vec<ProbeConfig> = probes
            .into_iter()
            .filter(|p| p.enabled && p.project_id == project_id && p.kind != ProbeKind::Manual)
            .collect();

        {
            let mut cfgs = self.configs.lock().await;
            let mut states = self.states.lock().await;
            cfgs.clear();
            states.clear();
            for p in &enabled {
                cfgs.insert(p.id.clone(), p.clone());
                states.insert(p.id.clone(), ProbeState::default());
            }
        }

        let token = CancellationToken::new();
        let mut session = Session {
            id: session_id.clone(),
            project_id: project_id.clone(),
            token,
            tasks: JoinSet::new(),
            per_probe: HashMap::new(),
            semaphore: Arc::new(Semaphore::new(self.max_concurrency)),
            spawned: 0,
        };
        for cfg in enabled.iter().cloned() {
            self.spawn_probe(&mut session, cfg);
        }
        let count = enabled.len();
        *self.session.lock().await = Some(session);

        let _ = self.events.send(EngineEvent::SessionState {
            session_id,
            project_id,
            state: SessionState::Running,
        });
        Ok(count)
    }

    /// One probe's loop, identical whether it joined at start or mid-session.
    fn spawn_probe(self: &Arc<Self>, session: &mut Session, cfg: ProbeConfig) {
        let engine = Arc::clone(self);
        let probe_token = session.token.child_token();
        session
            .per_probe
            .insert(cfg.id.clone(), probe_token.clone());
        let semaphore = Arc::clone(&session.semaphore);
        let session_id = session.id.clone();
        // Deterministic stagger: 100 targets do not fire on the same tick,
        // and a late joiner spreads out the same way.
        let stagger = Duration::from_millis(((session.spawned as u64) * 137) % 3_000);
        session.spawned += 1;

        session.tasks.spawn(async move {
            tokio::select! {
                _ = probe_token.cancelled() => return,
                _ = tokio::time::sleep(stagger) => {}
            }
            let interval = Duration::from_secs(cfg.interval_seconds.max(1));
            loop {
                if probe_token.is_cancelled() {
                    return;
                }
                let permit = tokio::select! {
                    _ = probe_token.cancelled() => return,
                    p = semaphore.clone().acquire_owned() => match p {
                        Ok(p) => p,
                        Err(_) => return,
                    }
                };
                let result = tokio::select! {
                    _ = probe_token.cancelled() => { drop(permit); return; }
                    r = run_once(&cfg) => r,
                };
                drop(permit);

                engine.record(&session_id, &cfg, result).await;

                tokio::select! {
                    _ = probe_token.cancelled() => return,
                    _ = tokio::time::sleep(interval) => {}
                }
            }
        });
    }

    /// Bring a running session's targets in line with the document:
    /// a check added while validation runs starts probing within one
    /// interval, a removed one stops, a changed one restarts with its new
    /// settings. No session, no error — the next start carries the change.
    pub async fn update(self: &Arc<Self>, probes: Vec<ProbeConfig>) -> Result<usize, String> {
        let mut guard = self.session.lock().await;
        let Some(session) = guard.as_mut() else {
            return Err("no running session".to_string());
        };
        let wanted: HashMap<String, ProbeConfig> = probes
            .into_iter()
            .filter(|p| {
                p.enabled && p.project_id == session.project_id && p.kind != ProbeKind::Manual
            })
            .map(|p| (p.id.clone(), p))
            .collect();

        let mut cfgs = self.configs.lock().await;
        let gone: Vec<String> = cfgs
            .keys()
            .filter(|id| !wanted.contains_key(*id))
            .cloned()
            .collect();
        let changed: Vec<String> = cfgs
            .iter()
            .filter(|(id, have)| wanted.get(*id).is_some_and(|w| w != *have))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone.iter().chain(changed.iter()) {
            if let Some(token) = session.per_probe.remove(id) {
                token.cancel();
            }
            cfgs.remove(id);
        }
        {
            let mut states = self.states.lock().await;
            for id in &gone {
                states.remove(id);
            }
        }
        let session_id = session.id.clone();
        let mut added = 0usize;
        for (id, cfg) in &wanted {
            if cfgs.contains_key(id) {
                continue;
            }
            cfgs.insert(id.clone(), cfg.clone());
            self.states.lock().await.entry(id.clone()).or_default();
            self.spawn_probe(session, cfg.clone());
            added += 1;
        }
        let count = cfgs.len();
        drop(cfgs);
        let _ = self.events.send(EngineEvent::SessionState {
            session_id,
            project_id: session.project_id.clone(),
            state: SessionState::Running,
        });
        let _ = added;
        Ok(count)
    }

    /// Cancel everything and wait, with a bounded timeout so a wedged child
    /// process cannot block application shutdown.
    pub async fn stop(&self) {
        let mut guard = self.session.lock().await;
        let Some(mut session) = guard.take() else {
            return;
        };
        let _ = self.events.send(EngineEvent::SessionState {
            session_id: session.id.clone(),
            project_id: session.project_id.clone(),
            state: SessionState::Stopping,
        });

        session.token.cancel();
        let drain = async { while session.tasks.join_next().await.is_some() {} };
        if tokio::time::timeout(Duration::from_secs(3), drain)
            .await
            .is_err()
        {
            session.tasks.abort_all();
        }

        // Live status is not evidence once probing stops.
        let mut states = self.states.lock().await;
        for state in states.values_mut() {
            if state.status != HealthStatus::Disabled {
                state.status = HealthStatus::Unknown;
            }
        }

        let _ = self.events.send(EngineEvent::SessionState {
            session_id: session.id,
            project_id: session.project_id,
            state: SessionState::Stopped,
        });
    }

    async fn record(&self, session_id: &str, cfg: &ProbeConfig, result: ProbeResult) {
        let mut states = self.states.lock().await;
        let state = states.entry(cfg.id.clone()).or_default();
        let transition = state.apply(cfg, &result);
        let status = state.status;
        drop(states);

        let _ = self.events.send(EngineEvent::Sample {
            session_id: session_id.to_string(),
            result,
            status,
        });
        if let Some(t) = transition {
            let _ = self.events.send(EngineEvent::Transition {
                session_id: session_id.to_string(),
                transition: t,
            });
        }
    }

    pub async fn snapshot(&self) -> Vec<ProbeSnapshot> {
        let configs = self.configs.lock().await;
        let states = self.states.lock().await;
        configs
            .values()
            .map(|c| {
                let s = states.get(&c.id).cloned().unwrap_or_default();
                ProbeSnapshot {
                    probe_id: c.id.clone(),
                    object_kind: c.object_kind,
                    object_id: c.object_id.clone(),
                    name: c.name.clone(),
                    kind: c.kind,
                    target: c.target.clone(),
                    status: s.status,
                    last_rtt_ms: s.last_rtt_ms,
                    last_success_ms: s.last_success_ms,
                    last_failure_ms: s.last_failure_ms,
                    last_summary: s.last_summary.clone(),
                    consecutive_failures: s.consecutive_failures,
                    failure_threshold: c.failure_threshold,
                }
            })
            .collect()
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// The port a TCP or UDP check is run on when it carries none of its own:
/// the one its form shows for that type until another is typed.
pub fn default_port(kind: ProbeKind) -> u32 {
    match kind {
        ProbeKind::Udp => 53,
        _ => 443,
    }
}

/// One probe attempt. Also used by `Test Now`, which is why it takes no
/// session context — a one-off test must never register a schedule.
pub async fn run_once(cfg: &ProbeConfig) -> ProbeResult {
    let t = now_ms();
    match cfg.kind {
        ProbeKind::Icmp => probe_icmp(&cfg.id, &cfg.target, cfg.timeout_ms, t).await,
        ProbeKind::Tcp => {
            probe_tcp(
                &cfg.id,
                &cfg.target,
                cfg.tcp_port.unwrap_or_else(|| default_port(ProbeKind::Tcp)),
                cfg.timeout_ms,
                t,
            )
            .await
        }
        // A named server, asked directly.
        ProbeKind::Dns
            if cfg
                .dns_server
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()) =>
        {
            crate::dnsquery::probe_dns_query(
                &cfg.id,
                &cfg.target,
                cfg.dns_server.as_deref().unwrap_or_default(),
                cfg.dns_record.as_deref().unwrap_or("A"),
                cfg.expected_address.as_deref(),
                cfg.timeout_ms,
                t,
            )
            .await
        }
        ProbeKind::Dns => {
            probe_dns(
                &cfg.id,
                &cfg.target,
                cfg.expected_address.as_deref(),
                cfg.timeout_ms,
                t,
            )
            .await
        }
        ProbeKind::Http => {
            probe_http(
                &cfg.id,
                &cfg.target,
                cfg.tcp_port,
                cfg.http_path.as_deref(),
                cfg.expected_body.as_deref(),
                cfg.timeout_ms,
                t,
            )
            .await
        }
        ProbeKind::Https => {
            probe_https(
                &cfg.id,
                &cfg.target,
                cfg.tcp_port,
                cfg.http_path.as_deref(),
                cfg.expected_body.as_deref(),
                cfg.ignore_cert_errors,
                cfg.timeout_ms,
                t,
            )
            .await
        }
        ProbeKind::Udp => {
            crate::udp::probe_udp(
                &cfg.id,
                &cfg.target,
                cfg.tcp_port.unwrap_or_else(|| default_port(ProbeKind::Udp)),
                cfg.udp_payload.as_deref(),
                cfg.timeout_ms,
                t,
            )
            .await
        }
        ProbeKind::Snmp => crate::snmpcheck::run(cfg, t).await,
        ProbeKind::Manual => ProbeResult {
            probe_id: cfg.id.clone(),
            timestamp_ms: t,
            outcome: crate::types::Outcome::Success,
            rtt_ms: None,
            resolved: vec![],
            summary: "Manual probe — not tested".into(),
            error_message: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interface matches on these strings. A rename that looks harmless in
    /// Rust silently stops an event from ever being handled, and nothing fails
    /// — the events simply go nowhere. `sessionState` was `session_state` for
    /// exactly that reason.
    #[test]
    fn event_tags_are_the_ones_the_interface_matches_on() {
        let tag = |e: &EngineEvent| {
            serde_json::to_value(e).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(
            tag(&EngineEvent::SessionState {
                session_id: "s".into(),
                project_id: "p".into(),
                state: SessionState::Running,
            }),
            "sessionState"
        );
        assert_eq!(
            tag(&EngineEvent::Transition {
                session_id: "s".into(),
                transition: StatusTransition {
                    probe_id: "p".into(),
                    project_id: "proj".into(),
                    object_kind: crate::types::ObjectKind::Node,
                    object_id: "n".into(),
                    previous: HealthStatus::Unknown,
                    current: HealthStatus::Healthy,
                    timestamp_ms: 0,
                    message: String::new(),
                },
            }),
            "transition"
        );
    }

    #[tokio::test]
    async fn stop_is_idempotent_and_safe_with_no_session() {
        let (engine, _rx) = Engine::new(DEFAULT_MAX_CONCURRENCY);
        engine.stop().await;
        engine.stop().await;
        assert_eq!(engine.session_state().await, SessionState::Stopped);
    }

    /// Test case 13/14: stopping must end all scheduling for the project.
    #[tokio::test]
    async fn start_then_stop_clears_the_session() {
        let (engine, _rx) = Engine::new(4);
        let mut cfg = ProbeConfig::defaults("p1", "proj", "n1", "127.0.0.1");
        cfg.interval_seconds = 1;
        let started = engine
            .start("s1".into(), "proj".into(), vec![cfg])
            .await
            .unwrap();
        assert_eq!(started, 1);
        assert_eq!(engine.session_state().await, SessionState::Running);
        engine.stop().await;
        assert_eq!(engine.session_state().await, SessionState::Stopped);
        assert_eq!(engine.active_project().await, None);
    }

    /// Probes belonging to another project are never scheduled.
    #[tokio::test]
    async fn only_the_active_project_is_scheduled() {
        let (engine, _rx) = Engine::new(4);
        let mine = ProbeConfig::defaults("p1", "proj-a", "n1", "127.0.0.1");
        let theirs = ProbeConfig::defaults("p2", "proj-b", "n2", "127.0.0.1");
        let started = engine
            .start("s1".into(), "proj-a".into(), vec![mine, theirs])
            .await
            .unwrap();
        assert_eq!(started, 1);
        engine.stop().await;
    }

    #[tokio::test]
    async fn disabled_probes_are_not_scheduled() {
        let (engine, _rx) = Engine::new(4);
        let mut cfg = ProbeConfig::defaults("p1", "proj", "n1", "127.0.0.1");
        cfg.enabled = false;
        let started = engine
            .start("s1".into(), "proj".into(), vec![cfg])
            .await
            .unwrap();
        assert_eq!(started, 0);
        engine.stop().await;
    }

    #[tokio::test]
    async fn starting_a_second_project_stops_the_first() {
        let (engine, _rx) = Engine::new(4);
        let a = ProbeConfig::defaults("p1", "proj-a", "n1", "127.0.0.1");
        let b = ProbeConfig::defaults("p2", "proj-b", "n2", "127.0.0.1");
        engine
            .start("s1".into(), "proj-a".into(), vec![a])
            .await
            .unwrap();
        engine
            .start("s2".into(), "proj-b".into(), vec![b])
            .await
            .unwrap();
        assert_eq!(engine.active_project().await.as_deref(), Some("proj-b"));
        engine.stop().await;
    }

    /// A TCP or UDP check made in the form and left on the port the form
    /// shows carries no port of its own. It is that port that is tried:
    /// 0 was, which is no port, and the check failed for ever with "port
    /// must be between 1 and 65535" beside a field reading 443.
    #[tokio::test]
    async fn a_check_left_on_the_port_its_form_shows_is_run_on_that_port() {
        assert_eq!(default_port(ProbeKind::Tcp), 443);
        assert_eq!(default_port(ProbeKind::Udp), 53);
        for kind in [ProbeKind::Tcp, ProbeKind::Udp] {
            let mut cfg = ProbeConfig::defaults("p1", "proj", "n1", "127.0.0.1");
            cfg.kind = kind;
            cfg.tcp_port = None;
            cfg.timeout_ms = 300;
            let r = run_once(&cfg).await;
            assert_ne!(
                r.outcome,
                crate::types::Outcome::InvalidTarget,
                "{kind:?}: {r:?}"
            );
            assert!(
                !r.error_message
                    .clone()
                    .unwrap_or_default()
                    .contains("port must be"),
                "{kind:?}: {r:?}"
            );
        }
    }

    #[tokio::test]
    async fn invalid_target_fails_closed_without_running_a_process() {
        let mut cfg = ProbeConfig::defaults("p1", "proj", "n1", "10.0.0.1 && calc.exe");
        cfg.timeout_ms = 500;
        let r = run_once(&cfg).await;
        assert_eq!(r.outcome, crate::types::Outcome::InvalidTarget);
    }
}
