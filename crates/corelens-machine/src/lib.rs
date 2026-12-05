//! The identifier the operating system keeps for its own installation, read
//! so that a licence can be tied to one computer.
//!
//! - **Windows:** `MachineGuid` under
//!   `HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Cryptography`, read through the
//!   registry's 64-bit view, so a 32-bit build reads the same value as a
//!   64-bit one rather than a redirected copy.
//! - **macOS:** `IOPlatformUUID` of the `IOPlatformExpertDevice` in IOKit's
//!   registry, the value `ioreg -rd1 -c IOPlatformExpertDevice` prints,
//!   read through IOKit directly with no process started.
//! - **Linux and other systems:** `/etc/machine-id`, then
//!   `/var/lib/dbus/machine-id`.
//!
//! Each is set when the system is installed and kept across restarts and
//! updates; a system installed again gets a new one. Nothing else stands in
//! when none can be read: the host name, a network card's address or a
//! disk's serial number change, or say who and where a computer is, so the
//! answer is then that no identifier was found and why.
//!
//! The identifier itself never leaves this computer: the licence's request
//! code is a one-way hash of it.

/// The operating system's identifier for this installation, or why it
/// could not be read.
pub fn os_machine_id() -> Result<String, String> {
    imp::read()
}

/// The identifier as read, trimmed, when it is one: some characters, not
/// overlong, and not a placeholder an image ships before its first start.
pub fn plausible(raw: &str, source: &str) -> Result<String, String> {
    let id = raw.trim().trim_matches('\0').trim();
    if id.is_empty() {
        return Err(format!("{source} is empty"));
    }
    if id.len() > 128 {
        return Err(format!("{source} is longer than an identifier is"));
    }
    if id.eq_ignore_ascii_case("uninitialized") {
        return Err(format!("{source} has not been set yet"));
    }
    if id.chars().all(|c| c == '0' || c == '-') {
        return Err(format!("{source} is all zeros"));
    }
    if id.chars().any(char::is_control) {
        return Err(format!("{source} holds a control character"));
    }
    Ok(id.to_string())
}

/// The first of `paths` that holds a plausible identifier, or why none does.
pub fn read_first(paths: &[&std::path::Path]) -> Result<String, String> {
    let mut why = Vec::new();
    for path in paths {
        match std::fs::read_to_string(path) {
            Ok(text) => match plausible(&text, &path.display().to_string()) {
                Ok(id) => return Ok(id),
                Err(e) => why.push(e),
            },
            Err(e) => why.push(format!("{} cannot be read ({e})", path.display())),
        }
    }
    Err(why.join("; "))
}

#[cfg(windows)]
mod imp {
    /// Opens the key through the 64-bit view of the registry.
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const KEY: &str = r"SOFTWARE\Microsoft\Cryptography";
    const SOURCE: &str = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Cryptography\MachineGuid";

    pub fn read() -> Result<String, String> {
        let key = windows_registry::LOCAL_MACHINE
            .options()
            .read()
            .access(KEY_WOW64_64KEY)
            .open(KEY)
            .map_err(|e| format!("{SOURCE} cannot be read ({e})"))?;
        let value = key.get_string("MachineGuid").map_err(|e| format!("{SOURCE} cannot be read ({e})"))?;
        super::plausible(&value, SOURCE)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, CStr};

    use core_foundation_sys::base::{kCFAllocatorDefault, CFGetTypeID, CFIndex, CFRelease, CFTypeRef};
    use core_foundation_sys::string::{
        kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringGetCString, CFStringGetTypeID, CFStringRef,
    };
    use io_kit_sys::{IOObjectRelease, IORegistryEntryCreateCFProperty, IOServiceGetMatchingService, IOServiceMatching};

    const SOURCE: &str = "IOKit's IOPlatformUUID";

    pub fn read() -> Result<String, String> {
        // SAFETY: each call is IOKit's or Core Foundation's documented use:
        // the matching dictionary is consumed by IOServiceGetMatchingService,
        // and every object created here is released once, on every path.
        unsafe {
            // Port 0 is the default main port on every macOS version.
            let service = IOServiceGetMatchingService(0, IOServiceMatching(c"IOPlatformExpertDevice".as_ptr()));
            if service == 0 {
                return Err(format!("{SOURCE} cannot be read (no IOPlatformExpertDevice)"));
            }
            let name = b"IOPlatformUUID";
            let key: CFStringRef =
                CFStringCreateWithBytes(kCFAllocatorDefault, name.as_ptr(), name.len() as CFIndex, kCFStringEncodingUTF8, 0);
            if key.is_null() {
                IOObjectRelease(service);
                return Err(format!("{SOURCE} cannot be read (no memory for its name)"));
            }
            let value: CFTypeRef = IORegistryEntryCreateCFProperty(service, key, kCFAllocatorDefault, 0);
            CFRelease(key as CFTypeRef);
            IOObjectRelease(service);
            if value.is_null() {
                return Err(format!("{SOURCE} cannot be read (the property is missing)"));
            }
            let mut buffer = [0 as c_char; 128];
            let text = if CFGetTypeID(value) == CFStringGetTypeID()
                && CFStringGetCString(value as CFStringRef, buffer.as_mut_ptr(), buffer.len() as CFIndex, kCFStringEncodingUTF8) != 0
            {
                Some(CStr::from_ptr(buffer.as_ptr()).to_string_lossy().into_owned())
            } else {
                None
            };
            CFRelease(value);
            let text = text.ok_or_else(|| format!("{SOURCE} cannot be read (it is not text)"))?;
            super::plausible(&text, SOURCE)
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use std::path::Path;

    pub fn read() -> Result<String, String> {
        super::read_first(&[Path::new("/etc/machine-id"), Path::new("/var/lib/dbus/machine-id")])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_and_empty_values_are_no_identifier() {
        assert_eq!(plausible(" 0f1e2d3c4b5a69788796a5b4c3d2e1f0\n", "x").unwrap(), "0f1e2d3c4b5a69788796a5b4c3d2e1f0");
        assert_eq!(plausible("A1B2C3D4-0000-1111-2222-333344445555\0", "x").unwrap(), "A1B2C3D4-0000-1111-2222-333344445555");
        assert!(plausible("", "x").unwrap_err().contains("empty"));
        assert!(plausible(" \n", "x").unwrap_err().contains("empty"));
        assert!(plausible("uninitialized\n", "x").unwrap_err().contains("not been set"));
        assert!(plausible("00000000-0000-0000-0000-000000000000", "x").unwrap_err().contains("all zeros"));
        assert!(plausible(&"a".repeat(200), "x").unwrap_err().contains("longer"));
        assert!(plausible("ab\u{7}cd", "x").unwrap_err().contains("control"));
    }

    #[test]
    fn the_first_readable_file_is_used_and_otherwise_each_reason_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("machine-id");
        let second = dir.path().join("dbus-machine-id");
        std::fs::write(&second, "00112233445566778899aabbccddeeff\n").unwrap();
        // The first is missing: the second is read.
        assert_eq!(read_first(&[&first, &second]).unwrap(), "00112233445566778899aabbccddeeff");
        // The first is a placeholder: still the second.
        std::fs::write(&first, "uninitialized\n").unwrap();
        assert_eq!(read_first(&[&first, &second]).unwrap(), "00112233445566778899aabbccddeeff");
        // The first holds an identifier: it wins.
        std::fs::write(&first, "ffeeddccbbaa99887766554433221100\n").unwrap();
        assert_eq!(read_first(&[&first, &second]).unwrap(), "ffeeddccbbaa99887766554433221100");
        // Neither: both reasons, and nothing made up in their place.
        std::fs::write(&first, "").unwrap();
        std::fs::remove_file(&second).unwrap();
        let why = read_first(&[&first, &second]).unwrap_err();
        assert!(why.contains("is empty") && why.contains("cannot be read"), "{why}");
    }
}
