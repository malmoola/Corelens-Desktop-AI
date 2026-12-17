//! Where a policy is read from: the registry on Windows, managed
//! preferences on macOS, files on Linux. Each is a [`Source`] giving its
//! layers in order, the machine's first; tests give their own.

use std::collections::BTreeMap;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
use std::path::Path;

/// A value as a layer holds it, before it is checked against its key.
/// The registry holds no booleans, so on Windows one is unused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(windows, allow(dead_code))]
pub enum Raw {
    Str(String),
    Int(i64),
    Bool(bool),
    List(Vec<String>),
    /// Anything else a format can hold (a dictionary, a date, binary data).
    Other(String),
}

impl Raw {
    /// The value as it was written, for a sentence about it.
    pub fn shown(&self) -> String {
        match self {
            Raw::Str(s) => format!("\"{}\"", s.chars().take(80).collect::<String>()),
            Raw::Int(n) => n.to_string(),
            Raw::Bool(b) => b.to_string(),
            Raw::List(l) => format!("[{}]", l.join(", ")),
            Raw::Other(what) => what.clone(),
        }
    }
}

/// One place a policy is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    /// Where, as an administrator would find it.
    pub origin: String,
    /// `Ok(None)`: nothing there. `Err`: something there that cannot be
    /// read at all.
    pub values: Result<Option<BTreeMap<String, Raw>>, String>,
}

/// Where the layers come from.
pub trait Source {
    /// The layers in order, the machine's first.
    fn layers(&self) -> Vec<Layer>;
}

/// This computer's own places.
pub struct SystemSource;

impl Source for SystemSource {
    fn layers(&self) -> Vec<Layer> {
        system_layers()
    }
}

// ------------------------------------------------------------------ JSON

/// A policy.json: one object of keys.
#[cfg(any(target_os = "linux", test))]
pub fn from_json(text: &str) -> Result<BTreeMap<String, Raw>, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("it is not valid JSON: {e}"))?;
    let serde_json::Value::Object(m) = v else {
        return Err("it is not a JSON object of keys".into());
    };
    Ok(m.into_iter()
        .map(|(k, v)| {
            let raw = match v {
                serde_json::Value::String(s) => Raw::Str(s),
                serde_json::Value::Bool(b) => Raw::Bool(b),
                serde_json::Value::Number(n) => match n.as_i64() {
                    Some(n) => Raw::Int(n),
                    None => Raw::Other(n.to_string()),
                },
                serde_json::Value::Array(a) => {
                    let strings: Option<Vec<String>> =
                        a.iter().map(|x| x.as_str().map(str::to_string)).collect();
                    match strings {
                        Some(l) => Raw::List(l),
                        None => Raw::Other("a list that is not all text".into()),
                    }
                }
                serde_json::Value::Null => Raw::Other("null".into()),
                serde_json::Value::Object(_) => Raw::Other("an object".into()),
            };
            (k, raw)
        })
        .collect())
}

/// A file read as a layer: absent is nothing there.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
pub fn file_layer(
    path: &Path,
    parse: impl Fn(&[u8]) -> Result<BTreeMap<String, Raw>, String>,
) -> Layer {
    let values = match std::fs::read(path) {
        Ok(bytes) => parse(&bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    };
    Layer {
        origin: path.display().to_string(),
        values,
    }
}

// ------------------------------------------------------------------ plist

/// A managed preferences plist, XML or binary: one dictionary of keys.
#[cfg(any(target_os = "macos", test))]
pub fn from_plist(bytes: &[u8]) -> Result<BTreeMap<String, Raw>, String> {
    let v = plist::Value::from_reader(std::io::Cursor::new(bytes))
        .map_err(|e| format!("it is not a property list: {e}"))?;
    let Some(d) = v.as_dictionary() else {
        return Err("it is not a dictionary of keys".into());
    };
    Ok(d.iter()
        .map(|(k, v)| {
            let raw = match v {
                plist::Value::String(s) => Raw::Str(s.clone()),
                plist::Value::Boolean(b) => Raw::Bool(*b),
                plist::Value::Integer(n) => match n.as_signed() {
                    Some(n) => Raw::Int(n),
                    None => Raw::Other("a number out of range".into()),
                },
                plist::Value::Array(a) => {
                    let strings: Option<Vec<String>> = a
                        .iter()
                        .map(|x| x.as_string().map(str::to_string))
                        .collect();
                    match strings {
                        Some(l) => Raw::List(l),
                        None => Raw::Other("a list that is not all text".into()),
                    }
                }
                _ => Raw::Other("a value of another kind".into()),
            };
            (k.clone(), raw)
        })
        .collect())
}

// ------------------------------------------------------------------ per OS

#[cfg(target_os = "linux")]
fn system_layers() -> Vec<Layer> {
    let json = |b: &[u8]| from_json(&String::from_utf8_lossy(b));
    let mut layers = vec![file_layer(
        Path::new("/etc/corelens-desktop-ai/policy.json"),
        json,
    )];
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")));
    if let Some(dir) = config {
        layers.push(file_layer(
            &dir.join("corelens-desktop-ai/policy.json"),
            json,
        ));
    }
    layers
}

/// The managed preferences domain: the application's identifier.
#[cfg(any(target_os = "macos", test))]
pub const MAC_DOMAIN: &str = "com.ritajit.corelens-desktop-ai";

#[cfg(target_os = "macos")]
fn system_layers() -> Vec<Layer> {
    let root = Path::new("/Library/Managed Preferences");
    let file = format!("{MAC_DOMAIN}.plist");
    let mut layers = vec![file_layer(&root.join(&file), from_plist)];
    // The account as the system names it: the environment's USER can be
    // set to another name, which would skip the account's own profile.
    let user = crate::mcp::ledger::account_name()
        .filter(|u| !u.is_empty() && !u.contains(['/', '\\']) && u != "." && u != "..");
    if let Some(user) = user {
        layers.push(file_layer(&root.join(user).join(&file), from_plist));
    }
    layers
}

#[cfg(windows)]
fn system_layers() -> Vec<Layer> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    vec![
        registry::layer(HKEY_LOCAL_MACHINE, "HKLM"),
        registry::layer(HKEY_CURRENT_USER, "HKCU"),
    ]
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn system_layers() -> Vec<Layer> {
    Vec::new()
}

/// A `REG_MULTI_SZ` value's UTF-16 units: strings each ended by a NUL,
/// the list ended by an empty one, where it stops.
#[cfg(any(windows, test))]
pub fn multi_sz(units: &[u16]) -> Vec<String> {
    units
        .split(|u| *u == 0)
        .take_while(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// The registry key a Windows policy is written under.
#[cfg_attr(not(windows), allow(dead_code))]
pub const REGISTRY_PATH: &str = r"SOFTWARE\Policies\Ritaj\Corelens Desktop AI";

#[cfg(windows)]
mod registry {
    use super::{Layer, Raw, REGISTRY_PATH};
    use std::collections::BTreeMap;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, KEY_READ, REG_DWORD, REG_MULTI_SZ, REG_SZ,
        RRF_RT_ANY, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// One value of the open key, as `REG_DWORD`, `REG_SZ` or `REG_MULTI_SZ`
    /// (a list); another type, `REG_EXPAND_SZ` among them, is a value of the
    /// wrong kind, and so its key is taken at its strictest.
    fn value(key: HKEY, name: &str) -> Option<Raw> {
        let name_w = wide(name);
        let mut kind = 0u32;
        let mut size = 0u32;
        // SAFETY: the key is open, the name is NUL-terminated, and a null
        // buffer asks only for the size and type.
        let status = unsafe {
            RegGetValueW(
                key,
                std::ptr::null(),
                name_w.as_ptr(),
                RRF_RT_ANY,
                &mut kind,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return None;
        }
        if status != ERROR_SUCCESS {
            return Some(Raw::Other(format!(
                "a value that could not be read (error {status})"
            )));
        }
        if kind != REG_DWORD && kind != REG_SZ && kind != REG_MULTI_SZ {
            return Some(Raw::Other(format!(
                "a registry value of type {kind}, not REG_SZ, REG_MULTI_SZ or REG_DWORD"
            )));
        }
        let mut buf = vec![0u8; size as usize + 2];
        let mut size = buf.len() as u32;
        // SAFETY: the buffer is `size` bytes long and lives past the call.
        let status = unsafe {
            RegGetValueW(
                key,
                std::ptr::null(),
                name_w.as_ptr(),
                RRF_RT_REG_DWORD | RRF_RT_REG_SZ | RRF_RT_REG_MULTI_SZ,
                &mut kind,
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return Some(Raw::Other(format!(
                "a value that could not be read (error {status})"
            )));
        }
        let units = || -> Vec<u16> {
            buf[..size as usize]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect()
        };
        Some(if kind == REG_DWORD {
            let mut n = [0u8; 4];
            n.copy_from_slice(&buf[..4]);
            Raw::Int(i64::from(u32::from_le_bytes(n)))
        } else if kind == REG_MULTI_SZ {
            Raw::List(super::multi_sz(&units()))
        } else {
            let units: Vec<u16> = units().into_iter().take_while(|u| *u != 0).collect();
            Raw::Str(String::from_utf16_lossy(&units))
        })
    }

    pub(super) fn layer(root: HKEY, root_name: &str) -> Layer {
        let origin = format!(r"{root_name}\{REGISTRY_PATH}");
        let path = wide(REGISTRY_PATH);
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: the path is NUL-terminated and `key` receives the handle,
        // closed below.
        let status = unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut key) };
        if status == ERROR_FILE_NOT_FOUND {
            return Layer {
                origin,
                values: Ok(None),
            };
        }
        if status != ERROR_SUCCESS {
            return Layer {
                origin,
                values: Err(format!("the key could not be opened (error {status})")),
            };
        }
        let mut values = BTreeMap::new();
        for name in super::super::KEYS {
            if let Some(v) = value(key, name) {
                values.insert(name.to_string(), v);
            }
        }
        // SAFETY: the key was opened above and is closed once.
        unsafe { RegCloseKey(key) };
        Layer {
            origin,
            values: Ok((!values.is_empty()).then_some(values)),
        }
    }
}
