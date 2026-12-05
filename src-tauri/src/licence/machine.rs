//! Which computer this is, for the licence: the operating system's own
//! identifier for its installation, hashed into the request code a licence
//! is issued for. Behind a trait so that a test can say which computer it is.

use corelens_licence::MachineCode;

/// Where the operating system's identifier comes from.
pub trait MachineSource: Send + Sync {
    /// The identifier, or why it could not be read.
    fn os_id(&self) -> Result<String, String>;
}

/// This computer: Windows's `MachineGuid`, a Mac's `IOPlatformUUID`, or
/// Linux's `machine-id` (`corelens-machine`).
pub struct ThisComputer;

impl MachineSource for ThisComputer {
    fn os_id(&self) -> Result<String, String> {
        corelens_machine::os_machine_id()
    }
}

/// This computer's request code, or a sentence saying why there is none.
/// Nothing stands in for an identifier that cannot be read.
pub fn binding(source: &dyn MachineSource) -> Result<MachineCode, String> {
    source.os_id().map(|id| MachineCode::from_os_id(&id)).map_err(|why| {
        format!("Corelens could not read this computer's identifier, so it cannot make a request code or check a licence against this computer ({why}).")
    })
}
