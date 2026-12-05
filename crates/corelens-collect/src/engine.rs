//! Which session engine carries a session: the Python sidecar, or the Rust
//! session engine (`rust_session`).
//!
//! **The sidecar is the engine unless something chooses otherwise, per OS.**
//! Three things can: a catalog's `session_engine: rust` (none says so as
//! shipped), a person's choice for that OS in Settings, which wins over the
//! catalog, and the environment variable `CORELENS_SESSION_ENGINE` set
//! exactly to `rust`, which puts every OS on the Rust engine (for testing it
//! against the sidecar). A fingerprint pass, which does not know the OS yet,
//! goes through the sidecar unless every OS is on the Rust engine.
//!
//! A run's [`Engine`] holds whichever of the two its sessions need, starting
//! each the first time a session asks for it, and sends each session's
//! commands to the engine that opened it. [`Pinned`] opens its sessions on
//! one engine whatever the OS: a session shadow uses it to repeat a device's
//! commands through the other engine.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

use corelens_catalog::Catalog;

use crate::run::ViaHop;
use crate::rust_session::{RustSession, RustStart};
use crate::session::{Allowed, CollectorSession, StartSession};
use crate::sidecar::{Auth, Reply, Sidecar, SidecarError, SidecarLocation};

/// The environment variable that puts every OS on the Rust session engine.
pub const ENGINE_VARIABLE: &str = "CORELENS_SESSION_ENGINE";

/// Whether `value` (the variable's, if set) chooses the Rust engine: only
/// `rust` does. Anything else, or nothing, is the sidecar.
pub fn chooses_rust(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("rust")
}

/// Whether the environment puts every OS on the Rust engine.
pub fn rust_chosen() -> bool {
    chooses_rust(std::env::var(ENGINE_VARIABLE).ok().as_deref())
}

/// One of the two session engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Sidecar,
    Rust,
}

impl Kind {
    /// `sidecar` or `rust`, as a catalog and a setting write it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Sidecar => "sidecar",
            Kind::Rust => "rust",
        }
    }

    /// The engine this one is not.
    pub fn other(self) -> Kind {
        match self {
            Kind::Sidecar => Kind::Rust,
            Kind::Rust => Kind::Sidecar,
        }
    }
}

/// Which engine each OS's sessions go through on one run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// Every OS on the Rust engine: the environment variable.
    every: bool,
    /// The OSes on the Rust engine, each catalog's session variants included.
    rust: BTreeSet<String>,
}

impl Choice {
    /// Every OS on the sidecar.
    pub fn sidecar() -> Choice {
        Choice::default()
    }

    /// Every OS on the Rust engine.
    pub fn every_os_rust() -> Choice {
        Choice { every: true, rust: BTreeSet::new() }
    }

    /// Each catalog's own `session_engine`, unless `chosen` names its OS
    /// with `rust` or `sidecar` (a person's choice in Settings); any other
    /// word there is no choice. `every_rust` is the environment variable.
    pub fn of(catalogs: &[Catalog], chosen: &BTreeMap<String, String>, every_rust: bool) -> Choice {
        let mut rust = BTreeSet::new();
        for c in catalogs {
            let engine = match chosen.get(&c.os).map(String::as_str) {
                Some("rust") => "rust",
                Some("sidecar") => "sidecar",
                _ => c.session_engine(),
            };
            if engine == "rust" {
                rust.insert(c.os.clone());
                rust.extend(c.session.variants.iter().map(|v| v.os.clone()));
            }
        }
        Choice { every: every_rust, rust }
    }

    /// The engine a session opened as `os` goes through.
    pub fn for_os(&self, os: &str) -> Kind {
        if self.every || self.rust.contains(os) {
            Kind::Rust
        } else {
            Kind::Sidecar
        }
    }

    /// Whether every OS is on the Rust engine.
    pub fn every(&self) -> bool {
        self.every
    }

    /// Whether any OS is on the Rust engine.
    pub fn any_rust(&self) -> bool {
        self.every || !self.rust.is_empty()
    }
}

/// A run's engines: the sidecar, the Rust engine, or both, each started
/// when a session first needs it.
pub struct Engine {
    location: EngineLocation,
    sidecar: Option<Box<Sidecar>>,
    rust: Option<RustSession>,
    /// Which engine opened each session still open.
    open: HashMap<String, Kind>,
}

impl Engine {
    /// Whether a sidecar process is running for this engine.
    pub fn has_sidecar(&self) -> bool {
        self.sidecar.is_some()
    }

    /// Opens its sessions on `kind` whatever their OS.
    pub fn pinned(&mut self, kind: Kind) -> Pinned<'_> {
        Pinned { engine: self, kind }
    }

    async fn ensure(&mut self, kind: Kind) -> Result<(), SidecarError> {
        match kind {
            Kind::Sidecar if self.sidecar.is_none() => {
                let s = self.location.sidecar.start().await.map_err(|why| SidecarError::Spawn(std::io::Error::other(why)))?;
                self.sidecar = Some(Box::new(s));
            }
            Kind::Rust if self.rust.is_none() => {
                let r = self.location.rust.start().await.map_err(|why| SidecarError::Spawn(std::io::Error::other(why)))?;
                self.rust = Some(r);
            }
            _ => {}
        }
        Ok(())
    }

    /// The engine a session's commands go to: the one that opened it, or,
    /// for a session it does not know, whichever is running (which answers
    /// that there is no such session).
    fn kind_of(&self, session: &str) -> Kind {
        self.open.get(session).copied().unwrap_or(if self.sidecar.is_some() { Kind::Sidecar } else { Kind::Rust })
    }

    #[allow(clippy::too_many_arguments)] // one open, every part of it
    async fn open_on(&mut self, kind: Kind, session: &str, host: &str, port: u16, os: &str, auth: &Auth, session_spec: &Value, connect_ms: u64, auth_ms: u64, known_host_key: Option<&str>, transport: &str, via: &[ViaHop]) -> Result<Reply, SidecarError> {
        self.ensure(kind).await?;
        let reply = match kind {
            Kind::Sidecar => CollectorSession::open(&mut **self.sidecar.as_mut().expect("started above"), session, host, port, os, auth, session_spec, connect_ms, auth_ms, known_host_key, transport, via).await?,
            Kind::Rust => self.rust.as_mut().expect("started above").open(session, host, port, os, auth, session_spec, connect_ms, auth_ms, known_host_key, transport, via).await?,
        };
        if reply.status == "ok" {
            self.open.insert(session.to_string(), kind);
        }
        Ok(reply)
    }

    async fn run_on(&mut self, session: &str, cmd: &Allowed, parser: &str, also: &[String], timeout_ms: u64) -> Result<Reply, SidecarError> {
        let kind = self.kind_of(session);
        self.ensure(kind).await?;
        match kind {
            Kind::Sidecar => CollectorSession::run(&mut **self.sidecar.as_mut().expect("started above"), session, cmd, parser, also, timeout_ms).await,
            Kind::Rust => self.rust.as_mut().expect("started above").run(session, cmd, parser, also, timeout_ms).await,
        }
    }

    async fn switch_on(&mut self, session: &str, kind_word: &str, name: Option<&str>) -> Result<Reply, SidecarError> {
        let kind = self.kind_of(session);
        self.ensure(kind).await?;
        match kind {
            Kind::Sidecar => CollectorSession::switch(&mut **self.sidecar.as_mut().expect("started above"), session, kind_word, name).await,
            Kind::Rust => self.rust.as_mut().expect("started above").switch(session, kind_word, name).await,
        }
    }

    async fn close_on(&mut self, session: &str) -> Result<Reply, SidecarError> {
        let kind = self.kind_of(session);
        self.open.remove(session);
        self.ensure(kind).await?;
        match kind {
            Kind::Sidecar => CollectorSession::close(&mut **self.sidecar.as_mut().expect("started above"), session).await,
            Kind::Rust => self.rust.as_mut().expect("started above").close(session).await,
        }
    }
}

impl CollectorSession for Engine {
    async fn open(&mut self, session: &str, host: &str, port: u16, os: &str, auth: &Auth, session_spec: &Value, connect_ms: u64, auth_ms: u64, known_host_key: Option<&str>, transport: &str, via: &[ViaHop]) -> Result<Reply, SidecarError> {
        let kind = self.location.choice.for_os(os);
        self.open_on(kind, session, host, port, os, auth, session_spec, connect_ms, auth_ms, known_host_key, transport, via).await
    }

    async fn run(&mut self, session: &str, cmd: &Allowed, parser: &str, also: &[String], timeout_ms: u64) -> Result<Reply, SidecarError> {
        self.run_on(session, cmd, parser, also, timeout_ms).await
    }

    async fn switch(&mut self, session: &str, kind: &str, name: Option<&str>) -> Result<Reply, SidecarError> {
        self.switch_on(session, kind, name).await
    }

    async fn close(&mut self, session: &str) -> Result<Reply, SidecarError> {
        self.close_on(session).await
    }

    async fn quit(self) {
        if let Some(s) = self.sidecar {
            CollectorSession::quit(*s).await;
        }
        if let Some(r) = self.rust {
            r.quit().await;
        }
    }
}

/// An [`Engine`] that opens every session on one engine.
pub struct Pinned<'a> {
    engine: &'a mut Engine,
    kind: Kind,
}

impl CollectorSession for Pinned<'_> {
    async fn open(&mut self, session: &str, host: &str, port: u16, os: &str, auth: &Auth, session_spec: &Value, connect_ms: u64, auth_ms: u64, known_host_key: Option<&str>, transport: &str, via: &[ViaHop]) -> Result<Reply, SidecarError> {
        self.engine.open_on(self.kind, session, host, port, os, auth, session_spec, connect_ms, auth_ms, known_host_key, transport, via).await
    }

    async fn run(&mut self, session: &str, cmd: &Allowed, parser: &str, also: &[String], timeout_ms: u64) -> Result<Reply, SidecarError> {
        self.engine.run_on(session, cmd, parser, also, timeout_ms).await
    }

    async fn switch(&mut self, session: &str, kind: &str, name: Option<&str>) -> Result<Reply, SidecarError> {
        self.engine.switch_on(session, kind, name).await
    }

    async fn close(&mut self, session: &str) -> Result<Reply, SidecarError> {
        self.engine.close_on(session).await
    }

    /// The engine underneath is the run's, and outlives this.
    async fn quit(self) {}
}

/// Where a run's engines come from: the sidecar's location, the Rust
/// engine's templates, and which OS goes through which.
#[derive(Clone)]
pub struct EngineLocation {
    pub sidecar: SidecarLocation,
    rust: RustStart,
    choice: Choice,
}

impl EngineLocation {
    /// Every OS on the sidecar, unless the environment puts every OS on
    /// the Rust engine.
    pub fn from_env(sidecar: SidecarLocation) -> EngineLocation {
        EngineLocation::choosing(sidecar, rust_chosen())
    }

    /// Every OS on the Rust engine when `rust`, on the sidecar otherwise.
    pub fn choosing(sidecar: SidecarLocation, rust: bool) -> EngineLocation {
        EngineLocation::with_choice(sidecar, if rust { Choice::every_os_rust() } else { Choice::sidecar() })
    }

    /// Each OS on the engine `choice` gives it.
    pub fn with_choice(sidecar: SidecarLocation, choice: Choice) -> EngineLocation {
        let rust = RustStart::new(sidecar.templates_dir.clone());
        EngineLocation { sidecar, rust, choice }
    }

    /// Whether every OS is on the Rust engine.
    pub fn is_rust(&self) -> bool {
        self.choice.every()
    }

    /// Which OS goes through which engine.
    pub fn choice(&self) -> &Choice {
        &self.choice
    }
}

impl StartSession for EngineLocation {
    type Session = Engine;

    /// The engines a run starts with: the sidecar, started at once so a
    /// wrong interpreter fails the run before its first device; or, with
    /// every OS on the Rust engine, that alone and no process. The other is
    /// started when a session first needs it.
    async fn start(&self) -> Result<Engine, String> {
        let mut engine = Engine { location: self.clone(), sidecar: None, rust: None, open: HashMap::new() };
        if self.choice.every() {
            engine.rust = Some(self.rust.start().await?);
        } else {
            engine.sidecar = Some(Box::new(self.sidecar.start().await?));
        }
        Ok(engine)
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

    fn catalogs() -> Vec<Catalog> {
        corelens_catalog::load_dir(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog")).unwrap()
    }

    /// As shipped, every OS's sessions go through the sidecar, the
    /// fingerprint pass's too.
    #[test]
    fn every_shipped_os_is_on_the_sidecar() {
        let catalogs = catalogs();
        let choice = Choice::of(&catalogs, &BTreeMap::new(), false);
        assert!(!choice.any_rust());
        for c in &catalogs {
            assert_eq!(choice.for_os(&c.os), Kind::Sidecar, "{}", c.os);
            for v in &c.session.variants {
                assert_eq!(choice.for_os(&v.os), Kind::Sidecar, "{}", v.os);
            }
        }
        assert_eq!(choice.for_os("generic"), Kind::Sidecar);
    }

    /// A person's choice for one OS moves that OS alone, its session
    /// variants with it; the fingerprint pass stays on the sidecar; a word
    /// that is not an engine changes nothing; the environment moves every OS.
    #[test]
    fn a_choice_moves_its_own_os_and_no_other() {
        let catalogs = catalogs();
        let chosen: BTreeMap<String, String> = [("cisco_asa", "rust"), ("cisco_ios", "Rust"), ("fortios", "python")].into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let choice = Choice::of(&catalogs, &chosen, false);
        assert_eq!(choice.for_os("cisco_asa"), Kind::Rust);
        assert_eq!(choice.for_os("cisco_ftd"), Kind::Rust, "the ASA catalog's FTD form goes with it");
        for os in ["cisco_ios", "fortios", "cisco_nxos", "generic"] {
            assert_eq!(choice.for_os(os), Kind::Sidecar, "{os}");
        }
        let every = Choice::of(&catalogs, &BTreeMap::new(), true);
        assert!(every.every() && every.for_os("generic") == Kind::Rust && every.for_os("cisco_ios") == Kind::Rust);
        // A choice of the sidecar holds against a catalog that would move the OS.
        let mut moved = catalogs.clone();
        moved.iter_mut().find(|c| c.os == "panos").unwrap().session_engine = Some("rust".into());
        assert_eq!(Choice::of(&moved, &BTreeMap::new(), false).for_os("panos"), Kind::Rust);
        let kept: BTreeMap<String, String> = [("panos".to_string(), "sidecar".to_string())].into();
        assert_eq!(Choice::of(&moved, &kept, false).for_os("panos"), Kind::Sidecar);
        assert_eq!((Kind::Sidecar.other(), Kind::Rust.other(), Kind::Rust.name()), (Kind::Rust, Kind::Sidecar, "rust"));
    }

    /// With some OSes on the Rust engine and not every one, a run still
    /// starts the sidecar first, so a wrong interpreter fails it at once.
    #[tokio::test]
    async fn a_run_with_some_oses_on_rust_still_starts_the_sidecar_first() {
        let sidecar = SidecarLocation { python: PathBuf::from("/nonexistent/python"), cwd: PathBuf::from("/nonexistent"), templates_dir: PathBuf::from("/nonexistent") };
        let chosen: BTreeMap<String, String> = [("cisco_asa".to_string(), "rust".to_string())].into();
        let some = EngineLocation::with_choice(sidecar, Choice::of(&catalogs(), &chosen, false));
        assert!(!some.is_rust() && some.choice().any_rust());
        assert!(some.start().await.is_err(), "no such interpreter");
    }

    /// The Rust engine starts with no process and no Python.
    #[tokio::test]
    async fn the_rust_engine_starts_without_the_sidecar() {
        let sidecar = SidecarLocation { python: PathBuf::from("/nonexistent/python"), cwd: PathBuf::from("/nonexistent"), templates_dir: PathBuf::from("/nonexistent") };
        let started = EngineLocation::choosing(sidecar.clone(), true).start().await;
        assert!(started.as_ref().is_ok_and(|e| !e.has_sidecar() && e.rust.is_some()), "the Rust engine alone, with no sidecar process");
        assert!(EngineLocation::choosing(sidecar, false).start().await.is_err(), "no such interpreter");
    }
}
