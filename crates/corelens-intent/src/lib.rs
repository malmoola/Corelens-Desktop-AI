//! Intent checks over a collection run.
//!
//! An assertion says what the network should be: every trunk's two ends
//! carry the same VLANs, no port runs half duplex, a table holds so many
//! rows that match. Assertions are kept in the project document as
//! versioned JSON ([`Document`]); they are not the crawl's intent rules,
//! which the page keeps judging against a crawl.
//!
//! Each assertion is judged over one run, deterministically and with no
//! model, to [`Verdict::Pass`] with the rows read, [`Verdict::Fail`] with
//! the rows that show each failure, or [`Verdict::Unjudged`] with the
//! reason and the coverage state of every table that was not there: a
//! table asked for and found empty, one that failed, one not asked, or one
//! no command collects on that platform is never taken for "nothing wrong".
//! Every cite names the run, the device, the table and row, the command as
//! sent and when its reply arrived (or, for an import, when it was
//! imported). Verdicts are recomputed on demand, never stored.
//!
//! The path kinds (reachable, isolated, only_through) expand each end to
//! the addresses that stand for it and trace every pair over the run with
//! the path builder, saying which representatives a verdict passed for.
//!
//! No Tauri, no SQLite, no network: the caller reads the run's rows and
//! their coverage and hands them in ([`Run`]).

pub mod eval;
pub mod expand;
pub mod model;
pub mod path;

pub use corelens_path::walk::DownLink;
pub use eval::{evaluate, evaluate_with, Over};
pub use expand::{Endpoint, Representative, Stands, HOSTS_PER_PREFIX};
pub use model::{
    Assertion, AtKind, Check, Cite, Compare, Condition, Count, Coverage, Document, Evaluated,
    Failure, Gap, Match, Run, RunSource, Verdict, KINDS, VERSION,
};
pub use path::{Via, WhatIf};
