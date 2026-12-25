//! The catalog-driven collector.
//!
//! For one device: open a session (`session::CollectorSession`, which the
//! Rust session engine in `rust_session` implements) behind the read-only
//! guard (`session::guarded_run`), find out what it is (`fingerprint`),
//! what it can do (`capabilities`), build the plan (`corelens-catalog`), run
//! it light-first with every command optional (`run`), scrub what must
//! never be kept (`scrub`), and normalise the rows into the discovery
//! tables (`tables`). Vendors with an API are read by `api`, never through
//! a session. Nothing here touches SQLite or Tauri: `src-tauri` persists
//! what this returns.

pub mod api;
pub mod capabilities;
pub mod collector;
pub mod failure;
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
pub mod tables;
pub mod unread;

pub use run::{collect_device, CommandOutcome, DeviceRun, RunOptions, RunSink, Target};
pub use session::{guarded_run, Auth, CollectorSession, Reply, SessionError};
