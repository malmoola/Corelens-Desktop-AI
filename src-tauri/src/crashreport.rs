//! A crash report: `crash/<time>.txt` in the data folder, written by the
//! panic hook (`applog::install_panic_hook`) for every panic, a failed
//! start included — the database that will not open and the window that
//! cannot be built both end in an `expect` on the main thread, after the
//! hook is in place.
//!
//! The report stays on this computer. Nothing here sends it anywhere; a
//! person who wants it read passes it on by hand.
//!
//! **What it holds.** The version and the system; the thread,
//! where the panic happened and its message; the call stack as offsets
//! into each module (symbol names and lines where the build still has
//! them); and the last log lines this process wrote.
//!
//! **What it does not.** Every part passes the log's scrub, so no secret
//! this process holds and no secret shape. A panic message is the one part
//! that can quote what a device said (an error's text, printed in quotes),
//! so quoted text in it is left out and addresses in it are masked. Source
//! paths are cut to the crate's own path, and any home folder left in the
//! text is replaced with `~`, so neither the build machine's account nor
//! this computer's appears.
//!
//! **Bounded.** The newest [`KEPT`] reports are kept.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use serde::Serialize;

/// The folder under the data folder.
pub const FOLDER: &str = "crash";
/// How many reports are kept, the newest.
pub const KEPT: usize = 20;
/// What stands where an address was.
pub const ADDRESS: &str = "<address>";
/// How many call-stack frames a report lists.
const FRAMES: usize = 64;
/// How many log lines a report carries.
pub const LOG_LINES: usize = 200;

fn folder() -> &'static Mutex<Option<PathBuf>> {
    static F: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(None))
}

/// Reports go to `data_dir/crash` from now on.
pub fn set_data_dir(data_dir: &Path) {
    if let Ok(mut f) = folder().lock() {
        *f = Some(data_dir.join(FOLDER));
    }
}

/// Where reports are written, once [`set_data_dir`] has run.
pub fn dir() -> Option<PathBuf> {
    folder().try_lock().ok().and_then(|f| f.clone())
}

thread_local! {
    /// Set while this thread is writing a report, so that a panic inside
    /// the writing does not start another.
    static WRITING: Cell<bool> = const { Cell::new(false) };
}

/// What the hook knows about a panic.
pub struct Panic<'a> {
    pub thread: &'a str,
    /// `file:line:column`, the file as the compiler recorded it.
    pub file: Option<&'a str>,
    pub line: u32,
    pub column: u32,
    pub message: &'a str,
}

/// Writes the report for a panic and returns where it went. `None` when
/// no folder is set, the folder cannot be written, or this thread is
/// already writing one.
pub fn on_panic(panic: &Panic) -> Option<PathBuf> {
    if WRITING.with(|w| w.replace(true)) {
        return None;
    }
    let written = (|| {
        let dir = dir()?;
        let frames = frames();
        let lines = crate::applog::recent_lines();
        let text = compose(panic, &frames, &lines, now_ms());
        write_report(&dir, &text, now_ms()).ok()
    })();
    WRITING.with(|w| w.set(false));
    written
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The report's text, every part made safe to keep.
pub fn compose(panic: &Panic, frames: &[String], log_lines: &[String], at_ms: i64) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Corelens Desktop AI crash report");
    let _ = writeln!(
        out,
        "Written {}. It stays on this computer; Corelens sends it nowhere.",
        crate::mcp::audit_time(at_ms)
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "Version: {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(
        out,
        "System: {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "Thread: {}", panic.thread);
    let _ = writeln!(out, "At: {}", location(panic));
    let _ = writeln!(out, "Message: {}", said(panic.message));
    let _ = writeln!(out);
    let _ = writeln!(out, "Call stack (module+offset):");
    if frames.is_empty() {
        let _ = writeln!(out, "  (none could be read)");
    }
    for f in frames {
        let _ = writeln!(out, "  {f}");
    }
    let _ = writeln!(out);
    let shown = &log_lines[log_lines.len().saturating_sub(LOG_LINES)..];
    let _ = writeln!(out, "Last log lines ({}):", shown.len());
    for l in shown {
        let _ = writeln!(out, "  {l}");
    }
    homeless(&crate::applog::scrub(&out))
}

/// Where the panic happened, the path cut.
pub fn location(panic: &Panic) -> String {
    match panic.file {
        Some(f) => format!("{}:{}:{}", cut_path(f), panic.line, panic.column),
        None => "unknown".into(),
    }
}

/// A panic message made safe to keep: text it quotes (an error's text,
/// which can be what a device sent) left out, and addresses masked, after
/// the log's scrub.
pub fn said(message: &str) -> String {
    static QUOTED: OnceLock<Regex> = OnceLock::new();
    let quoted = QUOTED.get_or_init(|| Regex::new(r#""(?:[^"\\]|\\.)*""#).unwrap());
    let out = crate::applog::scrub(message);
    let out = quoted.replace_all(&out, "\"…\"").into_owned();
    homeless(&mask_addresses(&out))
}

/// IPv4 and IPv6 addresses (with a prefix length or not, an IPv4 one with
/// its port or not) and MAC addresses replaced with [`ADDRESS`]. A
/// candidate is a run of hex digits, colons and dots standing on its own,
/// and is masked only when it parses as an address, so a version number, a
/// time or `std::io::Error` stays as it is. The diagnostic bundle masks
/// with this too.
pub fn mask_addresses(text: &str) -> String {
    mask_with(text, &mut |_, _| ADDRESS.to_string())
}

/// What [`mask_with`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    Mac,
    /// An IPv4 or IPv6 address, with its prefix length where it had one.
    Ip,
}

/// Every address [`mask_addresses`] would mask, replaced with what
/// `replace` returns for it instead.
pub fn mask_with(text: &str, replace: &mut dyn FnMut(Found, &str) -> String) -> String {
    static MACS: OnceLock<Vec<Regex>> = OnceLock::new();
    static RUN: OnceLock<Regex> = OnceLock::new();
    let macs = MACS.get_or_init(|| {
        [
            r"(?i)\b[0-9a-f]{2}([:-])[0-9a-f]{2}(?:[:-][0-9a-f]{2}){4}\b",
            r"(?i)\b[0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4}\b",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    });
    let mut out = text.to_string();
    for re in macs {
        out = re
            .replace_all(&out, |c: &regex::Captures| replace(Found::Mac, &c[0]))
            .into_owned();
    }
    let run = RUN.get_or_init(|| Regex::new(r"[0-9A-Fa-f:.]+(?:/\d{1,3})?").unwrap());
    let src = out;
    let wordy = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    run.replace_all(&src, |c: &regex::Captures| {
        let m = c.get(0).expect("the whole match");
        let s = m.as_str();
        if wordy(src[..m.start()].chars().next_back()) || wordy(src[m.end()..].chars().next()) {
            return s.to_string();
        }
        let is_address = |t: &str| {
            t.split('/')
                .next()
                .is_some_and(|a| a.parse::<std::net::IpAddr>().is_ok())
        };
        if is_address(s) {
            return replace(Found::Ip, s);
        }
        // An address at the end of a sentence, or before a port's colon.
        let trimmed = s.trim_end_matches(['.', ':']);
        if !trimmed.is_empty() && is_address(trimmed) {
            return format!("{}{}", replace(Found::Ip, trimmed), &s[trimmed.len()..]);
        }
        // An IPv4 address with its port.
        if let Some((host, port)) = s.rsplit_once(':') {
            if !port.is_empty()
                && port.chars().all(|c| c.is_ascii_digit())
                && host.parse::<std::net::Ipv4Addr>().is_ok()
            {
                return format!("{}:{port}", replace(Found::Ip, host));
            }
        }
        s.to_string()
    })
    .into_owned()
}

/// A source path as the crate it belongs to sees it: a dependency's from
/// its own folder (`tokio-1.48.0/src/…`), the standard library's from
/// `library/`, this workspace's from its crate folder. Anything else is
/// cut to its file name.
pub fn cut_path(path: &str) -> String {
    let p = path.replace('\\', "/");
    let absolute = p.starts_with('/') || p.as_bytes().get(1) == Some(&b':');
    if !absolute {
        return p;
    }
    // Registry sources: …/registry/src/<index>/<crate-version>/…
    if let Some(i) = p.find("/registry/src/") {
        let rest = &p[i + "/registry/src/".len()..];
        if let Some(j) = rest.find('/') {
            return rest[j + 1..].to_string();
        }
    }
    // Git sources: …/git/checkouts/<repo>/<revision>/…
    if let Some(i) = p.find("/git/checkouts/") {
        let rest = &p[i + "/git/checkouts/".len()..];
        if let Some(rest) = rest
            .split_once('/')
            .and_then(|(_, r)| r.split_once('/'))
            .map(|(_, r)| r)
        {
            return rest.to_string();
        }
    }
    // The standard library: /rustc/<hash>/library/…
    if let Some(i) = p.find("/library/") {
        if p[..i].contains("/rustc/") || p[..i].contains("/rustlib/") {
            return p[i + 1..].to_string();
        }
    }
    // This workspace, wherever it was built.
    for root in ["/src-tauri/", "/crates/", "/vendor/"] {
        if let Some(i) = p.rfind(root) {
            return p[i + 1..].to_string();
        }
    }
    p.rsplit('/').next().unwrap_or_default().to_string()
}

/// What another account's home folder becomes: it names no one, and is
/// not taken for this account's own `~`.
pub const OTHER_HOME: &str = "~<account>";

/// The home folder of the account this runs under, as its environment
/// gives it, without a trailing separator; none when it is unset or the
/// root.
fn own_home() -> Option<String> {
    let raw = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).ok()?;
    let home = raw.trim_end_matches(['/', '\\']);
    let absolute = home.starts_with('/') || home.get(1..2) == Some(":");
    (absolute && home.len() > 2).then(|| home.to_string())
}

/// Home folders cut from the text: the account's own (wherever it lies,
/// for a home that is not under `/home`) becomes `~`, and any other home
/// folder at the start of a path (`/home/<name>`, `/Users/<name>`,
/// `C:\Users\<name>`) becomes [`OTHER_HOME`], so no account's name is
/// left: also in a file address (`file:///home/<name>`) and after the
/// prefix of a long Windows path. A folder merely called `home` inside a
/// path is left alone. The diagnostic bundle cuts home folders with this
/// too.
pub fn homeless(text: &str) -> String {
    homeless_counted(text).0
}

/// [`homeless`], with how many home folders were cut.
pub fn homeless_counted(text: &str) -> (String, usize) {
    homeless_with(text, own_home().as_deref())
}

fn homeless_with(text: &str, home: Option<&str>) -> (String, usize) {
    let mut cut = 0;
    let mut out = text.to_string();
    if let Some(home) = home {
        let windows = home.get(1..2) == Some(":");
        // The home itself, and not a longer name that begins with it.
        let own = Regex::new(&format!(
            r"{}{}(?P<after>[^\w.-]|$)",
            if windows { "(?i)" } else { "" },
            regex::escape(home)
        ));
        if let Ok(own) = own {
            cut += own.find_iter(&out).count();
            out = own.replace_all(&out, "~${after}").into_owned();
        }
    }
    static HOME: OnceLock<Regex> = OnceLock::new();
    // A home begins a path: at the start of the text, after something
    // that is not part of a path, or after the `//` of a file address. A
    // drive letter begins one wherever it stands, also after the slash of
    // `file:///C:/…` and after Windows' `\\?\` before a long path.
    let other = HOME.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)(?:",
            r"(?P<before>^|[^\w.~/\\-]|://)(?:/home/|/Users/)",
            r"|(?P<drive>^|[^\w.~-])[a-z]:[\\/]+Users[\\/]+",
            r")[^\s/\\.][^\s/\\]*",
        ))
        .unwrap()
    });
    cut += other.find_iter(&out).count();
    let out = other
        .replace_all(&out, format!("${{before}}${{drive}}{OTHER_HOME}").as_str())
        .into_owned();
    (out, cut)
}

/// The mask a report passes before it is copied or saved, while the
/// person leaves it on: every IPv4, IPv6 and MAC address, and each name it
/// was given (the open project's devices), replaced with a placeholder that
/// is the same wherever the same thing stood (`<address-1>`, `<mac-1>`,
/// `<device-1>`), so the report can still be followed from line to line.
/// A prefix length or a port stays, since it says nothing about whose
/// network it was.
#[derive(Default)]
pub struct Masker {
    addresses: HashMap<String, usize>,
    macs: HashMap<String, usize>,
    names: HashMap<String, usize>,
    name_res: Vec<Regex>,
}

/// How many different things a [`Masker`] has replaced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskCounts {
    pub addresses: usize,
    pub macs: usize,
    pub names: usize,
}

/// The most names a mask takes, and the longest.
const MASK_NAMES: usize = 10_000;
const MASK_NAME_LEN: usize = 255;

impl Masker {
    /// A mask for addresses and for `names`. A name of one character, or
    /// longer than a host name can be, is not masked.
    pub fn new(names: &[String]) -> Masker {
        let mut seen = std::collections::HashSet::new();
        let mut kept: Vec<&str> = names
            .iter()
            .map(|n| n.trim())
            .filter(|n| (2..=MASK_NAME_LEN).contains(&n.chars().count()))
            .filter(|n| seen.insert(n.to_lowercase()))
            .take(MASK_NAMES)
            .collect();
        kept.sort_by_key(|n| std::cmp::Reverse(n.len()));
        // In groups, longest first, so that no list of names is too large
        // for one expression; a group that still is goes a name at a time,
        // so a name is never left unmasked.
        let one = |names: &[&str]| {
            regex::RegexBuilder::new(&format!(
                "(?i)(?:{})",
                names
                    .iter()
                    .map(|n| regex::escape(n))
                    .collect::<Vec<_>>()
                    .join("|")
            ))
            .size_limit(64 << 20)
            .build()
            .ok()
        };
        let mut name_res = Vec::new();
        for group in kept.chunks(200) {
            match one(group) {
                Some(re) => name_res.push(re),
                None => name_res.extend(group.iter().filter_map(|n| one(&[n]))),
            }
        }
        Masker {
            name_res,
            ..Masker::default()
        }
    }

    /// `text` with every address and name replaced.
    pub fn mask(&mut self, text: &str) -> String {
        let Masker {
            addresses, macs, ..
        } = self;
        let out = mask_with(text, &mut |found, s| match found {
            Found::Mac => {
                let key: String = s
                    .chars()
                    .filter(char::is_ascii_hexdigit)
                    .collect::<String>()
                    .to_ascii_lowercase();
                format!("<mac-{}>", number(macs, key))
            }
            Found::Ip => {
                let (host, prefix) = match s.split_once('/') {
                    Some((h, p)) => (h, Some(p)),
                    None => (s, None),
                };
                let key = host
                    .parse::<std::net::IpAddr>()
                    .map(|a| a.to_string())
                    .unwrap_or_else(|_| host.to_ascii_lowercase());
                let n = number(addresses, key);
                match prefix {
                    Some(p) => format!("<address-{n}>/{p}"),
                    None => format!("<address-{n}>"),
                }
            }
        });
        self.mask_names(&out)
    }

    /// The names, each where it stands as a word of its own: not inside a
    /// longer name, and not part of a Rust path (`core::…`), which a
    /// device's name can also spell.
    fn mask_names(&mut self, text: &str) -> String {
        let mut out = text.to_string();
        for i in 0..self.name_res.len() {
            out = self.mask_names_with(i, &out);
        }
        out
    }

    fn mask_names_with(&mut self, i: usize, text: &str) -> String {
        let re = &self.name_res[i];
        let joins =
            |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        let mut from = 0;
        while let Some(m) = re.find_at(text, from) {
            let before = &text[..m.start()];
            let after = &text[m.end()..];
            if joins(before.chars().next_back())
                || joins(after.chars().next())
                || before.ends_with("::")
                || after.starts_with("::")
            {
                from = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
                continue;
            }
            out.push_str(&text[copied..m.start()]);
            let n = number(&mut self.names, m.as_str().to_lowercase());
            out.push_str(&format!("<device-{n}>"));
            copied = m.end();
            from = m.end();
        }
        out.push_str(&text[copied..]);
        out
    }

    /// How many different addresses, MAC addresses and names were replaced.
    pub fn counts(&self) -> MaskCounts {
        MaskCounts {
            addresses: self.addresses.len(),
            macs: self.macs.len(),
            names: self.names.len(),
        }
    }
}

/// The placeholder number for `key`: the one it had, or the next.
fn number(seen: &mut HashMap<String, usize>, key: String) -> usize {
    let next = seen.len() + 1;
    *seen.entry(key).or_insert(next)
}

/// The setting that keeps the newest report the person has been shown.
pub const SEEN_SETTING: &str = "crashReportSeen";

/// The reports in `dir` written after `seen` (a report's file name, which
/// sorts by when it was written), oldest first.
pub fn unseen(dir: &Path, seen: Option<&str>) -> Vec<PathBuf> {
    reports(dir)
        .into_iter()
        .filter(|p| seen.is_none_or(|s| file_name(&p.to_string_lossy()).as_str() > s))
        .collect()
}

/// The report in `dir` called `name`. Only a name [`reports`] lists is
/// one: never a path, and never another file.
pub fn by_name(dir: &Path, name: &str) -> Result<PathBuf, String> {
    reports(dir)
        .into_iter()
        .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy() == name))
        .ok_or_else(|| "That crash report is not there any more.".to_string())
}

/// The call stack where the hook runs, as module+offset lines, with the
/// symbol and its place where the build still carries them.
fn frames() -> Vec<String> {
    let mut out = Vec::new();
    let mut skipping = true;
    backtrace::trace(|frame| {
        let ip = frame.ip() as usize;
        let (module, base) = module_of(frame);
        let mut name = None;
        let mut place = None;
        backtrace::resolve_frame(frame, |symbol| {
            if name.is_none() {
                name = symbol.name().map(|n| format!("{n:#}"));
                place = symbol.filename().map(|f| {
                    format!(
                        "{}:{}",
                        cut_path(&f.to_string_lossy()),
                        symbol.lineno().unwrap_or(0)
                    )
                });
            }
        });
        // The frames of the hook itself say nothing about the panic.
        if skipping {
            let own = name
                .as_deref()
                .is_some_and(|n| n.starts_with("backtrace::") || n.contains("crashreport::"))
                || place.as_deref().is_some_and(|p| {
                    p.starts_with("backtrace-")
                        || p.starts_with("src-tauri/src/crashreport.rs")
                        || p.starts_with("src-tauri/src/applog.rs")
                });
            if own {
                return true;
            }
            skipping = false;
        }
        let offset = match base {
            Some(b) if ip >= b => format!("{module}+{:#x}", ip - b),
            _ => format!("{module}@{ip:#x}"),
        };
        let mut line = format!("#{:02} {offset}", out.len());
        if let Some(n) = name {
            let _ = write!(line, " {n}");
        }
        if let Some(p) = place {
            let _ = write!(line, " ({p})");
        }
        out.push(line);
        out.len() < FRAMES
    });
    out
}

/// The file name of the module an address is in, and where it was loaded.
#[cfg(unix)]
fn module_of(frame: &backtrace::Frame) -> (String, Option<usize>) {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: dladdr only reads the address and fills `info`; a zero
    // return leaves it unused.
    let found = unsafe { libc::dladdr(frame.ip() as *const libc::c_void, &mut info) } != 0;
    if !found || info.dli_fname.is_null() {
        return ("?".into(), None);
    }
    // SAFETY: dladdr returned a NUL-terminated path owned by the loader.
    let path = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) }
        .to_string_lossy()
        .into_owned();
    (file_name(&path), Some(info.dli_fbase as usize))
}

#[cfg(windows)]
fn module_of(frame: &backtrace::Frame) -> (String, Option<usize>) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleFileNameW(module: *mut std::ffi::c_void, name: *mut u16, size: u32) -> u32;
    }
    let Some(base) = frame.module_base_address() else {
        return ("?".into(), None);
    };
    let mut buf = [0u16; 1024];
    // SAFETY: the base address of a loaded module is its handle, and the
    // call writes at most `buf.len()` characters.
    let n = unsafe { GetModuleFileNameW(base, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let name = if n == 0 {
        "?".to_string()
    } else {
        file_name(&String::from_utf16_lossy(&buf[..n.min(buf.len())]))
    };
    (name, Some(base as usize))
}

#[cfg(not(any(unix, windows)))]
fn module_of(_frame: &backtrace::Frame) -> (String, Option<usize>) {
    ("?".into(), None)
}

fn file_name(path: &str) -> String {
    path.replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("?")
        .to_string()
}

/// Writes `text` as a new report under `dir` and drops the oldest beyond
/// [`KEPT`].
pub fn write_report(dir: &Path, text: &str, at_ms: i64) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stamp = file_stamp(at_ms);
    let mut path = dir.join(format!("{stamp}.txt"));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stamp}-{n}.txt"));
        n += 1;
    }
    std::fs::write(&path, text)?;
    keep_newest(dir, KEPT);
    Ok(path)
}

/// `2026-12-03T14-05-09.123Z`: sorts by time, and is a file name on every
/// system.
fn file_stamp(at_ms: i64) -> String {
    let day_time = crate::mcp::audit_time(at_ms);
    let day_time = day_time
        .trim_end_matches(" UTC")
        .replace(' ', "T")
        .replace(':', "-");
    format!("{day_time}.{:03}Z", at_ms.rem_euclid(1000))
}

/// The reports in `dir`, oldest first.
pub fn reports(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "txt"))
                .collect()
        })
        .unwrap_or_default();
    all.sort();
    all
}

fn keep_newest(dir: &Path, kept: usize) {
    let all = reports(dir);
    for old in &all[..all.len().saturating_sub(kept)] {
        let _ = std::fs::remove_file(old);
    }
}

/// On a Windows release build there is no console to read: the person is
/// told in a message box, when the main thread is what failed.
#[cfg(all(windows, not(debug_assertions)))]
pub fn tell_the_person(thread: &str, report: Option<&Path>) {
    if thread != "main" {
        return;
    }
    let where_ = match report {
        Some(p) => format!(
            "A report was written on this computer:\n{}\n\nNothing was sent.",
            p.display()
        ),
        None => "No report could be written.".to_string(),
    };
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Corelens Desktop AI")
        .set_description(format!(
            "Corelens Desktop AI closed unexpectedly.\n\n{where_}"
        ))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(not(all(windows, not(debug_assertions))))]
pub fn tell_the_person(_thread: &str, _report: Option<&Path>) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Set in the child process the forced-panic test starts.
    const CHILD_DIR: &str = "CORELENS_CRASH_TEST_DIR";
    const HOSTNAME_CANARY: &str = "canary-core-sw9";
    const ADDRESS_CANARY: &str = "192.0.2.231";
    const SECRET_CANARY: &str = "fixture-crash-secret-4242";

    fn fake_panic(message: &str) -> Panic<'_> {
        Panic {
            thread: "main",
            file: Some("src-tauri/src/main.rs"),
            line: 246,
            column: 40,
            message,
        }
    }

    #[test]
    fn paths_are_cut_to_the_crates_own() {
        let cases = [
            ("/home/builder/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/tokio-1.48.0/src/runtime/park.rs", "tokio-1.48.0/src/runtime/park.rs"),
            (r"C:\Users\someone\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\tauri-2.9.0\src\app.rs", "tauri-2.9.0/src/app.rs"),
            ("/home/builder/.cargo/git/checkouts/textfsm-rs-0a1b2c/deadbee/src/lib.rs", "src/lib.rs"),
            ("/rustc/0123456789abcdef/library/std/src/panicking.rs", "library/std/src/panicking.rs"),
            ("/home/someone/work/corelens/src-tauri/src/main.rs", "src-tauri/src/main.rs"),
            ("/Users/someone/corelens/crates/corelens-collect/src/run.rs", "crates/corelens-collect/src/run.rs"),
            ("src-tauri/src/db.rs", "src-tauri/src/db.rs"),
            ("/opt/elsewhere/thing.rs", "thing.rs"),
        ];
        for (from, to) in cases {
            assert_eq!(cut_path(from), to, "{from}");
        }
    }

    #[test]
    fn only_the_accounts_own_home_becomes_a_tilde() {
        let home = Some("/home/someone/runs/r1/home");
        // A home that is not under /home, with /home/<name> above it: the
        // whole of it is the one ~, and nothing after it is eaten.
        assert_eq!(
            homeless_with(
                "Data folder: /home/someone/runs/r1/home/.local/share/Example",
                home
            ),
            ("Data folder: ~/.local/share/Example".to_string(), 1)
        );
        // Another account's home names no one, and is not called ~.
        assert_eq!(
            homeless_with(
                "read /home/someone/x then /home/someone/runs/r1/home/y",
                home
            ),
            (format!("read {OTHER_HOME}/x then ~/y"), 2)
        );
        // A longer name that begins with the home is not the home.
        assert_eq!(
            homeless_with("/home/bobby/x and /home/bob", Some("/home/bob")),
            (format!("{OTHER_HOME}/x and ~"), 2)
        );
        // A folder called home inside a path is not a home folder.
        assert_eq!(
            homeless_with("/srv/backups/home/.cache and /data/home/x", None),
            ("/srv/backups/home/.cache and /data/home/x".to_string(), 0)
        );
        assert_eq!(
            homeless_with(
                r"C:\Users\someone\AppData and c:/users/other/w",
                Some(r"C:\Users\someone")
            ),
            (format!(r"~\AppData and {OTHER_HOME}/w"), 2)
        );
        // A home is one after the slashes of a file address, and after
        // the prefix Windows puts before a long path, as anywhere else.
        assert_eq!(
            homeless_with(
                "open file:///home/someone/projects/x and file:///Users/someone/Library",
                None
            ),
            (
                format!("open file://{OTHER_HOME}/projects/x and file://{OTHER_HOME}/Library"),
                2
            )
        );
        assert_eq!(
            homeless_with(
                r"\\?\C:\Users\someone\AppData\x and file:///C:/Users/someone/x",
                None
            ),
            (
                format!(r"\\?\{OTHER_HOME}\AppData\x and file:///{OTHER_HOME}/x"),
                2
            )
        );
        // The account's own, written those ways, is still its ~.
        assert_eq!(
            homeless_with("file:///home/someone/x", Some("/home/someone")),
            ("file://~/x".to_string(), 1)
        );
        // A folder called home under another address is not a home folder.
        assert_eq!(
            homeless_with("https://example.net/home/page and smb://home/share", None),
            (
                "https://example.net/home/page and smb://home/share".to_string(),
                0
            )
        );
    }

    #[test]
    fn a_home_folder_and_its_account_never_survive() {
        let text = homeless("read /home/builder/x and /Users/someone/y and C:\\Users\\someone\\z and c:/users/someone/w");
        for gone in [
            "/home/",
            "builder",
            "/Users/",
            "someone",
            "C:\\Users\\",
            "c:/users/",
        ] {
            assert!(!text.contains(gone), "{gone} in {text}");
        }
    }

    #[test]
    fn a_message_keeps_what_happened_and_drops_what_was_said() {
        let m = said(
            r#"could not parse the reply: ParseError { line: "hostname canary-core-sw9 \"x\" 192.0.2.231", code: BadLine }"#,
        );
        assert!(
            m.contains("could not parse the reply")
                && m.contains("ParseError")
                && m.contains("code: BadLine"),
            "{m}"
        );
        assert!(
            !m.contains(HOSTNAME_CANARY) && !m.contains(ADDRESS_CANARY),
            "{m}"
        );
        let m = said("no route to 198.51.100.7/24 via 2001:db8::1 or fe80::a:b:c:d from aa:bb:cc:dd:ee:ff and 00a1.b2c3.d4e5");
        for gone in [
            "198.51.100.7",
            "2001:db8::1",
            "fe80::a:b:c:d",
            "aa:bb:cc:dd:ee:ff",
            "00a1.b2c3.d4e5",
        ] {
            assert!(!m.contains(gone), "{gone} in {m}");
        }
        // A Rust path is not an address.
        let m = said("std::io::Error at core::panicking::panic_fmt");
        assert_eq!(m, "std::io::Error at core::panicking::panic_fmt");
    }

    #[test]
    fn the_mask_gives_one_placeholder_per_address_mac_and_name() {
        let mut m = Masker::new(&[
            HOSTNAME_CANARY.to_string(),
            "core".to_string(),
            "r".to_string(),
            " ".to_string(),
        ]);
        let out = m.mask(&format!(
            "{HOSTNAME_CANARY} at {ADDRESS_CANARY} and {ADDRESS_CANARY}/24 via 2001:DB8::1 then 2001:db8::1 to {ADDRESS_CANARY}:22; \
             mac aa:bb:cc:dd:ee:ff is AABB.CCDD.EEFF; CANARY-CORE-SW9 again; core said so; core::panicking and \
             corelens and core-sw1 and r stay"
        ));
        assert_eq!(
            out,
            "<device-1> at <address-1> and <address-1>/24 via <address-2> then <address-2> to <address-1>:22; \
             mac <mac-1> is <mac-1>; <device-1> again; <device-2> said so; core::panicking and \
             corelens and core-sw1 and r stay"
        );
        assert_eq!(
            m.counts(),
            MaskCounts {
                addresses: 2,
                macs: 1,
                names: 2
            }
        );
        // Numbering carries on across the texts one mask is given.
        assert_eq!(
            m.mask("198.51.100.1 and 192.0.2.231"),
            "<address-3> and <address-1>"
        );
        // A name is masked after the addresses, so a placeholder is never a name.
        let mut m = Masker::new(&["address".to_string(), "10.0.0.1".to_string()]);
        assert_eq!(m.mask("10.0.0.1 and address"), "<address-1> and <device-1>");
    }

    #[test]
    fn a_project_of_thousands_of_devices_has_every_name_masked() {
        let names: Vec<String> = (0..3000).map(|i| format!("fixture-sw-{i:04}")).collect();
        let mut m = Masker::new(&names);
        let text: String = names.iter().map(|n| format!("{n} up\n")).collect();
        let out = m.mask(&text);
        assert!(!out.contains("fixture-sw-"), "a name was left");
        assert_eq!(m.counts().names, 3000);
        assert!(
            out.starts_with("<device-1> up\n<device-2> up\n"),
            "{}",
            &out[..60]
        );
    }

    #[test]
    fn only_a_report_in_the_folder_is_found_by_its_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(FOLDER);
        let p = write_report(&dir, "x", 1_764_756_000_000).unwrap();
        std::fs::write(dir.join("notes.log"), "kept").unwrap();
        std::fs::write(tmp.path().join("outside.txt"), "outside").unwrap();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(by_name(&dir, &name).unwrap(), p);
        let dotted = format!("./{name}");
        for bad in [
            "notes.log",
            "../outside.txt",
            "",
            "missing.txt",
            dotted.as_str(),
        ] {
            assert!(by_name(&dir, bad).is_err(), "{bad}");
        }
        assert_eq!(unseen(&dir, Some(name.as_str())), Vec::<PathBuf>::new());
        assert_eq!(unseen(&dir, None), vec![p]);
    }

    #[test]
    fn a_report_carries_what_it_should_and_no_secret() {
        let _turn = crate::applog::tests::TURN
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::applog::remember_secret(SECRET_CANARY);
        let lines = vec![
            format!("2026-12-03 10:00:00 UTC INFO [test] login {SECRET_CANARY} used"),
            "2026-12-03 10:00:01 UTC WARN [test] key sk-ant-api03-FIXTUREfixtureFIXTUREfixture in an error".to_string(),
            "2026-12-03 10:00:02 UTC INFO [folders] /home/someone/Customers kept".to_string(),
        ];
        let frames = vec![
            "#00 corelens-desktop-ai+0x1a2b corelens_desktop_ai::main (src-tauri/src/main.rs:246)"
                .to_string(),
        ];
        let text = compose(
            &fake_panic(&format!("login {SECRET_CANARY} refused")),
            &frames,
            &lines,
            1_764_756_000_000,
        );
        for want in [
            "Version: ",
            "System: ",
            "Thread: main",
            "At: src-tauri/src/main.rs:246:40",
            "Message: login",
            "corelens-desktop-ai+0x1a2b",
            "Last log lines (3):",
            "[folders]",
        ] {
            assert!(text.contains(want), "{want} missing: {text}");
        }
        for gone in [SECRET_CANARY, "sk-ant-api03-FIXTURE", "/home/", "someone"] {
            assert!(!text.contains(gone), "{gone} in {text}");
        }
    }

    #[test]
    fn only_the_last_lines_of_the_log_are_carried() {
        let lines: Vec<String> = (0..250).map(|i| format!("line {i:03}")).collect();
        let text = compose(&fake_panic("x"), &[], &lines, 0);
        assert!(
            text.contains(&format!("Last log lines ({LOG_LINES}):"))
                && text.contains("line 249")
                && text.contains("line 050"),
            "{text}"
        );
        assert!(!text.contains("line 049"), "{text}");
    }

    #[test]
    fn the_folder_keeps_the_newest_twenty() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(FOLDER);
        let start = 1_764_756_000_000;
        for i in 0..25 {
            write_report(&dir, &format!("report {i}"), start + i * 1000).unwrap();
        }
        // Two in one millisecond are two reports.
        let a = write_report(&dir, "same time a", start + 99_000).unwrap();
        let b = write_report(&dir, "same time b", start + 99_000).unwrap();
        assert_ne!(a, b);
        std::fs::write(dir.join("not-a-report.log"), "kept").unwrap();
        write_report(&dir, "last", start + 100_000).unwrap();
        let kept = reports(&dir);
        assert_eq!(kept.len(), KEPT, "{kept:?}");
        let texts: Vec<String> = kept
            .iter()
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect();
        assert_eq!(texts.last().map(String::as_str), Some("last"));
        assert!(
            !texts.iter().any(|t| t == "report 7"),
            "the oldest are dropped: {texts:?}"
        );
        assert!(texts.iter().any(|t| t == "report 8"), "{texts:?}");
        assert!(dir.join("not-a-report.log").exists());
        for p in &kept {
            let name = p.file_name().unwrap().to_string_lossy();
            assert!(
                name.starts_with("2025-12-03T") && !name.contains(':'),
                "{name}"
            );
        }
    }

    /// The forced panic, in a process of its own so that its hook is the
    /// only one: started by the test below, and does nothing otherwise.
    #[test]
    #[ignore = "run by a_forced_panic_leaves_one_report_with_neither_canary in a child process"]
    fn forced_panic_in_a_child() {
        let Some(dir) = std::env::var_os(CHILD_DIR) else {
            return;
        };
        crate::applog::init(Path::new(&dir));
        crate::applog::remember_secret(SECRET_CANARY);
        crate::applog::info("test", &format!("the login {SECRET_CANARY} was used"));
        crate::applog::warn("test", "key sk-ant-api03-FIXTUREfixtureFIXTUREfixture and hash $9$fixturefixturefixture in an error");
        #[derive(Debug)]
        #[allow(dead_code)]
        struct ReplyError {
            line: String,
        }
        let reply = format!("hostname {HOSTNAME_CANARY}\n interface Vlan10\n  ip address {ADDRESS_CANARY} 255.255.255.0");
        // As `expect` on the error would print it: Debug, the reply in quotes.
        let error = ReplyError { line: reply };
        panic!("the login {SECRET_CANARY} got a reply that could not be read: {error:?}");
    }

    #[test]
    fn a_forced_panic_leaves_one_report_with_neither_canary() {
        let tmp = tempfile::tempdir().unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "crashreport::tests::forced_panic_in_a_child",
                "--ignored",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD_DIR, tmp.path())
            .output()
            .unwrap();
        assert!(!out.status.success(), "the child should have panicked");
        let reports = reports(&tmp.path().join(FOLDER));
        assert_eq!(reports.len(), 1, "{reports:?}");
        let text = std::fs::read_to_string(&reports[0]).unwrap();
        for want in [
            "Thread: ",
            "At: src-tauri/src/crashreport.rs:",
            "Message: the login",
            "ReplyError",
            "Call stack",
            "[test] the login",
            "#00 ",
        ] {
            assert!(text.contains(want), "{want} missing: {text}");
        }
        let console = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let log = crate::applog::tests::everything_written(tmp.path());
        for (what, written) in [("report", &text), ("console", &console), ("log", &log)] {
            for gone in [
                SECRET_CANARY,
                "sk-ant-api03-FIXTURE",
                "$9$fixture",
                HOSTNAME_CANARY,
                ADDRESS_CANARY,
                "/home/",
                "C:\\Users\\",
            ] {
                assert!(!written.contains(gone), "{gone} in the {what}: {written}");
            }
        }
        assert!(
            log.contains("WARN [panic]") && log.contains("crash report"),
            "{log}"
        );
    }
}
