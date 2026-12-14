//! Connected devices: everything plugged into the switches, not the switches.
//!
//! What a collection run read from each switch (where a MAC was learned, the
//! address it answered for, what it said over CDP or LLDP, the power its
//! port gives it, how the port authenticated it, the DHCP host name and
//! vendor class the switch saw) comes in as [`Facts`], one per device; what
//! comes out is a [`ConnectedDevice`]: a name and where it came from, the
//! kind of device it most likely is with a confidence and the evidence for
//! it, and what an 802.1X or MAB rollout would do with it.
//!
//! Nothing here asks a device or the network anything. The profile is a set
//! of rules over what was already collected, so the same facts give the same
//! answer every time, and every answer says why.

pub mod model;
pub mod port_config;
pub mod profile;
pub mod workbook;
pub mod xlsx;

pub use model::{Auth, ConnectedDevice, Facts, Neighbour, PortConfig, PortRow, Power, Status};
pub use profile::{profile, Confidence, Kind, Profile};
pub use workbook::{sheets, WorkbookOptions};
