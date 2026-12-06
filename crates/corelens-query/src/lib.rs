//! Questions asked of a collection run, answered from the rows it holds.
//!
//! A collection run keeps what each device said in typed tables
//! (`interface`, `trunk`, `vlan`, `neighbor`, …), one row per fact, each
//! with the command it came from and when the reply arrived. Diagnose's
//! analyses across devices read tables of their own, in the field names the
//! diagnose playbooks give them (`switchport`, `vlans`, `neighbors`, …).
//! [`adapt`] reads the first as the second, so the same analyses run over a
//! collection run without being written twice, and [`analyse`] says of each
//! analysis whether the run held what it reads: one whose tables the run did
//! not hold is "not available over this run", never passed.
//!
//! [`queries`] are the named questions asked of a run (where a MAC was
//! seen, the ports in a VLAN, who routes an address, ...), each fact cited
//! by device, command and time ([`cite`]) and each empty table said why.
//!
//! No Tauri, no SQLite, no network: the caller reads the run's rows (the
//! topology builder's input) and its links, and hands them in.

pub mod adapt;
pub mod cite;
pub mod queries;

pub use adapt::{
    adapt, analyse, device_name, Adapted, Analysed, Outcome, Source, State, DIAGRAM,
    NEEDS_PREVIOUS, NOT_KEPT, TABLE_MAP,
};
pub use queries::{ask, Answer, Fact, Gap, Query, Run, QUERIES};
