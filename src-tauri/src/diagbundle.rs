//! The diagnostic bundle: one `.zip` a person saves where they choose and
//! passes on by hand when something has gone wrong. Corelens sends it
//! nowhere.
//!
//! **What it holds.** The app's log files (`logs/`), the crash reports
//! found in the data folder (`crash/`), the version, edition and system
//! (`system.txt`), this computer's settings (`settings.json`) and a
//! `README.txt` that lists all of it and says what was taken out.
//!
//! **What it does not.** Every text passes the same nets the rest of the
//! app uses before anything is written: the log's scrub (every secret this
//! process has opened, and the shapes a secret takes), the configuration
//! scrub that knows a secret by its keyword, and the AI gate with every
//! secret the unlocked vault holds, by value. A file the gate would
//! withhold whole is gated a line at a time instead, and the lines it
//! withholds are left out. Then IPv4, IPv6 and MAC addresses are masked and
//! home folders cut to `~`. A setting whose name says it is a secret or an
//! account is kept by name with its value removed; a setting that belongs
//! to a project (a customer's addresses, folders and command lists) is
//! left out, and so are the projects, the vault, the database and every
//! device's output. A crash report that is not text (a memory dump) is
//! left out: it cannot be read for secrets.
//!
//! **What was shown is what is saved.** The preview prepares the bundle
//! and keeps it; saving writes that one, once.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use serde::Serialize;
use tauri::State;

use crate::commands::AppState;
use crate::mcp::redact::{self, Secrets, MARK};

/// What stands where an address was.
pub const ADDRESS: &str = "<address>";
/// What stands where a line was that could not be made safe.
pub const WITHHELD_LINE: &str = "<line withheld by corelens: it still looked as if it held a secret>";
/// Folders under the data folder whose text files are crash reports.
const CRASH_FOLDERS: [&str; 3] = ["crash", "crashes", "crash-reports"];
/// How many crash reports go in, the newest.
pub const CRASH_REPORTS_KEPT: usize = 20;
/// How much of one crash report goes in, from its end.
const CRASH_REPORT_LIMIT: u64 = 2 * 1024 * 1024;
/// How much of one log file goes in, from its end. The app's own are
/// never larger; this bounds anything else found in the folder.
const LOG_LIMIT: u64 = crate::applog::FILE_LIMIT;
/// Extensions read as text. Anything else is not text and stays out.
const TEXT: [&str; 4] = ["txt", "log", "json", "crash"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Readme,
    System,
    Settings,
    Log,
    Crash,
}

/// One file of the bundle, already made safe.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub text: String,
    /// Secrets removed (each a mark where one stood).
    pub removed: usize,
    /// Addresses masked.
    pub masked: usize,
    /// Lines left out whole.
    pub withheld_lines: usize,
}

/// A file as the preview lists it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    pub name: String,
    pub kind: Kind,
    pub bytes: u64,
    pub removed: usize,
    pub masked: usize,
    pub withheld_lines: usize,
}

/// What the person sees before choosing where to save.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub id: String,
    pub files: Vec<FileRow>,
    pub total_bytes: u64,
    pub suggested_name: String,
    /// What was looked for and not put in, each with why.
    pub left_out: Vec<String>,
}

/// Where the bundle went.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub path: String,
    pub files: usize,
    pub bytes: u64,
}

/// What the bundle says about the program and the system.
#[derive(Debug, Clone)]
pub struct About {
    pub version: String,
    pub edition: String,
    pub schema_version: i64,
    pub document_version: i64,
    pub os: String,
    pub at_ms: i64,
}

impl About {
    pub fn here(at_ms: i64) -> About {
        About {
            version: env!("CARGO_PKG_VERSION").into(),
            edition: crate::edition::name().into(),
            schema_version: crate::db::SCHEMA_VERSION,
            document_version: crate::db::DOCUMENT_VERSION,
            os: os_description(),
            at_ms,
        }
    }
}

/// The system's own name for itself where it says so in a file, then the
/// family and the processor.
fn os_description() -> String {
    let release = if cfg!(target_os = "linux") {
        std::fs::read_to_string("/etc/os-release").ok().and_then(|t| {
            t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim().trim_matches('"').to_string()))
        })
    } else if cfg!(target_os = "macos") {
        std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok().and_then(|t| {
            let re = Regex::new(r"<key>ProductVersion</key>\s*<string>([^<]{1,40})</string>").ok()?;
            re.captures(&t).map(|c| format!("macOS {}", &c[1]))
        })
    } else {
        None
    };
    let base = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    match release.filter(|r| !r.is_empty()) {
        Some(r) => format!("{r} ({base})"),
        None => base,
    }
}

// ------------------------------------------------------------- the cleaning

/// A text made safe to pass on, with counts of what was taken out.
pub struct Cleaned {
    pub text: String,
    pub removed: usize,
    pub masked: usize,
    pub withheld_lines: usize,
}

/// `text` through every net: the log's scrub, the configuration scrub, the
/// gate with the vault's secrets (a line at a time where the whole would be
/// withheld), then addresses masked and home folders cut.
pub fn clean(text: &str, secrets: &Secrets) -> Cleaned {
    let marks_before = text.matches(MARK).count();
    let addresses_before = text.matches(ADDRESS).count();
    let first = redact::as_config(&crate::applog::scrub(text));
    let (gated, withheld_lines) = match redact::gate(&first, secrets) {
        Ok(s) => (s, 0),
        Err(redact::Withheld) => {
            let mut n = 0;
            let lines: Vec<String> = first
                .split('\n')
                .map(|line| match redact::gate(line, secrets) {
                    Ok(s) => s,
                    Err(redact::Withheld) => {
                        n += 1;
                        WITHHELD_LINE.to_string()
                    }
                })
                .collect();
            (lines.join("\n"), n)
        }
    };
    let out = mask_addresses(&homeless(&gated));
    Cleaned {
        removed: out.matches(MARK).count().saturating_sub(marks_before),
        masked: out.matches(ADDRESS).count().saturating_sub(addresses_before),
        withheld_lines,
        text: out,
    }
}

/// IPv4 and IPv6 addresses (with a prefix length or not) and MAC addresses
/// replaced with [`ADDRESS`]. A candidate is a run of hex digits, colons
/// and dots standing on its own, masked only when it parses as an address,
/// so a version number, a time or `std::io::Error` stays as it is.
pub fn mask_addresses(text: &str) -> String {
    static MACS: OnceLock<[Regex; 2]> = OnceLock::new();
    static RUN: OnceLock<Regex> = OnceLock::new();
    let macs = MACS.get_or_init(|| {
        [
            Regex::new(r"(?i)\b[0-9a-f]{2}([:-])[0-9a-f]{2}(?:[:-][0-9a-f]{2}){4}\b").expect("a fixed regex"),
            Regex::new(r"(?i)\b[0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4}\b").expect("a fixed regex"),
        ]
    });
    let mut out = text.to_string();
    for re in macs {
        out = re.replace_all(&out, ADDRESS).into_owned();
    }
    let run = RUN.get_or_init(|| Regex::new(r"[0-9A-Fa-f:.]+(?:/\d{1,3})?").expect("a fixed regex"));
    let src = out;
    let wordy = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let is_address = |t: &str| t.split('/').next().is_some_and(|a| a.parse::<std::net::IpAddr>().is_ok());
    run.replace_all(&src, |c: &regex::Captures| {
        let m = c.get(0).expect("the whole match");
        let s = m.as_str();
        if wordy(src[..m.start()].chars().next_back()) || wordy(src[m.end()..].chars().next()) {
            return s.to_string();
        }
        if is_address(s) {
            return ADDRESS.to_string();
        }
        // An address at the end of a sentence, or before a port's colon.
        let trimmed = s.trim_end_matches(['.', ':']);
        if !trimmed.is_empty() && is_address(trimmed) {
            return format!("{ADDRESS}{}", &s[trimmed.len()..]);
        }
        // An IPv4 address with its port.
        if let Some((host, port)) = s.rsplit_once(':') {
            if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) && host.parse::<std::net::Ipv4Addr>().is_ok() {
                return format!("{ADDRESS}:{port}");
            }
        }
        s.to_string()
    })
    .into_owned()
}

/// Any home folder in the text (`/home/<name>`, `/Users/<name>`,
/// `C:\Users\<name>`), the account's name with it, replaced with `~`.
pub fn homeless(text: &str) -> String {
    static HOME: OnceLock<Regex> = OnceLock::new();
    let home = HOME.get_or_init(|| Regex::new(r"(?i)(?:/home/|/Users/|[a-z]:[\\/]+Users[\\/]+)[^\s/\\]*").expect("a fixed regex"));
    home.replace_all(text, "~").into_owned()
}

/// Whether a setting's name says its value is a secret, or names an
/// account somewhere else.
fn secret_by_name(key: &str) -> bool {
    static NAME: OnceLock<Regex> = OnceLock::new();
    NAME.get_or_init(|| Regex::new(r"(?i)pass(?:word|wd|phrase)|secret|token|community|credential|api.?key|private.?key|psk|account|workspace").expect("a fixed regex"))
        .is_match(key)
}

// ------------------------------------------------------------ what goes in

/// Every log file in `data_dir/logs`: the app's own (`corelens.log` and its
/// rotations) and any other `.log` beside them, the current one first.
fn log_files(data_dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = regular_files(&data_dir.join("logs"))
        .into_iter()
        .filter(|p| {
            let name = file_name(p).to_ascii_lowercase();
            name.ends_with(".log") || name.rsplit_once(".log.").is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    out.sort_by_key(|p| {
        let name = file_name(p);
        let n = name.rsplit_once(".log.").and_then(|(_, n)| n.parse::<u32>().ok()).unwrap_or(0);
        (name.split(".log").next().unwrap_or_default().to_string(), n)
    });
    out
}

/// The crash reports in the data folder: the text files in its crash
/// folders, and any `crash*`, `panic*` or `*.crash` text file at its top,
/// the newest first. Files that are not text are named in `left_out`.
fn crash_files(data_dir: &Path, left_out: &mut Vec<String>) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut consider = |p: PathBuf, found: &mut Vec<PathBuf>| {
        if is_text(&p) {
            found.push(p);
        } else {
            left_out.push(format!("{}: not a text file, so it cannot be checked for secrets", file_name(&p)));
        }
    };
    for folder in CRASH_FOLDERS {
        for p in regular_files(&data_dir.join(folder)) {
            consider(p, &mut found);
        }
    }
    for p in regular_files(data_dir) {
        let name = file_name(&p).to_ascii_lowercase();
        if name.starts_with("crash") || name.starts_with("panic") || name.ends_with(".crash") {
            consider(p, &mut found);
        }
    }
    let modified = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    found.sort_by_key(|p| std::cmp::Reverse(modified(p)));
    if found.len() > CRASH_REPORTS_KEPT {
        left_out.push(format!("{} older crash reports: only the newest {CRASH_REPORTS_KEPT} go in", found.len() - CRASH_REPORTS_KEPT));
        found.truncate(CRASH_REPORTS_KEPT);
    }
    found
}

fn is_text(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).is_some_and(|e| TEXT.contains(&e.as_str()))
}

/// The regular files directly in `dir`; links are not followed. A folder
/// that is not there has none.
fn regular_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect()
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A name safe inside the zip: letters, digits, dots, dashes and
/// underscores, never a folder of its own.
fn entry_name(raw: &str) -> String {
    let mut out: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' }).collect();
    out = out.trim_start_matches('.').chars().take(100).collect();
    if out.is_empty() {
        "unnamed.txt".into()
    } else {
        out
    }
}

/// The last `limit` bytes of a file as text, or `None` when it holds a
/// zero byte (not text) or cannot be read.
fn read_tail(p: &Path, limit: u64) -> Option<(String, bool)> {
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    let cut = len > limit;
    if cut {
        f.seek(SeekFrom::Start(len - limit)).ok()?;
    }
    let mut bytes = Vec::new();
    f.take(limit).read_to_end(&mut bytes).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if cut {
        // From the first whole line.
        if let Some(i) = text.find('\n') {
            text.drain(..=i);
        }
    }
    Some((text, cut))
}

/// Every file of the bundle, made safe, the README last.
///
/// `settings` are this computer's (`app_settings`); `secrets` every secret
/// the vault and the keychain gave up for this. A folder that is not there
/// is simply not in the bundle.
pub fn gather(data_dir: &Path, settings: &std::collections::HashMap<String, String>, secrets: &Secrets, about: &About) -> (Vec<Entry>, Vec<String>) {
    let mut entries = Vec::new();
    let mut left_out = Vec::new();

    let file = |name: String, kind: Kind, raw: &str, entries: &mut Vec<Entry>| {
        let c = clean(raw, secrets);
        entries.push(Entry { name, kind, text: c.text, removed: c.removed, masked: c.masked, withheld_lines: c.withheld_lines });
    };

    for p in log_files(data_dir) {
        match read_tail(&p, LOG_LIMIT) {
            Some((text, cut)) => {
                if cut {
                    left_out.push(format!("the start of {}: only its last {} MB go in", file_name(&p), LOG_LIMIT / (1024 * 1024)));
                }
                file(format!("logs/{}", entry_name(&file_name(&p))), Kind::Log, &text, &mut entries);
            }
            None => left_out.push(format!("{}: could not be read as text", file_name(&p))),
        }
    }
    let mut crash_names = std::collections::HashSet::new();
    for p in crash_files(data_dir, &mut left_out) {
        match read_tail(&p, CRASH_REPORT_LIMIT) {
            Some((text, cut)) => {
                if cut {
                    left_out.push(format!("the start of {}: only its last {} MB go in", file_name(&p), CRASH_REPORT_LIMIT / (1024 * 1024)));
                }
                let mut name = format!("crash/{}", entry_name(&file_name(&p)));
                let mut n = 2;
                while !crash_names.insert(name.clone()) {
                    name = format!("crash/{n}-{}", entry_name(&file_name(&p)));
                    n += 1;
                }
                file(name, Kind::Crash, &text, &mut entries);
            }
            None => left_out.push(format!("{}: not a text file, so it cannot be checked for secrets", file_name(&p))),
        }
    }

    file("system.txt".into(), Kind::System, &system_text(about, data_dir), &mut entries);

    let (settings_json, project_keys) = settings_text(settings, secrets);
    if !project_keys.is_empty() {
        left_out.push(format!("{} settings that belong to a project (addresses, folders, command lists): {}", project_keys.len(), project_keys.join(", ")));
    }
    // Already cleaned value by value; the whole goes through the nets once
    // more. Its counts are of the whole, since nothing in it was a mark
    // before.
    file("settings.json".into(), Kind::Settings, &settings_json, &mut entries);
    if let Some(e) = entries.last_mut() {
        e.removed = e.text.matches(MARK).count();
        e.masked = e.text.matches(ADDRESS).count();
    }

    let readme = readme(about, &entries, &left_out);
    entries.push(Entry { name: "README.txt".into(), kind: Kind::Readme, text: readme, removed: 0, masked: 0, withheld_lines: 0 });
    (entries, left_out)
}

fn system_text(about: &About, data_dir: &Path) -> String {
    format!(
        "Corelens Desktop AI {}\nEdition: {}\nSystem: {}\nDatabase schema: {}\nDocument version: {}\nData folder: {}\nBundle written: {}\n",
        about.version,
        about.edition,
        about.os,
        about.schema_version,
        about.document_version,
        data_dir.display(),
        crate::mcp::audit_time(about.at_ms),
    )
}

/// This computer's settings as JSON, each value cleaned, a secret's value
/// removed by its name; and the names of those left out as a project's.
fn settings_text(settings: &std::collections::HashMap<String, String>, secrets: &Secrets) -> (String, Vec<String>) {
    let mut kept = BTreeMap::new();
    let mut project = Vec::new();
    for (key, value) in settings {
        if crate::db::is_project_key(key) {
            project.push(key.clone());
            continue;
        }
        let shown = if secret_by_name(key) { MARK.to_string() } else { clean(value, secrets).text };
        kept.insert(key.clone(), shown);
    }
    project.sort();
    let doc = serde_json::json!({
        "about": "This computer's Corelens settings. A value whose name says it is a secret or an account is removed; settings that belong to a project are left out.",
        "settings": kept,
    });
    (serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n", project)
}

fn size(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1_048_576.0)
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{n} bytes")
    }
}

fn readme(about: &About, entries: &[Entry], left_out: &[String]) -> String {
    let mut out = String::new();
    out.push_str("Corelens Desktop AI diagnostic bundle\n=====================================\n\n");
    out.push_str(&format!(
        "Written {} by Corelens Desktop AI {} ({} edition).\n\nThis bundle was made on this computer and saved where you chose. Corelens did not send it anywhere and does not upload crash reports or logs; pass it on yourself if you want someone to read it.\n\n",
        crate::mcp::audit_time(about.at_ms),
        about.version,
        about.edition,
    ));
    out.push_str("What is in it\n-------------\n");
    for e in entries {
        let what = match e.kind {
            Kind::Log => "the app's log",
            Kind::Crash => "a crash report",
            Kind::System => "the version, edition and system",
            Kind::Settings => "this computer's settings",
            Kind::Readme => "this file",
        };
        out.push_str(&format!("  {}  ({}, {})\n", e.name, what, size(e.text.len())));
    }
    if !entries.iter().any(|e| e.kind == Kind::Log) {
        out.push_str("  (no log files were found)\n");
    }
    if !entries.iter().any(|e| e.kind == Kind::Crash) {
        out.push_str("  (no crash reports were found)\n");
    }
    out.push_str("  README.txt  (this file)\n\n");
    let removed: usize = entries.iter().map(|e| e.removed).sum();
    let masked: usize = entries.iter().map(|e| e.masked).sum();
    let withheld: usize = entries.iter().map(|e| e.withheld_lines).sum();
    out.push_str("What was removed\n----------------\n");
    out.push_str(&format!(
        "Every file passed the same redaction Corelens applies to its log and to what it gives an AI assistant, before it was written here:\n\
  - passwords, secrets, community strings, keys and pre-shared keys, known by their keyword, and private-key blocks, crypt hashes and API keys, known by their shape: each replaced with {MARK};\n\
  - every secret held in the unlocked vault and every provider key in the system keychain, by value, wherever it stood;\n\
  - IPv4, IPv6 and MAC addresses: each replaced with {ADDRESS};\n\
  - the account name in any home folder: replaced with ~;\n\
  - a line that still looked as if it held a secret: left out whole.\n\
In this bundle: {removed} secret(s) removed, {masked} address(es) masked, {withheld} line(s) left out.\n\n\
Not in this bundle at all: your projects and diagrams, the vault and saved logins, the database, any device's output or configuration, the AI conversations and audit record, and memory dumps.\n",
    ));
    if !left_out.is_empty() {
        out.push_str("\nAlso left out\n-------------\n");
        for l in left_out {
            out.push_str(&format!("  - {}\n", homeless(l)));
        }
    }
    out
}

/// The bundle as zip bytes, in the order given.
pub fn zip(entries: &[Entry]) -> Result<Vec<u8>, String> {
    use zip::write::SimpleFileOptions;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for e in entries {
            w.start_file(e.name.as_str(), opts).map_err(|e| e.to_string())?;
            w.write_all(e.text.as_bytes()).map_err(|e| e.to_string())?;
        }
        w.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

// ---------------------------------------------------------------- commands

/// A prepared bundle: the id its preview was given, and its files.
type Prepared = (String, Vec<Entry>);

/// The bundle the last preview showed, until it is saved once.
fn prepared() -> &'static Mutex<Option<Prepared>> {
    static P: OnceLock<Mutex<Option<Prepared>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

/// Every secret there is to remove by value: the unlocked vault's and the
/// provider keys in the keychain (the log's scrub knows the rest).
fn secrets_now(state: &AppState) -> Secrets {
    let mut values: Vec<String> = Vec::new();
    for provider in ["anthropic", "openai", "snowflake"] {
        if let Ok(Some(k)) = crate::ai::keys::read(provider) {
            values.push(k.to_string());
        }
    }
    values.extend(crate::mcp::vault_secrets(state).values().map(str::to_string));
    Secrets::new(values)
}

fn data_dir() -> PathBuf {
    crate::applog::dir().and_then(|d| d.parent().map(Path::to_path_buf)).unwrap_or_else(crate::db::data_dir_as_it_is)
}

/// Prepares the bundle and lists what it holds. Nothing is written.
#[tauri::command(async)]
pub fn diagnostic_bundle_preview(state: State<'_, AppState>) -> Result<Preview, String> {
    let settings = {
        let conn = state.db.lock().map_err(crate::vault_commands::db_err)?;
        crate::db::all_settings(&conn).map_err(crate::vault_commands::db_err)?
    };
    let secrets = secrets_now(&state);
    let about = About::here(crate::mcp::now_ms());
    let (entries, left_out) = gather(&data_dir(), &settings, &secrets, &about);
    let files: Vec<FileRow> = entries
        .iter()
        .map(|e| FileRow { name: e.name.clone(), kind: e.kind, bytes: e.text.len() as u64, removed: e.removed, masked: e.masked, withheld_lines: e.withheld_lines })
        .collect();
    let id = uuid::Uuid::new_v4().to_string();
    let date = crate::mcp::audit_time(about.at_ms).get(..10).unwrap_or("today").to_string();
    *prepared().lock().map_err(|e| e.to_string())? = Some((id.clone(), entries));
    Ok(Preview {
        id,
        total_bytes: files.iter().map(|f| f.bytes).sum(),
        files,
        suggested_name: format!("corelens-diagnostic-{date}.zip"),
        left_out: left_out.iter().map(|l| homeless(l.as_str())).collect(),
    })
}

/// Writes the bundle the preview `id` showed where the save dialog behind
/// `token` pointed. Each is spent by this.
#[tauri::command(async)]
pub fn diagnostic_bundle_save(state: State<'_, AppState>, token: String, id: String) -> Result<Saved, String> {
    let entries = {
        let mut slot = prepared().lock().map_err(|e| e.to_string())?;
        match slot.take() {
            Some((kept, entries)) if kept == id => entries,
            other => {
                *slot = other;
                return Err("That bundle is no longer prepared. Open Export diagnostic bundle again.".into());
            }
        }
    };
    let path = state.export_targets.take(&token)?;
    let bytes = zip(&entries)?;
    std::fs::write(&path, &bytes).map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    crate::applog::info("support", &format!("diagnostic bundle saved: {} files, {} bytes", entries.len(), bytes.len()));
    Ok(Saved { path: path.to_string_lossy().into_owned(), files: entries.len(), bytes: bytes.len() as u64 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const VAULT_CANARY: &str = "fixture-vault-canary-0001";
    const REMEMBERED_CANARY: &str = "fixture-remembered-canary-0002";
    const KEYWORD_CANARY: &str = "fixture-community-canary-0003";
    const SETTING_CANARY: &str = "fixture-setting-canary-0004";
    /// Not a secret: a crash report's own words, which go in.
    const CRASH_TEXT: &str = "fixture-crash-words-0005";
    const API_KEY: &str = "sk-ant-api03-FIXTUREfixtureFIXTUREfixture";

    fn about() -> About {
        About { version: "9.9.9".into(), edition: "direct".into(), schema_version: 1, document_version: 1, os: "testos x".into(), at_ms: 1_764_806_400_000 }
    }

    fn unzip(bytes: &[u8]) -> BTreeMap<String, String> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut out = BTreeMap::new();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap();
            let mut text = String::new();
            f.read_to_string(&mut text).unwrap();
            out.insert(f.name().unwrap().to_string(), text);
        }
        out
    }

    /// A data folder with everything a real one has, and canaries in the
    /// three places a bundle reads.
    fn data_folder() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        std::fs::create_dir_all(d.join("logs")).unwrap();
        std::fs::write(
            d.join("logs/corelens.log"),
            format!(
                "2026-12-04 10:00:00 UTC INFO [ai] started\n\
                 2026-12-04 10:00:01 UTC WARN [crawl] login {VAULT_CANARY} refused by 192.0.2.44 (00:11:22:33:44:55)\n\
                 2026-12-04 10:00:02 UTC WARN [test] a remembered {REMEMBERED_CANARY} and {API_KEY}\n\
                 snmp-server community {KEYWORD_CANARY} RO\n\
                 2026-12-04 10:00:03 UTC INFO [log] wrote /home/someone/.local/share/x\n"
            ),
        )
        .unwrap();
        std::fs::write(d.join("logs/corelens.log.1"), "2026-12-03 09:00:00 UTC INFO [ai] older line from 2001:db8::7\n").unwrap();
        std::fs::create_dir_all(d.join("crash")).unwrap();
        std::fs::write(d.join("crash/1764806400000.txt"), format!("Corelens Desktop AI crash report\nMessage: {CRASH_TEXT} and {VAULT_CANARY} at 198.51.100.9\n")).unwrap();
        std::fs::write(d.join("crash/core.dmp"), b"\0\0binary memory").unwrap();
        // What is in a data folder and never goes in a bundle.
        std::fs::write(d.join("corelens.db"), format!("SQLite {VAULT_CANARY}")).unwrap();
        std::fs::create_dir_all(d.join("diagnostics/crawl-1/replies/192.0.2.10")).unwrap();
        std::fs::write(d.join("diagnostics/crawl-1/replies/192.0.2.10/001-show-run.txt"), format!("enable secret {VAULT_CANARY}\n")).unwrap();
        std::fs::create_dir_all(d.join("sessions")).unwrap();
        std::fs::write(d.join("sessions/term.log"), format!("{VAULT_CANARY}\n")).unwrap();
        tmp
    }

    fn settings() -> HashMap<String, String> {
        HashMap::from([
            ("aiProvider".to_string(), "anthropic".to_string()),
            ("aiOllamaBaseUrl".to_string(), "http://192.0.2.5:11434".to_string()),
            ("aiExampleToken".to_string(), SETTING_CANARY.to_string()),
            ("aiSnowflakeAccount".to_string(), "fixture-account-0006".to_string()),
            ("sshExternalCommand".to_string(), format!("putty -pw {VAULT_CANARY} {{host}}")),
            ("iconLibraryDir".to_string(), "/home/someone/icons".to_string()),
            ("scanSubnets".to_string(), "192.0.2.0/24".to_string()),
            ("backupShowCommands".to_string(), "show run".to_string()),
        ])
    }

    fn bundle(dir: &Path) -> (BTreeMap<String, String>, Vec<String>) {
        let _turn = crate::applog::tests::TURN.lock().unwrap_or_else(|e| e.into_inner());
        crate::applog::remember_secret(REMEMBERED_CANARY);
        let secrets = Secrets::new(vec![VAULT_CANARY.into()]);
        let (entries, left_out) = gather(dir, &settings(), &secrets, &about());
        (unzip(&zip(&entries).unwrap()), left_out)
    }

    #[test]
    fn no_canary_secret_reaches_the_zip() {
        let tmp = data_folder();
        let (files, _) = bundle(tmp.path());
        let all: String = files.iter().map(|(n, t)| format!("{n}\n{t}\n")).collect();
        for canary in [VAULT_CANARY, REMEMBERED_CANARY, KEYWORD_CANARY, SETTING_CANARY, API_KEY, "fixture-account-0006"] {
            assert!(!all.contains(canary), "{canary} reached the bundle:\n{all}");
        }
        for address in ["192.0.2.44", "00:11:22:33:44:55", "2001:db8::7", "198.51.100.9", "192.0.2.5"] {
            assert!(!all.contains(address), "{address} reached the bundle:\n{all}");
        }
        assert!(!all.contains("/home/someone"), "a home folder reached the bundle:\n{all}");
        // What is not a secret stays, so the bundle is still worth reading.
        let log = &files["logs/corelens.log"];
        assert!(log.contains("[ai] started") && log.contains("refused by <address>") && log.contains(MARK), "{log}");
        let crash = &files["crash/1764806400000.txt"];
        assert!(crash.contains("crash report") && crash.contains(CRASH_TEXT) && !crash.contains(VAULT_CANARY), "{crash}");
        let settings = &files["settings.json"];
        assert!(settings.contains("\"aiProvider\": \"anthropic\"") && settings.contains("http://<address>:11434"), "{settings}");
        assert!(settings.contains(&format!("\"aiExampleToken\": \"{MARK}\"")), "a secret by its name keeps its name, not its value: {settings}");
        assert!(!settings.contains("scanSubnets") && !settings.contains("backupShowCommands"), "a project's settings stay out: {settings}");
    }

    #[test]
    fn the_zip_holds_only_the_expected_files() {
        let tmp = data_folder();
        let (files, left_out) = bundle(tmp.path());
        let names: Vec<&str> = files.keys().map(String::as_str).collect();
        assert_eq!(names, ["README.txt", "crash/1764806400000.txt", "logs/corelens.log", "logs/corelens.log.1", "settings.json", "system.txt"]);
        assert!(left_out.iter().any(|l| l.starts_with("core.dmp: not a text file")), "{left_out:?}");
        let readme = &files["README.txt"];
        assert!(readme.contains("did not send it anywhere") && readme.contains("logs/corelens.log") && readme.contains("core.dmp"), "{readme}");
        let system = &files["system.txt"];
        assert!(system.contains("Corelens Desktop AI 9.9.9") && system.contains("Edition: direct") && system.contains("testos x"), "{system}");
    }

    #[test]
    fn a_missing_folder_is_not_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("never-made");
        let (files, _) = bundle(&gone);
        let names: Vec<&str> = files.keys().map(String::as_str).collect();
        assert_eq!(names, ["README.txt", "settings.json", "system.txt"]);
        assert!(files["README.txt"].contains("(no log files were found)") && files["README.txt"].contains("(no crash reports were found)"));
    }

    #[test]
    fn a_line_that_cannot_be_made_safe_is_left_out_and_the_rest_kept() {
        let c = clean("first line\nnote $9$ab\nlast line\n", &Secrets::default());
        assert_eq!(c.withheld_lines, 1);
        assert_eq!(c.text, format!("first line\n{WITHHELD_LINE}\nlast line\n"));
    }

    #[test]
    fn addresses_are_masked_and_what_only_looks_like_one_is_not() {
        let out = mask_addresses("from 10.1.2.3/24 and fe80::1, mac aabb.ccdd.eeff at 12:30:45 in 2.22.16; std::io::Error; to 192.0.2.1. via 192.0.2.7:22");
        assert_eq!(out, "from <address> and <address>, mac <address> at 12:30:45 in 2.22.16; std::io::Error; to <address>. via <address>:22");
    }

    #[test]
    fn a_crash_report_found_at_the_top_of_the_data_folder_goes_in() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("panic-1.log"), "panicked\n").unwrap();
        std::fs::write(tmp.path().join("app.crash"), "crashed\n").unwrap();
        std::fs::write(tmp.path().join("notes.txt"), "not a crash\n").unwrap();
        let (files, _) = bundle(tmp.path());
        assert!(files.contains_key("crash/panic-1.log") && files.contains_key("crash/app.crash") && !files.keys().any(|k| k.contains("notes")), "{:?}", files.keys());
    }
}
