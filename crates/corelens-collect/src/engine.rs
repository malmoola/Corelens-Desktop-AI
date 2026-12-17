//! Which session engine carries a session: the Python sidecar, or the Rust
//! session engine (`rust_session`).
//!
//! **The Rust engine is the default: each OS's engine is the one its
//! catalog names, and every shipped catalog names the Rust engine.** A
//! catalog's `session_engine: rust` says the Rust engine drives its OS and
//! puts the OS on it whatever the switch below says; one that says
//! nothing, or `sidecar`, is an OS the Rust engine does not drive yet,
//! left on the sidecar. A person may choose the other engine per OS where
//! the switch allows it, and that choice wins over the catalog. The switch
//! is off unless a person turns on "Let me use the Python sidecar" in
//! Settings → Session engines, or Corelens is started with the environment variable
//! `CORELENS_SESSION_ENGINE` ([`Switch::effective`]): on, or `choose`,
//! lets a person choose an OS's engine in Settings and compare the two
//! engines on a run; `rust` does that too and puts every OS on the Rust
//! engine whatever its catalog or a person says. With the switch off
//! neither a choice made in Settings nor a comparison takes effect. A
//! fingerprint pass, which does not know the OS yet, goes through the
//! Rust engine when every OS is on it (as shipped) and through the
//! sidecar otherwise. A session behind a jump server goes through the
//! Rust engine whatever its OS's engine ([`Choice::for_session`]): the
//! sidecar opens no tunnel.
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

/// What the environment variable allows on this copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// Unset, or any other word, with the Settings switch off: each OS on
    /// its catalog's engine (the Rust engine for every OS it drives); no
    /// choice in Settings and no comparison takes effect.
    Off,
    /// `choose`: an OS's engine as chosen in Settings, and a run may
    /// compare the two engines.
    Choose,
    /// `rust`: as `Choose`, with every OS on the Rust engine.
    Rust,
}

impl Switch {
    /// The switch a value of the variable (if set) gives.
    pub fn of(value: Option<&str>) -> Switch {
        match value.map(str::trim) {
            Some("rust") => Switch::Rust,
            Some("choose") => Switch::Choose,
            _ => Switch::Off,
        }
    }

    /// The switch the environment gives.
    pub fn from_env() -> Switch {
        Switch::of(std::env::var(ENGINE_VARIABLE).ok().as_deref())
    }

    /// The switch in force: the variable's (if set) where it says `choose`
    /// or `rust`, otherwise `Choose` where a person turned the Settings
    /// switch on (`setting_on`), and `Off` with neither.
    pub fn effective(setting_on: bool, variable: Option<&str>) -> Switch {
        match Switch::of(variable) {
            Switch::Off if setting_on => Switch::Choose,
            switch => switch,
        }
    }

    /// Whether the Rust session engine can be chosen or compared at all.
    pub fn is_on(self) -> bool {
        self != Switch::Off
    }

    /// Each OS's engine on a run under this switch: its catalog's, or
    /// `chosen` (Settings) where the switch is on; every OS on the Rust
    /// engine under `rust`.
    pub fn choice(self, catalogs: &[Catalog], chosen: &BTreeMap<String, String>) -> Choice {
        let none = BTreeMap::new();
        Choice::of(
            catalogs,
            if self.is_on() { chosen } else { &none },
            self == Switch::Rust,
        )
    }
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
        Choice {
            every: true,
            rust: BTreeSet::new(),
        }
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
        // With every OS on the Rust engine, the fingerprint pass, which
        // does not know the OS yet, goes through it too.
        let every_os = !catalogs.is_empty() && catalogs.iter().all(|c| rust.contains(&c.os));
        Choice {
            every: every_rust || every_os,
            rust,
        }
    }

    /// The engine a session opened as `os` goes through.
    pub fn for_os(&self, os: &str) -> Kind {
        if self.every || self.rust.contains(os) {
            Kind::Rust
        } else {
            Kind::Sidecar
        }
    }

    /// The engine a session opened as `os` through `via` goes through: its
    /// OS's, unless it is behind a jump server. The sidecar opens no
    /// tunnel, so such a session is the Rust engine's, whatever its OS's
    /// engine; a run only reaches one where the switch that lets the Rust
    /// engine be used is on.
    pub fn for_session(&self, os: &str, via: &[ViaHop]) -> Kind {
        if via.first().is_some_and(ViaHop::is_jump_server) {
            Kind::Rust
        } else {
            self.for_os(os)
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
                let s = self
                    .location
                    .start_sidecar()
                    .await
                    .map_err(|why| SidecarError::Spawn(std::io::Error::other(why)))?;
                self.sidecar = Some(Box::new(s));
            }
            Kind::Rust if self.rust.is_none() => {
                let r = self
                    .location
                    .rust
                    .start()
                    .await
                    .map_err(|why| SidecarError::Spawn(std::io::Error::other(why)))?;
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
        self.open
            .get(session)
            .copied()
            .unwrap_or(if self.sidecar.is_some() {
                Kind::Sidecar
            } else {
                Kind::Rust
            })
    }

    #[allow(clippy::too_many_arguments)] // one open, every part of it
    async fn open_on(
        &mut self,
        kind: Kind,
        session: &str,
        host: &str,
        port: u16,
        os: &str,
        auth: &Auth,
        session_spec: &Value,
        connect_ms: u64,
        auth_ms: u64,
        known_host_key: Option<&str>,
        transport: &str,
        via: &[ViaHop],
    ) -> Result<Reply, SidecarError> {
        self.ensure(kind).await?;
        let reply = match kind {
            Kind::Sidecar => {
                CollectorSession::open(
                    &mut **self.sidecar.as_mut().expect("started above"),
                    session,
                    host,
                    port,
                    os,
                    auth,
                    session_spec,
                    connect_ms,
                    auth_ms,
                    known_host_key,
                    transport,
                    via,
                )
                .await?
            }
            Kind::Rust => {
                self.rust
                    .as_mut()
                    .expect("started above")
                    .open(
                        session,
                        host,
                        port,
                        os,
                        auth,
                        session_spec,
                        connect_ms,
                        auth_ms,
                        known_host_key,
                        transport,
                        via,
                    )
                    .await?
            }
        };
        if reply.status == "ok" {
            self.open.insert(session.to_string(), kind);
        }
        Ok(reply)
    }

    async fn run_on(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SidecarError> {
        let kind = self.kind_of(session);
        self.ensure(kind).await?;
        match kind {
            Kind::Sidecar => {
                CollectorSession::run(
                    &mut **self.sidecar.as_mut().expect("started above"),
                    session,
                    cmd,
                    parser,
                    also,
                    timeout_ms,
                )
                .await
            }
            Kind::Rust => {
                self.rust
                    .as_mut()
                    .expect("started above")
                    .run(session, cmd, parser, also, timeout_ms)
                    .await
            }
        }
    }

    async fn switch_on(
        &mut self,
        session: &str,
        kind_word: &str,
        name: Option<&str>,
    ) -> Result<Reply, SidecarError> {
        let kind = self.kind_of(session);
        self.ensure(kind).await?;
        match kind {
            Kind::Sidecar => {
                CollectorSession::switch(
                    &mut **self.sidecar.as_mut().expect("started above"),
                    session,
                    kind_word,
                    name,
                )
                .await
            }
            Kind::Rust => {
                self.rust
                    .as_mut()
                    .expect("started above")
                    .switch(session, kind_word, name)
                    .await
            }
        }
    }

    async fn close_on(&mut self, session: &str) -> Result<Reply, SidecarError> {
        let kind = self.kind_of(session);
        self.open.remove(session);
        self.ensure(kind).await?;
        match kind {
            Kind::Sidecar => {
                CollectorSession::close(
                    &mut **self.sidecar.as_mut().expect("started above"),
                    session,
                )
                .await
            }
            Kind::Rust => {
                self.rust
                    .as_mut()
                    .expect("started above")
                    .close(session)
                    .await
            }
        }
    }
}

impl CollectorSession for Engine {
    async fn open(
        &mut self,
        session: &str,
        host: &str,
        port: u16,
        os: &str,
        auth: &Auth,
        session_spec: &Value,
        connect_ms: u64,
        auth_ms: u64,
        known_host_key: Option<&str>,
        transport: &str,
        via: &[ViaHop],
    ) -> Result<Reply, SidecarError> {
        let kind = self.location.choice.for_session(os, via);
        self.open_on(
            kind,
            session,
            host,
            port,
            os,
            auth,
            session_spec,
            connect_ms,
            auth_ms,
            known_host_key,
            transport,
            via,
        )
        .await
    }

    async fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SidecarError> {
        self.run_on(session, cmd, parser, also, timeout_ms).await
    }

    async fn switch(
        &mut self,
        session: &str,
        kind: &str,
        name: Option<&str>,
    ) -> Result<Reply, SidecarError> {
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
    async fn open(
        &mut self,
        session: &str,
        host: &str,
        port: u16,
        os: &str,
        auth: &Auth,
        session_spec: &Value,
        connect_ms: u64,
        auth_ms: u64,
        known_host_key: Option<&str>,
        transport: &str,
        via: &[ViaHop],
    ) -> Result<Reply, SidecarError> {
        self.engine
            .open_on(
                self.kind,
                session,
                host,
                port,
                os,
                auth,
                session_spec,
                connect_ms,
                auth_ms,
                known_host_key,
                transport,
                via,
            )
            .await
    }

    async fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SidecarError> {
        self.engine
            .run_on(session, cmd, parser, also, timeout_ms)
            .await
    }

    async fn switch(
        &mut self,
        session: &str,
        kind: &str,
        name: Option<&str>,
    ) -> Result<Reply, SidecarError> {
        self.engine.switch_on(session, kind, name).await
    }

    async fn close(&mut self, session: &str) -> Result<Reply, SidecarError> {
        self.engine.close_on(session).await
    }

    /// The engine underneath is the run's, and outlives this.
    async fn quit(self) {}
}

/// Where the sidecar is, or why it could not be found. A run whose
/// sessions all go through the Rust engine never needs it, so a sidecar
/// that is not there (an Intel Mac has no bundled Python) refuses only a
/// session that asks for it, with the reason it was not found.
#[derive(Debug, Clone)]
pub enum SidecarAt {
    /// Found where it was looked for.
    Found(SidecarLocation),
    /// Not found, for the reason given; the Rust engine's templates are
    /// still where they are.
    Missing {
        templates_dir: std::path::PathBuf,
        why: String,
    },
}

impl From<SidecarLocation> for SidecarAt {
    fn from(location: SidecarLocation) -> SidecarAt {
        SidecarAt::Found(location)
    }
}

impl SidecarAt {
    /// The templates both engines read.
    pub fn templates_dir(&self) -> &std::path::Path {
        match self {
            SidecarAt::Found(l) => &l.templates_dir,
            SidecarAt::Missing { templates_dir, .. } => templates_dir,
        }
    }
}

/// Where a run's engines come from: the sidecar's location (if it was
/// found), the Rust engine's templates, and which OS goes through which.
#[derive(Clone)]
pub struct EngineLocation {
    sidecar: SidecarAt,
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
    pub fn choosing(sidecar: impl Into<SidecarAt>, rust: bool) -> EngineLocation {
        EngineLocation::with_choice(
            sidecar,
            if rust {
                Choice::every_os_rust()
            } else {
                Choice::sidecar()
            },
        )
    }

    /// Each OS on the engine `choice` gives it.
    pub fn with_choice(sidecar: impl Into<SidecarAt>, choice: Choice) -> EngineLocation {
        let sidecar = sidecar.into();
        let rust = RustStart::new(sidecar.templates_dir().to_path_buf());
        EngineLocation {
            sidecar,
            rust,
            choice,
        }
    }

    /// Whether every OS is on the Rust engine.
    pub fn is_rust(&self) -> bool {
        self.choice.every()
    }

    /// Which OS goes through which engine.
    pub fn choice(&self) -> &Choice {
        &self.choice
    }

    /// The sidecar's process, or why there is none.
    async fn start_sidecar(&self) -> Result<Sidecar, String> {
        match &self.sidecar {
            SidecarAt::Found(location) => location.start().await,
            SidecarAt::Missing { why, .. } => Err(why.clone()),
        }
    }
}

impl StartSession for EngineLocation {
    type Session = Engine;

    /// The engines a run starts with: the sidecar, started at once so a
    /// wrong interpreter fails the run before its first device; or, with
    /// every OS on the Rust engine, that alone, with no process and no
    /// sidecar needed. The other is started when a session first needs it.
    async fn start(&self) -> Result<Engine, String> {
        let mut engine = Engine {
            location: self.clone(),
            sidecar: None,
            rust: None,
            open: HashMap::new(),
        };
        if self.choice.every() {
            engine.rust = Some(self.rust.start().await?);
        } else {
            engine.sidecar = Some(Box::new(self.start_sidecar().await?));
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
        let sidecar = SidecarLocation {
            python: PathBuf::from("/nonexistent/python"),
            cwd: PathBuf::from("/nonexistent"),
            templates_dir: PathBuf::from("/nonexistent"),
        };
        assert!(!EngineLocation::choosing(sidecar.clone(), false).is_rust());
        assert!(EngineLocation::choosing(sidecar, true).is_rust());
    }

    /// The switch in force is the Settings switch or the start-up variable:
    /// `rust` puts every OS on the Rust engine whatever Settings says,
    /// `choose` turns choosing on, and with neither the Settings switch
    /// alone decides.
    #[test]
    fn the_switch_in_force_is_the_setting_or_the_variable() {
        for variable in [None, Some(""), Some("sidecar"), Some("on")] {
            assert_eq!(
                Switch::effective(false, variable),
                Switch::Off,
                "{variable:?}"
            );
            assert_eq!(
                Switch::effective(true, variable),
                Switch::Choose,
                "{variable:?}"
            );
        }
        for setting in [false, true] {
            assert_eq!(Switch::effective(setting, Some("choose")), Switch::Choose);
            assert_eq!(Switch::effective(setting, Some("rust")), Switch::Rust);
        }
    }

    /// Off unless the variable says `choose` or `rust`; off, a choice made
    /// in Settings moves no OS, and only a catalog's own word does.
    #[test]
    fn a_choice_in_settings_takes_effect_only_with_the_switch_on() {
        assert_eq!(
            [
                None,
                Some(""),
                Some("sidecar"),
                Some("on"),
                Some("1"),
                Some("Choose")
            ]
            .map(Switch::of),
            [Switch::Off; 6]
        );
        assert_eq!(
            (Switch::of(Some("choose")), Switch::of(Some(" rust "))),
            (Switch::Choose, Switch::Rust)
        );
        assert!(!Switch::Off.is_on() && Switch::Choose.is_on() && Switch::Rust.is_on());
        let catalogs = mixed();
        let chosen: BTreeMap<String, String> =
            [("cisco_asa".to_string(), "rust".to_string())].into();
        let off = Switch::Off.choice(&catalogs, &chosen);
        assert_eq!(
            (off.for_os("cisco_asa"), off.for_os("cisco_ftd")),
            (Kind::Sidecar, Kind::Sidecar),
            "a choice in Settings moved an OS with the switch off"
        );
        assert_eq!(
            off.for_os("cisco_ios"),
            Kind::Rust,
            "the IOS catalog's own word holds with the switch off"
        );
        let on = Switch::Choose.choice(&catalogs, &chosen);
        assert_eq!(
            (on.for_os("cisco_asa"), on.for_os("cisco_nxos"), on.every()),
            (Kind::Rust, Kind::Sidecar, false)
        );
        assert!(Switch::Rust.choice(&catalogs, &BTreeMap::new()).every());
        // A catalog's own word holds whatever the switch.
        let mut moved = catalogs.clone();
        moved
            .iter_mut()
            .find(|c| c.os == "panos")
            .unwrap()
            .session_engine = Some("rust".into());
        assert_eq!(
            Switch::Off.choice(&moved, &chosen).for_os("panos"),
            Kind::Rust
        );
    }

    fn catalogs() -> Vec<Catalog> {
        corelens_catalog::load_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
        )
        .unwrap()
    }

    /// The shipped catalogs with every OS but Cisco IOS put back on the
    /// sidecar: a mix of the two engines, for the tests of how a choice
    /// combines with each catalog's own.
    fn mixed() -> Vec<Catalog> {
        let mut mixed = catalogs();
        for c in &mut mixed {
            if c.os != "cisco_ios" {
                c.session_engine = Some("sidecar".into());
            }
        }
        mixed
    }

    /// A session behind a jump server goes through the Rust engine, whatever
    /// its OS's engine, the fingerprint pass's too: the sidecar opens no
    /// tunnel. Any other session keeps its OS's engine, one through devices
    /// typed on included.
    #[test]
    fn a_session_behind_a_jump_server_goes_through_the_rust_engine() {
        let login = Auth {
            username: "jumper".into(),
            password: "jump-fixture".into(),
            enable: None,
            private_key: None,
        };
        let jump = ViaHop::jump_server("192.0.2.5", 22, None, login);
        let typed = ViaHop {
            host: "192.0.2.6".into(),
            port: 22,
            known_host_key: None,
            hop_command: "ssh -l reader 192.0.2.7".into(),
            jump_login: None,
        };
        let choice = Choice::of(&mixed(), &BTreeMap::new(), false);
        for os in ["generic", "cisco_nxos", "fortios"] {
            assert_eq!(
                choice.for_session(os, std::slice::from_ref(&jump)),
                Kind::Rust,
                "{os}"
            );
            assert_eq!(
                choice.for_session(os, &[jump.clone(), typed.clone()]),
                Kind::Rust,
                "{os}"
            );
            assert_eq!(choice.for_session(os, &[]), Kind::Sidecar, "{os}");
            assert_eq!(
                choice.for_session(os, std::slice::from_ref(&typed)),
                Kind::Sidecar,
                "{os}"
            );
        }
    }

    /// As shipped, every OS's sessions go through the Rust engine, its
    /// session variants' too, and so does the fingerprint pass; a mix of
    /// the two engines leaves the fingerprint pass on the sidecar.
    #[test]
    fn every_shipped_os_is_on_the_rust_engine() {
        let catalogs = catalogs();
        let choice = Choice::of(&catalogs, &BTreeMap::new(), false);
        for c in &catalogs {
            assert_eq!(c.session_engine(), "rust", "{}", c.os);
            assert_eq!(choice.for_os(&c.os), Kind::Rust, "{}", c.os);
            for v in &c.session.variants {
                assert_eq!(choice.for_os(&v.os), Kind::Rust, "{}", v.os);
            }
        }
        assert!(choice.every() && choice.for_os("generic") == Kind::Rust);
        let mixed = Choice::of(&mixed(), &BTreeMap::new(), false);
        assert_eq!(
            (
                mixed.for_os("cisco_ios"),
                mixed.for_os("cisco_nxos"),
                mixed.for_os("generic"),
                mixed.every()
            ),
            (Kind::Rust, Kind::Sidecar, Kind::Sidecar, false)
        );
        // One OS chosen back to the sidecar: the rest stay on the Rust
        // engine, and the fingerprint pass goes back to the sidecar.
        let one_back: BTreeMap<String, String> =
            [("fortios".to_string(), "sidecar".to_string())].into();
        let back = Choice::of(&catalogs, &one_back, false);
        assert_eq!(
            (
                back.for_os("fortios"),
                back.for_os("cisco_ios"),
                back.for_os("generic"),
                back.every()
            ),
            (Kind::Sidecar, Kind::Rust, Kind::Sidecar, false)
        );
    }

    /// A person's choice for one OS moves that OS alone, its session
    /// variants with it; the fingerprint pass stays on the sidecar; a word
    /// that is not an engine changes nothing; the environment moves every OS.
    #[test]
    fn a_choice_moves_its_own_os_and_no_other() {
        let catalogs = mixed();
        let chosen: BTreeMap<String, String> = [
            ("cisco_asa", "rust"),
            ("cisco_nxos", "Rust"),
            ("fortios", "python"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let choice = Choice::of(&catalogs, &chosen, false);
        assert_eq!(choice.for_os("cisco_asa"), Kind::Rust);
        assert_eq!(
            choice.for_os("cisco_ftd"),
            Kind::Rust,
            "the ASA catalog's FTD form goes with it"
        );
        for os in ["cisco_iosxr", "fortios", "cisco_nxos", "generic"] {
            assert_eq!(choice.for_os(os), Kind::Sidecar, "{os}");
        }
        let every = Choice::of(&catalogs, &BTreeMap::new(), true);
        assert!(
            every.every()
                && every.for_os("generic") == Kind::Rust
                && every.for_os("cisco_ios") == Kind::Rust
        );
        // A choice of the sidecar holds against a catalog that would move the OS.
        let mut moved = catalogs.clone();
        moved
            .iter_mut()
            .find(|c| c.os == "panos")
            .unwrap()
            .session_engine = Some("rust".into());
        assert_eq!(
            Choice::of(&moved, &BTreeMap::new(), false).for_os("panos"),
            Kind::Rust
        );
        let kept: BTreeMap<String, String> = [("panos".to_string(), "sidecar".to_string())].into();
        assert_eq!(
            Choice::of(&moved, &kept, false).for_os("panos"),
            Kind::Sidecar
        );
        assert_eq!(
            (Kind::Sidecar.other(), Kind::Rust.other(), Kind::Rust.name()),
            (Kind::Rust, Kind::Sidecar, "rust")
        );
    }

    /// With some OSes on the Rust engine and not every one, a run still
    /// starts the sidecar first, so a wrong interpreter fails it at once.
    #[tokio::test]
    async fn a_run_with_some_oses_on_rust_still_starts_the_sidecar_first() {
        let sidecar = SidecarLocation {
            python: PathBuf::from("/nonexistent/python"),
            cwd: PathBuf::from("/nonexistent"),
            templates_dir: PathBuf::from("/nonexistent"),
        };
        let chosen: BTreeMap<String, String> =
            [("cisco_asa".to_string(), "rust".to_string())].into();
        let some = EngineLocation::with_choice(sidecar, Choice::of(&mixed(), &chosen, false));
        assert!(!some.is_rust() && some.choice().any_rust());
        assert!(some.start().await.is_err(), "no such interpreter");
    }

    /// With no sidecar found, a run with every OS on the Rust engine still
    /// starts; one that needs the sidecar, at its start or for its first
    /// session on an OS left on it, is refused with the reason the sidecar
    /// was not found.
    #[tokio::test]
    async fn a_run_needs_the_sidecar_only_where_a_session_uses_it() {
        let why = "The Corelens collector's Python is built for Apple Silicon Macs only.";
        let missing = || SidecarAt::Missing {
            templates_dir: PathBuf::from("/nonexistent"),
            why: why.into(),
        };
        let every = Choice::of(&catalogs(), &BTreeMap::new(), false);
        assert!(every.every());
        let mut engine = EngineLocation::with_choice(missing(), every)
            .start()
            .await
            .expect("every OS on the Rust engine needs no sidecar");
        assert!(!engine.has_sidecar() && engine.rust.is_some());
        let opened = engine
            .pinned(Kind::Sidecar)
            .open(
                "s1",
                "192.0.2.1",
                22,
                "cisco_ios",
                &Auth {
                    username: "reader".into(),
                    password: "not-a-real-password".into(),
                    enable: None,
                    private_key: None,
                },
                &Value::Null,
                1000,
                1000,
                None,
                "ssh",
                &[],
            )
            .await;
        assert!(
            matches!(&opened, Err(SidecarError::Spawn(e)) if e.to_string() == why),
            "{:?}",
            opened.map(|r| r.status)
        );
        let one_back: BTreeMap<String, String> =
            [("fortios".to_string(), "sidecar".to_string())].into();
        let some =
            EngineLocation::with_choice(missing(), Choice::of(&catalogs(), &one_back, false));
        assert_eq!(some.start().await.err().as_deref(), Some(why));
    }

    /// The Rust engine starts with no process and no Python.
    #[tokio::test]
    async fn the_rust_engine_starts_without_the_sidecar() {
        let sidecar = SidecarLocation {
            python: PathBuf::from("/nonexistent/python"),
            cwd: PathBuf::from("/nonexistent"),
            templates_dir: PathBuf::from("/nonexistent"),
        };
        let started = EngineLocation::choosing(sidecar.clone(), true)
            .start()
            .await;
        assert!(
            started
                .as_ref()
                .is_ok_and(|e| !e.has_sidecar() && e.rust.is_some()),
            "the Rust engine alone, with no sidecar process"
        );
        assert!(
            EngineLocation::choosing(sidecar, false)
                .start()
                .await
                .is_err(),
            "no such interpreter"
        );
    }
}
