//! What depends on an object a change touches, read from the newest
//! collection run and cited.
//!
//! A change names the objects it touches on a device (an interface, a
//! VLAN on a trunk, a route, a routing process, an access list, an FHRP
//! group, a bundle, a VRF) and how. `assess` reads the run's rows and links
//! and says, for each object, either what depends on it — every dependent
//! on its device, with the command and the time of the reply it was read
//! from — and which facts the change is expected to move, or why that
//! cannot be said: the platform is not mapped, its catalog never collects
//! the table, the run did not reach the device, or there is no run.
//!
//! What is expected is compared with what moved (`Expected::covers`, over
//! `corelens_topology::diff::fact_diff`'s facts): exact facts by name, and
//! the facts that reconverge by what must still hold — a route still
//! reachable, a spanning tree's root unchanged.
//!
//! `paths` re-traces the flows of interest — those named on the proposal,
//! the project's Diagnose path scopes, the document's check targets — with
//! the touched ports and bundles marked down, and says which flows change
//! or stop, each hop cited.
//!
//! `sweep` takes a device or link failure over the run: the prefixes each
//! device would hold with no way left, and the named flows re-traced and
//! judged, always with the limits of what it can say.
//!
//! `edits` applies a proposed change's lines to the run's rows — an
//! interface shut, a VLAN on a trunk, a static route — builds the model
//! again, and re-traces the flows of interest over both, saying how many
//! lines it could model and never that nothing breaks while one was not.
//!
//! Pure: no SQLite, no Tauri, no network. Nothing here contacts a device.

pub mod dependents;
pub mod edits;
pub mod model;
pub mod paths;
pub mod sweep;

pub use dependents::assess;
pub use model::*;
