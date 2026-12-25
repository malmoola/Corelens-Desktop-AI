//! A run's session engine, kept across its devices. One engine serves
//! device after device; when it stops answering, that device ends there,
//! the engine is dropped, and the next device gets a fresh one, so one bad
//! device never ends the run. Stop ends the device in progress at once and
//! drops its engine, whatever it was waiting on; what the device had
//! answered by then is handed back.

use tokio_util::sync::CancellationToken;

use corelens_catalog::Catalog;

use crate::run::{collect_device_into, DeviceRun, RunOptions, RunSink, Target};
use crate::rust_session::RustStart;
use crate::session::{Auth, CollectorSession, StartSession, ENGINE_FAILED};

/// The failure a device ends with when the run was stopped while it was
/// being read: no fault of the device's. What it had answered by then is
/// kept, and its tables are partial.
pub const STOPPED: &str = "stopped";

/// A slot whose engine is the Rust session engine.
pub type EngineSlot = SessionSlot<RustStart>;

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

    /// One device. `None` when the run had been stopped before the device
    /// was begun: nothing was sent to it. A device the run was stopped on
    /// part-way is handed back with what it had answered by then and the
    /// failure [`STOPPED`]; an engine that could not be started is the
    /// device's failure [`ENGINE_FAILED`], with the reason in its log.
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
                        failure: Some(ENGINE_FAILED.into()),
                        ..Default::default()
                    };
                    run.log.push(why);
                    return Some(run);
                }
            }
        }
        let engine = self.engine.as_mut().expect("started above");
        // The device's run is kept here, outside the reading of it, so
        // that Stop ends the reading at once and loses nothing it had got.
        let mut run = DeviceRun {
            host: target.host.clone(),
            ..Default::default()
        };
        let finished = tokio::select! {
            // A device that has just finished is finished, whatever Stop says.
            biased;
            _ = collect_device_into(engine, catalogs, target, auth, options, sink, &mut run) => true,
            _ = cancel.cancelled() => false,
        };
        if !finished {
            // A reading that had already ended in a failure of its own
            // keeps that failure.
            if run.failure.is_none() {
                run.failure = Some(STOPPED.into());
            }
            run.log.push(
                if run.answered() {
                    "the run was stopped while this device was being read; what it had answered by then is kept"
                } else {
                    "the run was stopped before this device had answered anything"
                }
                .into(),
            );
        }
        // Stopped mid-device, or the engine stopped answering: it may
        // still be busy with a command, so it is dropped rather than asked
        // anything more.
        if !finished || run.failure.as_deref() == Some(ENGINE_FAILED) {
            self.engine = None;
        }
        Some(run)
    }

    /// Ask the engine to quit, if one is running.
    pub async fn quit(self) {
        if let Some(s) = self.engine {
            s.quit().await;
        }
    }
}
