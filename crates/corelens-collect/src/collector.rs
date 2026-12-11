//! A run's session engine, kept across its devices. One engine (a
//! sidecar today) serves device after device; when it stops answering — a
//! command stuck on a device, a crash — that device ends there, the engine
//! is dropped (a sidecar's process is killed with it), and the next device
//! gets a fresh one, so one bad device never ends the run. Stop ends the
//! device in progress at once and drops its engine, whatever it was waiting on.

use tokio_util::sync::CancellationToken;

use corelens_catalog::Catalog;

use crate::run::{collect_device, DeviceRun, RunOptions, RunSink, Target};
use crate::session::{CollectorSession, StartSession};
use crate::sidecar::{Auth, SidecarLocation};

/// A slot whose engine is the sidecar.
pub type SidecarSlot = SessionSlot<SidecarLocation>;

/// A slot whose engine is the sidecar, or the Rust session engine where
/// the environment chooses it (`engine::EngineLocation`).
pub type EngineSlot = SessionSlot<crate::engine::EngineLocation>;

pub struct SessionSlot<L: StartSession> {
    location: L,
    engine: Option<L::Session>,
    /// A replacement could not be started; the run should end.
    lost: bool,
}

impl<L: StartSession> SessionSlot<L> {
    pub fn new(location: L) -> Self {
        SessionSlot {
            location,
            engine: None,
            lost: false,
        }
    }

    /// With an engine the caller has already started.
    pub fn started(location: L, engine: L::Session) -> Self {
        SessionSlot {
            location,
            engine: Some(engine),
            lost: false,
        }
    }

    /// Whether an engine could not be started: nothing more will be collected.
    pub fn lost(&self) -> bool {
        self.lost
    }

    /// One device. `None` when the run was cancelled while it was in
    /// progress; an engine that could not be started is the device's
    /// failure `sidecar`, with the reason in its log.
    pub async fn collect(
        &mut self,
        catalogs: &[Catalog],
        target: &Target,
        auth: &Auth,
        options: &RunOptions,
        sink: &dyn RunSink,
        cancel: &CancellationToken,
    ) -> Option<DeviceRun> {
        if cancel.is_cancelled() {
            return None;
        }
        if self.engine.is_none() {
            match self.location.start().await {
                Ok(s) => self.engine = Some(s),
                Err(why) => {
                    self.lost = true;
                    let mut run = DeviceRun {
                        host: target.host.clone(),
                        failure: Some("sidecar".into()),
                        ..Default::default()
                    };
                    run.log.push(why);
                    return Some(run);
                }
            }
        }
        let engine = self.engine.as_mut().expect("started above");
        let run = tokio::select! {
            run = collect_device(engine, catalogs, target, auth, options, sink) => Some(run),
            _ = cancel.cancelled() => None,
        };
        match &run {
            // Cancelled mid-device, or the engine stopped answering: it may
            // still be busy with a command, so it is dropped (which kills a
            // sidecar's process) rather than asked anything more.
            None => self.engine = None,
            Some(r) if r.failure.as_deref() == Some("sidecar") => self.engine = None,
            _ => {}
        }
        run
    }

    /// Ask the engine to quit, if one is running.
    pub async fn quit(self) {
        if let Some(s) = self.engine {
            s.quit().await;
        }
    }
}

impl SessionSlot<crate::engine::EngineLocation> {
    /// The engine a device of catalog `os`, reached through `via`, is
    /// collected through on this run: the Rust engine behind a jump server,
    /// whatever its OS's engine.
    pub fn engine_for(&self, os: &str, via: &[crate::run::ViaHop]) -> crate::engine::Kind {
        self.location.choice().for_session(os, via)
    }

    /// A session shadow of one device this slot has just collected: its
    /// commands sent again, in one more session, through the engine that
    /// did not collect it, and each reply compared (`shadow::replay`). Only
    /// after the first session has closed, so the device never has two at
    /// once; with the login `auth` it accepted. `None` when the run was
    /// cancelled meanwhile.
    #[allow(clippy::too_many_arguments)] // the device, how it was reached, and the key
    pub async fn shadow(
        &mut self,
        catalogs: &[Catalog],
        target: &Target,
        auth: &Auth,
        options: &RunOptions,
        primary: &DeviceRun,
        key: &crate::shadow::ShadowKey,
        cancel: &CancellationToken,
    ) -> Option<crate::shadow::DeviceShadow> {
        if cancel.is_cancelled() {
            return None;
        }
        let first = self.engine_for(primary.os.as_deref().unwrap_or("generic"), &target.via);
        let second = first.other();
        if self.engine.is_none() {
            match self.location.start().await {
                Ok(s) => self.engine = Some(s),
                Err(_) => {
                    return Some(crate::shadow::DeviceShadow {
                        host: target.host.clone(),
                        os: primary.os.clone().unwrap_or_default(),
                        primary: first.name().into(),
                        shadow: second.name().into(),
                        failure: Some("engine".into()),
                        ..Default::default()
                    });
                }
            }
        }
        let engine = self.engine.as_mut().expect("started above");
        let found = {
            let mut pinned = engine.pinned(second);
            tokio::select! {
                found = crate::shadow::replay(&mut pinned, catalogs, target, auth, options, primary, key) => Some(found),
                _ = cancel.cancelled() => None,
            }
        };
        match found {
            None => {
                self.engine = None;
                None
            }
            Some(mut found) => {
                // An engine that stopped answering may still be busy; the
                // next device gets fresh ones.
                if found.failure.as_deref() == Some("engine") {
                    self.engine = None;
                }
                found.primary = first.name().into();
                found.shadow = second.name().into();
                Some(found)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{EngineLocation, Kind};
    use crate::run::ViaHop;
    use std::path::PathBuf;

    /// A device behind a jump server was collected through the Rust engine
    /// whatever its OS's engine, so that is the engine the slot names for it:
    /// the log line says so, and a comparison repeats it through the other.
    #[test]
    fn a_device_behind_a_jump_server_is_named_as_the_rust_engine_s() {
        let sidecar = SidecarLocation {
            python: PathBuf::from("/nonexistent/python"),
            cwd: PathBuf::from("/nonexistent"),
            templates_dir: PathBuf::from("/nonexistent"),
        };
        let slot = SessionSlot::new(EngineLocation::choosing(sidecar, false));
        let jump = ViaHop::jump_server(
            "192.0.2.5",
            22,
            None,
            Auth {
                username: "jumper".into(),
                password: "jump-fixture".into(),
                enable: None,
                private_key: None,
            },
        );
        assert_eq!(slot.engine_for("cisco_ios", &[]), Kind::Sidecar);
        assert_eq!(slot.engine_for("cisco_ios", &[jump]), Kind::Rust);
    }
}
