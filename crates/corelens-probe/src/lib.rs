//! Corelens probe engine.
//!
//! Deliberately free of any Tauri dependency: this crate is the security- and
//! correctness-critical core (target validation, process invocation, threshold
//! state machine, scheduler) and can be tested with plain `cargo test`.

pub mod banner;
pub mod cert;
pub mod certfetch;
pub mod dnsquery;
pub mod engine;
pub mod http;
pub mod icmp;
pub mod icmp_socket;
pub mod icmp_windows;
pub mod localnet;
pub mod names;
pub mod neighbour;
pub mod net;
pub mod oui;
pub mod ports;
#[rustfmt::skip]
mod oui_data;
#[cfg(test)]
mod parser_properties;
pub mod snmpcheck;
pub mod state;
pub mod sweep;
pub mod traceroute;
pub mod types;
pub mod udp;
pub mod validate;

pub use engine::{Engine, EngineEvent, ProbeSnapshot, SessionState, DEFAULT_MAX_CONCURRENCY};
pub use state::ProbeState;
pub use sweep::{
    parse_cidr, parse_subnets, parse_sweepable_cidr, within_any, Cidr, CidrError, SweepEvent,
    SweepHit, SweepOptions,
};
pub use traceroute::{
    run_traceroute, run_traceroute_until, TracerouteHop, TracerouteProbe, TracerouteResult,
};
pub use types::{
    HealthStatus, ObjectKind, Outcome, ProbeConfig, ProbeKind, ProbeResult, StatusTransition,
};
pub use validate::{parse_target, validate_port, Target, ValidationError};
