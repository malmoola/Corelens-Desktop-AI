//! The identifiers a computer is known by, read so that a licence can be
//! tied to one computer.
//!
//! - **Windows:** `MachineGuid` under
//!   `HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Cryptography`, read through the
//!   registry's 64-bit view, so a 32-bit build reads the same value as a
//!   64-bit one rather than a redirected copy; and with it the system UUID
//!   from the firmware's SMBIOS table, read through
//!   `GetSystemFirmwareTable`, which needs no administrator. `MachineGuid` is
//!   set when Windows is installed and an administrator can set it to
//!   another computer's value; the firmware's UUID belongs to the hardware
//!   and no registry edit or restored disk image brings it along. A firmware
//!   that gives no UUID, or one that is all zeros or all ones, leaves
//!   `MachineGuid` alone.
//! - **macOS:** `IOPlatformUUID` of the `IOPlatformExpertDevice` in IOKit's
//!   registry, the value `ioreg -rd1 -c IOPlatformExpertDevice` prints and
//!   System Information calls the Hardware UUID, read through IOKit directly
//!   with no process started. It belongs to the Mac's logic board, so a
//!   reinstalled or erased Mac keeps it.
//! - **Linux and other systems:** `/etc/machine-id`, then
//!   `/var/lib/dbus/machine-id`. Each is set when the system is installed; a
//!   system installed again gets a new one. The firmware's UUID is readable
//!   only by root there, so it is not used: the code would then depend on
//!   who started the program. Root can write another computer's value into
//!   `/etc/machine-id`, and a disk image restored or a virtual machine cloned
//!   without its identifier reset keeps it; an offline check cannot tell
//!   either from the computer it was made on. Where `/etc/machine-id` is
//!   made afresh at each start (a read-only or stateless root, with
//!   systemd's identifier in `/run` bound over the empty file), it is not
//!   used, since a code made from it would not survive a restart.
//!
//! Nothing else stands in when none can be read: the host name, a network
//! card's address or a disk's serial number change, or say who and where a
//! computer is, so the answer is then that no identifier was found, why,
//! and how one is made where the system allows it.
//!
//! The identifiers themselves never leave this computer: the licence's
//! request code is a one-way hash of them.
//!
//! `examples/machine_check.rs` prints what is read here and checks licences
//! against it. The Windows reader can be run from Linux under Wine: build
//! with `--target x86_64-pc-windows-gnu` (the target and mingw-w64
//! installed) and run the `.exe` with `wine64`, or run the tests with
//! `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine64`. Wine keeps a
//! `MachineGuid` in its prefix's registry and answers the firmware call
//! with a system UUID made from the Linux system's machine identifier, or
//! with none where that cannot be read; both paths can be tried that way.

/// The identifier this computer is known by (see the crate's notes), or why
/// it could not be read.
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

/// The system identifier with the firmware's UUID joined to it, when the
/// firmware gives one.
pub fn with_firmware(os_id: &str, firmware_uuid: Option<&str>) -> String {
    match firmware_uuid {
        Some(uuid) => format!("{os_id}\nfirmware {uuid}"),
        None => os_id.to_string(),
    }
}

/// The system UUID in the data `GetSystemFirmwareTable('RSMB')` gives:
/// four bytes of version, the table's length as a little-endian `u32`,
/// then the SMBIOS structure table.
pub fn smbios_firmware_uuid(raw: &[u8]) -> Option<String> {
    let length = u32::from_le_bytes(raw.get(4..8)?.try_into().ok()?) as usize;
    smbios_system_uuid(raw.get(8..8usize.checked_add(length)?)?)
}

/// The UUID of the system information structure (type 1) in an SMBIOS
/// structure table, as 32 lower-case hex digits in the order the table
/// stores them; none where there is no such structure, the table is cut
/// short, or the UUID is all zeros (not present) or all ones (not set).
pub fn smbios_system_uuid(table: &[u8]) -> Option<String> {
    const SYSTEM_INFORMATION: u8 = 1;
    const END_OF_TABLE: u8 = 127;
    let mut at = 0usize;
    while at + 4 <= table.len() {
        let kind = table[at];
        let length = usize::from(table[at + 1]);
        if length < 4 || at + length > table.len() {
            return None;
        }
        if kind == SYSTEM_INFORMATION {
            // The UUID is at offset 8, in structures of SMBIOS 2.1 and later.
            let uuid = table.get(at + 8..at + 24).filter(|_| length >= 0x19)?;
            if uuid.iter().all(|&b| b == 0) || uuid.iter().all(|&b| b == 0xff) {
                return None;
            }
            return Some(uuid.iter().map(|b| format!("{b:02x}")).collect());
        }
        if kind == END_OF_TABLE {
            return None;
        }
        // The strings after the formatted area end in a double NUL.
        let strings = at + length;
        let end = table.get(strings..)?.windows(2).position(|w| w == [0, 0])?;
        at = strings + end + 2;
    }
    None
}

/// Whether `/proc/self/mountinfo` shows `/etc/machine-id` as a file bound
/// from a memory file system: systemd's identifier made at this start,
/// because the one on disk is empty or cannot be written.
pub fn machine_id_is_transient(mountinfo: &str) -> bool {
    mountinfo.lines().any(|line| {
        let Some((mount, source)) = line.split_once(" - ") else {
            return false;
        };
        let at_machine_id = mount.split(' ').nth(4) == Some("/etc/machine-id");
        let fs = source.split(' ').next().unwrap_or("");
        at_machine_id && matches!(fs, "tmpfs" | "ramfs")
    })
}

/// How an identifier is made on Linux, for a computer that has none.
const LINUX_REMEDY: &str = "Running systemd-machine-id-setup as root, or dbus-uuidgen --ensure where there is no systemd, writes one.";

/// Linux's identifier: refused when it is made afresh at each start
/// (`mountinfo` is `/proc/self/mountinfo`, if it could be read), otherwise
/// the first of `paths` that holds one, and with the reason how to make one.
pub fn read_linux(paths: &[&std::path::Path], mountinfo: Option<&str>) -> Result<String, String> {
    if mountinfo.is_some_and(machine_id_is_transient) {
        return Err("/etc/machine-id is made afresh at each start on this computer, because it is not kept on disk, so a request code made from it would not survive the next restart. Running systemd-machine-id-setup --commit as root keeps the current one.".into());
    }
    read_first(paths).map_err(|why| format!("{why}. {LINUX_REMEDY}"))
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
        let value = key
            .get_string("MachineGuid")
            .map_err(|e| format!("{SOURCE} cannot be read ({e})"))?;
        let guid = super::plausible(&value, SOURCE)?;
        Ok(super::with_firmware(&guid, firmware_uuid().as_deref()))
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemFirmwareTable(
            provider: u32,
            id: u32,
            buffer: *mut core::ffi::c_void,
            size: u32,
        ) -> u32;
    }

    /// The raw SMBIOS data's provider, 'RSMB'.
    const RSMB: u32 = u32::from_be_bytes(*b"RSMB");
    /// Far more than any firmware's SMBIOS table.
    const LARGEST: u32 = 1 << 20;

    /// The firmware's system UUID, if it gives one.
    fn firmware_uuid() -> Option<String> {
        // SAFETY: a null buffer of size 0 asks only for the size needed; the
        // second call writes at most `size` bytes into a buffer of that size.
        let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
        if size == 0 || size > LARGEST {
            return None;
        }
        let mut raw = vec![0u8; size as usize];
        let got = unsafe { GetSystemFirmwareTable(RSMB, 0, raw.as_mut_ptr().cast(), size) };
        if got == 0 || got > size {
            return None;
        }
        raw.truncate(got as usize);
        super::smbios_firmware_uuid(&raw)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, CStr};

    use core_foundation_sys::base::{
        kCFAllocatorDefault, CFGetTypeID, CFIndex, CFRelease, CFTypeRef,
    };
    use core_foundation_sys::string::{
        kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringGetCString, CFStringGetTypeID,
        CFStringRef,
    };
    use io_kit_sys::{
        IOObjectRelease, IORegistryEntryCreateCFProperty, IOServiceGetMatchingService,
        IOServiceMatching,
    };

    const SOURCE: &str = "IOKit's IOPlatformUUID";

    pub fn read() -> Result<String, String> {
        // SAFETY: each call is IOKit's or Core Foundation's documented use:
        // the matching dictionary is consumed by IOServiceGetMatchingService,
        // and every object created here is released once, on every path.
        unsafe {
            // Port 0 is the default main port on every macOS version.
            let service = IOServiceGetMatchingService(
                0,
                IOServiceMatching(c"IOPlatformExpertDevice".as_ptr()),
            );
            if service == 0 {
                return Err(format!(
                    "{SOURCE} cannot be read (no IOPlatformExpertDevice)"
                ));
            }
            let name = b"IOPlatformUUID";
            let key: CFStringRef = CFStringCreateWithBytes(
                kCFAllocatorDefault,
                name.as_ptr(),
                name.len() as CFIndex,
                kCFStringEncodingUTF8,
                0,
            );
            if key.is_null() {
                IOObjectRelease(service);
                return Err(format!("{SOURCE} cannot be read (no memory for its name)"));
            }
            let value: CFTypeRef =
                IORegistryEntryCreateCFProperty(service, key, kCFAllocatorDefault, 0);
            CFRelease(key as CFTypeRef);
            IOObjectRelease(service);
            if value.is_null() {
                return Err(format!("{SOURCE} cannot be read (the property is missing)"));
            }
            let mut buffer = [0 as c_char; 128];
            let text = if CFGetTypeID(value) == CFStringGetTypeID()
                && CFStringGetCString(
                    value as CFStringRef,
                    buffer.as_mut_ptr(),
                    buffer.len() as CFIndex,
                    kCFStringEncodingUTF8,
                ) != 0
            {
                Some(
                    CStr::from_ptr(buffer.as_ptr())
                        .to_string_lossy()
                        .into_owned(),
                )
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
        let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").ok();
        super::read_linux(
            &[
                Path::new("/etc/machine-id"),
                Path::new("/var/lib/dbus/machine-id"),
            ],
            mountinfo.as_deref(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_and_empty_values_are_no_identifier() {
        assert_eq!(
            plausible(" 0f1e2d3c4b5a69788796a5b4c3d2e1f0\n", "x").unwrap(),
            "0f1e2d3c4b5a69788796a5b4c3d2e1f0"
        );
        assert_eq!(
            plausible("A1B2C3D4-0000-1111-2222-333344445555\0", "x").unwrap(),
            "A1B2C3D4-0000-1111-2222-333344445555"
        );
        assert!(plausible("", "x").unwrap_err().contains("empty"));
        assert!(plausible(" \n", "x").unwrap_err().contains("empty"));
        assert!(plausible("uninitialized\n", "x")
            .unwrap_err()
            .contains("not been set"));
        assert!(plausible("00000000-0000-0000-0000-000000000000", "x")
            .unwrap_err()
            .contains("all zeros"));
        assert!(plausible(&"a".repeat(200), "x")
            .unwrap_err()
            .contains("longer"));
        assert!(plausible("ab\u{7}cd", "x").unwrap_err().contains("control"));
    }

    #[test]
    fn the_first_readable_file_is_used_and_otherwise_each_reason_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("machine-id");
        let second = dir.path().join("dbus-machine-id");
        std::fs::write(&second, "00112233445566778899aabbccddeeff\n").unwrap();
        // The first is missing: the second is read.
        assert_eq!(
            read_first(&[&first, &second]).unwrap(),
            "00112233445566778899aabbccddeeff"
        );
        // The first is a placeholder: still the second.
        std::fs::write(&first, "uninitialized\n").unwrap();
        assert_eq!(
            read_first(&[&first, &second]).unwrap(),
            "00112233445566778899aabbccddeeff"
        );
        // The first holds an identifier: it wins.
        std::fs::write(&first, "ffeeddccbbaa99887766554433221100\n").unwrap();
        assert_eq!(
            read_first(&[&first, &second]).unwrap(),
            "ffeeddccbbaa99887766554433221100"
        );
        // Neither: both reasons, and nothing made up in their place.
        std::fs::write(&first, "").unwrap();
        std::fs::remove_file(&second).unwrap();
        let why = read_first(&[&first, &second]).unwrap_err();
        assert!(
            why.contains("is empty") && why.contains("cannot be read"),
            "{why}"
        );
    }

    /// One SMBIOS structure: its header, the formatted area after it and
    /// its strings, ending in the double NUL every structure ends with.
    fn structure(kind: u8, handle: u16, body: &[u8], strings: &[&str]) -> Vec<u8> {
        let mut s = vec![kind, (4 + body.len()) as u8];
        s.extend_from_slice(&handle.to_le_bytes());
        s.extend_from_slice(body);
        if strings.is_empty() {
            s.extend_from_slice(&[0, 0]);
        } else {
            for text in strings {
                s.extend_from_slice(text.as_bytes());
                s.push(0);
            }
            s.push(0);
        }
        s
    }

    /// A system information structure (type 1) with `uuid` at offset 8.
    fn system_information(uuid: [u8; 16]) -> Vec<u8> {
        // Manufacturer, product, version and serial as string numbers 1-4,
        // then the UUID, the wake-up type, SKU and family.
        let mut body = vec![1, 2, 3, 4];
        body.extend_from_slice(&uuid);
        body.extend_from_slice(&[6, 5, 6]);
        structure(
            1,
            1,
            &body,
            &[
                "Example Maker",
                "Example Model",
                "1.0",
                "EXAMPLE-SERIAL",
                "SKU",
                "Family",
            ],
        )
    }

    /// The data GetSystemFirmwareTable gives for 'RSMB': four bytes of
    /// version, the table's length, then the table.
    fn firmware(table: &[u8]) -> Vec<u8> {
        let mut raw = vec![0, 3, 4, 0];
        raw.extend_from_slice(&(table.len() as u32).to_le_bytes());
        raw.extend_from_slice(table);
        raw
    }

    const UUID: [u8; 16] = [
        0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd,
        0xef,
    ];

    #[test]
    fn the_firmwares_system_uuid_is_found_past_the_structures_before_it() {
        let mut table = structure(
            0,
            0,
            &[1, 2, 0, 0xf0, 3, 0x80, 0, 0, 0, 0, 0, 0, 0, 0],
            &["Example BIOS", "1.0", "01/01/2026"],
        );
        table.extend(system_information(UUID));
        table.extend(structure(127, 2, &[], &[]));
        assert_eq!(
            smbios_firmware_uuid(&firmware(&table)).as_deref(),
            Some("1032547698badcfe0123456789abcdef")
        );
        // The table alone, without the firmware call's header, reads the same.
        assert_eq!(
            smbios_system_uuid(&table).as_deref(),
            Some("1032547698badcfe0123456789abcdef")
        );
    }

    #[test]
    fn a_firmware_uuid_that_is_not_set_or_a_table_cut_short_is_none() {
        for blank in [[0u8; 16], [0xff; 16]] {
            let mut table = system_information(blank);
            table.extend(structure(127, 2, &[], &[]));
            assert_eq!(smbios_firmware_uuid(&firmware(&table)), None, "{blank:?}");
        }
        let whole = system_information(UUID);
        // Cut inside the UUID, inside its strings, or a length past the end.
        assert_eq!(smbios_system_uuid(&whole[..12]), None);
        let no_system = structure(0, 0, &[1, 2, 0, 0xf0], &["Example BIOS"]);
        assert_eq!(smbios_system_uuid(&no_system[..no_system.len() - 1]), None);
        let mut lying = firmware(&whole);
        lying[4..8].copy_from_slice(&1000u32.to_le_bytes());
        assert_eq!(smbios_firmware_uuid(&lying), None);
        assert_eq!(smbios_firmware_uuid(&[0, 3]), None);
        // A structure that claims fewer bytes than its own header.
        assert_eq!(smbios_system_uuid(&[1, 2, 0, 0, 0, 0]), None);
    }

    #[test]
    fn the_same_system_identifier_on_other_hardware_is_another_computer() {
        // A MachineGuid copied into another computer's registry, or a disk
        // image restored onto new hardware, brings the identifier but not
        // the firmware's UUID, so the two are not the same computer.
        let guid = "6f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";
        let here = with_firmware(guid, Some("1032547698badcfe0123456789abcdef"));
        let there = with_firmware(guid, Some("00112233445566778899aabbccddeeff"));
        assert_ne!(here, there);
        assert_eq!(
            here,
            with_firmware(guid, Some("1032547698badcfe0123456789abcdef"))
        );
        // Where the firmware gives no UUID, the system identifier alone.
        assert_eq!(with_firmware(guid, None), guid);
    }

    /// `/proc/self/mountinfo` of a system whose root is read-only, with the
    /// identifier systemd made at this start in /run bound over the empty
    /// one on disk.
    const TRANSIENT: &str = "\
22 1 8:1 / / ro,relatime shared:1 - ext4 /dev/sda1 ro
25 22 0:22 / /run rw,nosuid,nodev shared:5 - tmpfs tmpfs rw,mode=755
31 22 0:22 /machine-id /etc/machine-id ro,relatime shared:5 - tmpfs tmpfs rw,mode=755
";
    /// A sandbox or container that is given the host's own identifier,
    /// bound from the host's disk: kept, so it is used.
    const BOUND_FROM_DISK: &str = "\
40 1 0:40 / / rw - overlay overlay rw
41 40 8:1 /etc/machine-id /etc/machine-id ro,nosuid,nodev - ext4 /dev/sda1 rw
";
    const PLAIN: &str = "22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n";

    #[test]
    fn an_identifier_made_afresh_at_each_start_is_not_used_and_says_how_to_keep_one() {
        assert!(machine_id_is_transient(TRANSIENT));
        assert!(!machine_id_is_transient(BOUND_FROM_DISK));
        assert!(!machine_id_is_transient(PLAIN));
        assert!(!machine_id_is_transient(""));
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("machine-id");
        std::fs::write(&first, "ffeeddccbbaa99887766554433221100\n").unwrap();
        // The value reads as an identifier, but it will be another one after
        // the next restart: no request code is made from it.
        let why = read_linux(&[&first], Some(TRANSIENT)).unwrap_err();
        assert!(
            why.contains("made afresh") && why.contains("systemd-machine-id-setup --commit"),
            "{why}"
        );
        assert_eq!(
            read_linux(&[&first], Some(BOUND_FROM_DISK)).unwrap(),
            "ffeeddccbbaa99887766554433221100"
        );
        assert_eq!(
            read_linux(&[&first], Some(PLAIN)).unwrap(),
            "ffeeddccbbaa99887766554433221100"
        );
        // Where mountinfo cannot be read, the identifier is used as it is.
        assert_eq!(
            read_linux(&[&first], None).unwrap(),
            "ffeeddccbbaa99887766554433221100"
        );
    }

    /// The registry and the firmware of the computer the test runs on: an
    /// identifier is read, it is the same when read again, and the first
    /// line is `MachineGuid` in its registry form.
    #[cfg(windows)]
    #[test]
    fn this_windows_computer_reads_the_same_identifier_twice() {
        let first = os_machine_id().expect("MachineGuid is readable");
        assert_eq!(os_machine_id().unwrap(), first);
        let guid = first.lines().next().unwrap();
        assert_eq!(guid.len(), 36, "{guid}");
        assert_eq!(guid.matches('-').count(), 4, "{guid}");
        if let Some(firmware) = first.lines().nth(1) {
            let uuid = firmware.strip_prefix("firmware ").expect(firmware);
            assert!(
                uuid.len() == 32 && uuid.bytes().all(|b| b.is_ascii_hexdigit()),
                "{uuid}"
            );
        }
    }

    #[test]
    fn no_identifier_says_how_one_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("machine-id");
        let why = read_linux(&[&first], Some(PLAIN)).unwrap_err();
        assert!(why.contains("cannot be read"), "{why}");
        assert!(
            why.contains("systemd-machine-id-setup") && why.contains("dbus-uuidgen --ensure"),
            "{why}"
        );
    }
}
