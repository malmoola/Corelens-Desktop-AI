//! Which session engine a collection runs on. The Python sidecar is the
//! engine, always, unless the environment variable
//! `CORELENS_SESSION_ENGINE` is exactly `rust`: then the Rust session
//! engine (`rust_session`) carries the sessions instead. Nothing in the
//! app sets it, and no setting does; it is for testing the Rust engine
//! against the sidecar until it reads every captured reply as the sidecar
//! does.

use serde_json::Value;

use crate::run::ViaHop;
use crate::rust_session::{RustSession, RustStart};
use crate::session::{Allowed, CollectorSession, StartSession};
use crate::sidecar::{Auth, Reply, Sidecar, SidecarError, SidecarLocation};

/// The environment variable that chooses the Rust session engine.
pub const ENGINE_VARIABLE: &str = "CORELENS_SESSION_ENGINE";

/// Whether `value` (the variable's, if set) chooses the Rust engine: only
/// `rust` does. Anything else, or nothing, is the sidecar.
pub fn chooses_rust(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("rust")
}

/// The engine the environment chooses.
pub fn rust_chosen() -> bool {
    chooses_rust(std::env::var(ENGINE_VARIABLE).ok().as_deref())
}

/// A started engine of either kind.
pub enum Engine {
    Sidecar(Box<Sidecar>),
    Rust(RustSession),
}

impl CollectorSession for Engine {
    async fn open(&mut self, session: &str, host: &str, port: u16, os: &str, auth: &Auth, session_spec: &Value, connect_ms: u64, auth_ms: u64, known_host_key: Option<&str>, transport: &str, via: &[ViaHop]) -> Result<Reply, SidecarError> {
        match self {
            Engine::Sidecar(s) => CollectorSession::open(&mut **s, session, host, port, os, auth, session_spec, connect_ms, auth_ms, known_host_key, transport, via).await,
            Engine::Rust(r) => r.open(session, host, port, os, auth, session_spec, connect_ms, auth_ms, known_host_key, transport, via).await,
        }
    }

    async fn run(&mut self, session: &str, cmd: &Allowed, parser: &str, also: &[String], timeout_ms: u64) -> Result<Reply, SidecarError> {
        match self {
            Engine::Sidecar(s) => CollectorSession::run(&mut **s, session, cmd, parser, also, timeout_ms).await,
            Engine::Rust(r) => r.run(session, cmd, parser, also, timeout_ms).await,
        }
    }

    async fn switch(&mut self, session: &str, kind: &str, name: Option<&str>) -> Result<Reply, SidecarError> {
        match self {
            Engine::Sidecar(s) => CollectorSession::switch(&mut **s, session, kind, name).await,
            Engine::Rust(r) => r.switch(session, kind, name).await,
        }
    }

    async fn close(&mut self, session: &str) -> Result<Reply, SidecarError> {
        match self {
            Engine::Sidecar(s) => CollectorSession::close(&mut **s, session).await,
            Engine::Rust(r) => r.close(session).await,
        }
    }

    async fn quit(self) {
        match self {
            Engine::Sidecar(s) => CollectorSession::quit(*s).await,
            Engine::Rust(r) => r.quit().await,
        }
    }
}

/// Where a run's engines come from: the sidecar's location, and whether
/// the Rust engine was chosen instead.
#[derive(Clone)]
pub struct EngineLocation {
    pub sidecar: SidecarLocation,
    rust: Option<RustStart>,
}

impl EngineLocation {
    /// The sidecar, unless the environment chooses the Rust engine.
    pub fn from_env(sidecar: SidecarLocation) -> EngineLocation {
        EngineLocation::choosing(sidecar, rust_chosen())
    }

    /// The sidecar, or the Rust engine reading replies with the sidecar's
    /// templates when `rust`.
    pub fn choosing(sidecar: SidecarLocation, rust: bool) -> EngineLocation {
        let rust = rust.then(|| RustStart::new(sidecar.templates_dir.clone()));
        EngineLocation { sidecar, rust }
    }

    /// Whether the Rust engine carries this run's sessions.
    pub fn is_rust(&self) -> bool {
        self.rust.is_some()
    }
}

impl StartSession for EngineLocation {
    type Session = Engine;

    async fn start(&self) -> Result<Engine, String> {
        match &self.rust {
            Some(r) => r.start().await.map(Engine::Rust),
            None => self.sidecar.start().await.map(|s| Engine::Sidecar(Box::new(s))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Off unless the variable says `rust`, exactly.
    #[test]
    fn the_sidecar_is_the_engine_unless_rust_is_asked_for() {
        assert!(!chooses_rust(None));
        assert!(!chooses_rust(Some("")));
        assert!(!chooses_rust(Some("sidecar")));
        assert!(!chooses_rust(Some("Rust please")));
        assert!(!chooses_rust(Some("1")));
        assert!(chooses_rust(Some("rust")));
        let sidecar = SidecarLocation { python: PathBuf::from("/nonexistent/python"), cwd: PathBuf::from("/nonexistent"), templates_dir: PathBuf::from("/nonexistent") };
        assert!(!EngineLocation::choosing(sidecar.clone(), false).is_rust());
        assert!(EngineLocation::choosing(sidecar, true).is_rust());
    }

    /// The Rust engine starts with no process and no Python.
    #[tokio::test]
    async fn the_rust_engine_starts_without_the_sidecar() {
        let sidecar = SidecarLocation { python: PathBuf::from("/nonexistent/python"), cwd: PathBuf::from("/nonexistent"), templates_dir: PathBuf::from("/nonexistent") };
        let started = EngineLocation::choosing(sidecar.clone(), true).start().await;
        assert!(matches!(started, Ok(Engine::Rust(_))));
        assert!(EngineLocation::choosing(sidecar, false).start().await.is_err(), "no such interpreter");
    }
}
