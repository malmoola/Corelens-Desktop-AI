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
        SessionSlot { location, engine: None, lost: false }
    }

    /// With an engine the caller has already started.
    pub fn started(location: L, engine: L::Session) -> Self {
        SessionSlot { location, engine: Some(engine), lost: false }
    }

    /// Whether an engine could not be started: nothing more will be collected.
    pub fn lost(&self) -> bool {
        self.lost
    }

    /// One device. `None` when the run was cancelled while it was in
    /// progress; an engine that could not be started is the device's
    /// failure `sidecar`, with the reason in its log.
    pub async fn collect(&mut self, catalogs: &[Catalog], target: &Target, auth: &Auth, options: &RunOptions, sink: &dyn RunSink, cancel: &CancellationToken) -> Option<DeviceRun> {
        if cancel.is_cancelled() {
            return None;
        }
        if self.engine.is_none() {
            match self.location.start().await {
                Ok(s) => self.engine = Some(s),
                Err(why) => {
                    self.lost = true;
                    let mut run = DeviceRun { host: target.host.clone(), failure: Some("sidecar".into()), ..Default::default() };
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
