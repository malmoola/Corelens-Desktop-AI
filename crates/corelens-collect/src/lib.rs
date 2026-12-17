//! The catalog-driven collector.
//!
//! For one device: open a session (`session::CollectorSession`, which the
//! sidecar implements) behind the read-only guard (`session::guarded_run`),
//! find out what it is (`fingerprint`), what it can do (`capabilities`), build the plan
//! (`corelens-catalog`), run it light-first with every command optional
//! (`run`), scrub what must never be kept (`scrub`), and normalise the rows
//! into the discovery tables (`tables`). Vendors with an API are read by
//! `api` in Rust, never through the sidecar. Nothing here touches SQLite
//! or Tauri: `src-tauri` persists what this returns.

pub mod api;
pub mod capabilities;
pub mod collector;
pub mod engine;
pub mod fingerprint;
pub mod follow;
pub mod live;
pub mod pace;
pub mod pool;
mod pyjson;
pub mod readers;
pub mod reply;
pub mod run;
pub mod rust_session;
pub mod scrub;
pub mod session;
pub mod shadow;
pub mod sidecar;
pub mod tables;

pub use run::{collect_device, CommandOutcome, DeviceRun, RunOptions, RunSink, Target};
pub use session::{guarded_run, CollectorSession};
pub use sidecar::{Auth, Sidecar, SidecarError, SidecarLocation};
