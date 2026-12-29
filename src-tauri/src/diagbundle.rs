//! The diagnostic bundle: one `.zip` a person saves where they choose and
//! passes on by hand when something has gone wrong. Corelens sends it
//! nowhere.
//!
//! **What it holds.** The app's log files (`logs/`), the crash reports
//! found in the data folder (`crash/`), the version and system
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

use corelens_diagnose::report::counted;
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use serde::Serialize;
use tauri::State;

use crate::commands::AppState;
/// Addresses are masked and home folders cut exactly as a crash report's
/// own words are, with the same mark where an address was.
pub use crate::crashreport::{
    homeless, homeless_counted, mask_addresses, MaskCounts, Masker, ADDRESS, OTHER_HOME,
};
use crate::mcp::redact::{self, Secrets, MARK};

/// What stands where a line was that could not be made safe.
pub const WITHHELD_LINE: &str =
    "<line withheld by corelens: it still looked as if it held a secret>";
/// Folders under the data folder whose text files are crash reports.
const CRASH_FOLDERS: [&str; 3] = [crate::crashreport::FOLDER, "crashes", "crash-reports"];
/// How many crash reports go in, the newest.
pub const CRASH_REPORTS_KEPT: usize = crate::crashreport::KEPT;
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
    /// Home folders cut (`~`, or another account's [`OTHER_HOME`]).
    pub homes: usize,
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
    pub homes: usize,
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
    pub schema_version: i64,
    pub document_version: i64,
    pub os: String,
    pub at_ms: i64,
}

impl About {
    pub fn here(at_ms: i64) -> About {
        About {
            version: env!("CARGO_PKG_VERSION").into(),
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
        std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|t| {
                t.lines().find_map(|l| {
                    l.strip_prefix("PRETTY_NAME=")
                        .map(|v| v.trim().trim_matches('"').to_string())
                })
            })
    } else if cfg!(target_os = "macos") {
        std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
            .ok()
            .and_then(|t| {
                let re = Regex::new(r"<key>ProductVersion</key>\s*<string>([^<]{1,40})</string>")
                    .ok()?;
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
    pub homes: usize,
}

/// `text` through every net: the log's scrub, the configuration scrub, the
/// gate with the vault's secrets (a line at a time where the whole would be
/// withheld), then addresses masked and home folders cut.
pub fn clean(text: &str, secrets: &Secrets) -> Cleaned {
    let addresses_before = text.matches(ADDRESS).count();
    let c = clean_secrets(text, secrets);
    let out = mask_addresses(&c.text);
    Cleaned {
        masked: out
            .matches(ADDRESS)
            .count()
            .saturating_sub(addresses_before),
        text: out,
        ..c
    }
}

/// `text` through every net for secrets, and home folders cut, with its
/// addresses left as they are: a report the person may choose to pass on
/// unmasked is made safe with this, and masked after if they keep the mask.
pub fn clean_secrets(text: &str, secrets: &Secrets) -> Cleaned {
    let marks_before = text.matches(MARK).count();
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
    let (out, homes) = homeless_counted(&gated);
    Cleaned {
        removed: out.matches(MARK).count().saturating_sub(marks_before),
        masked: 0,
        withheld_lines,
        homes,
        text: out,
    }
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
            name.ends_with(".log")
                || name
                    .rsplit_once(".log.")
                    .is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    out.sort_by_key(|p| {
        let name = file_name(p);
        let n = name
            .rsplit_once(".log.")
            .and_then(|(_, n)| n.parse::<u32>().ok())
            .unwrap_or(0);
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
            left_out.push(format!(
                "{}: not a text file, so it cannot be checked for secrets",
                file_name(&p)
            ));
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
        left_out.push(format!(
            "{} older crash reports: only the newest {CRASH_REPORTS_KEPT} go in",
            found.len() - CRASH_REPORTS_KEPT
        ));
        found.truncate(CRASH_REPORTS_KEPT);
    }
    found
}

fn is_text(p: &Path) -> bool {
    p.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|e| TEXT.contains(&e.as_str()))
}

/// The regular files directly in `dir`; links are not followed. A folder
/// that is not there has none.
fn regular_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .collect()
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A name safe inside the zip: letters, digits, dots, dashes and
/// underscores, never a folder of its own.
fn entry_name(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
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
pub fn gather(
    data_dir: &Path,
    settings: &std::collections::HashMap<String, String>,
    secrets: &Secrets,
    about: &About,
) -> (Vec<Entry>, Vec<String>) {
    let mut entries = Vec::new();
    let mut left_out = Vec::new();

    let file = |name: String, kind: Kind, raw: &str, entries: &mut Vec<Entry>| {
        let c = clean(raw, secrets);
        entries.push(Entry {
            name,
            kind,
            text: c.text,
            removed: c.removed,
            masked: c.masked,
            withheld_lines: c.withheld_lines,
            homes: c.homes,
        });
    };

    for p in log_files(data_dir) {
        match read_tail(&p, LOG_LIMIT) {
            Some((text, cut)) => {
                if cut {
                    left_out.push(format!(
                        "the start of {}: only its last {} MB go in",
                        file_name(&p),
                        LOG_LIMIT / (1024 * 1024)
                    ));
                }
                file(
                    format!("logs/{}", entry_name(&file_name(&p))),
                    Kind::Log,
                    &text,
                    &mut entries,
                );
            }
            None => left_out.push(format!("{}: could not be read as text", file_name(&p))),
        }
    }
    let mut crash_names = std::collections::HashSet::new();
    for p in crash_files(data_dir, &mut left_out) {
        match read_tail(&p, CRASH_REPORT_LIMIT) {
            Some((text, cut)) => {
                if cut {
                    left_out.push(format!(
                        "the start of {}: only its last {} MB go in",
                        file_name(&p),
                        CRASH_REPORT_LIMIT / (1024 * 1024)
                    ));
                }
                let mut name = format!("crash/{}", entry_name(&file_name(&p)));
                let mut n = 2;
                while !crash_names.insert(name.clone()) {
                    name = format!("crash/{n}-{}", entry_name(&file_name(&p)));
                    n += 1;
                }
                file(name, Kind::Crash, &text, &mut entries);
            }
            None => left_out.push(format!(
                "{}: not a text file, so it cannot be checked for secrets",
                file_name(&p)
            )),
        }
    }

    file(
        "system.txt".into(),
        Kind::System,
        &system_text(about, data_dir),
        &mut entries,
    );

    let (settings_json, project_keys) = settings_text(settings, secrets);
    if !project_keys.is_empty() {
        left_out.push(format!(
            "{} settings that belong to a project (addresses, folders, command lists): {}",
            project_keys.len(),
            project_keys.join(", ")
        ));
    }
    // Already cleaned value by value; the whole goes through the nets once
    // more. Its counts are of the whole, since nothing in it was a mark
    // before.
    file(
        "settings.json".into(),
        Kind::Settings,
        &settings_json,
        &mut entries,
    );
    if let Some(e) = entries.last_mut() {
        e.removed = e.text.matches(MARK).count();
        e.masked = e.text.matches(ADDRESS).count();
    }

    let readme = readme(about, &entries, &left_out);
    entries.push(Entry {
        name: "README.txt".into(),
        kind: Kind::Readme,
        text: readme,
        removed: 0,
        masked: 0,
        withheld_lines: 0,
        homes: 0,
    });
    (entries, left_out)
}

fn system_text(about: &About, data_dir: &Path) -> String {
    format!(
        "Corelens Desktop AI {}\nSystem: {}\nDatabase schema: {}\nDocument version: {}\nData folder: {}\nBundle written: {}\n",
        about.version,
        about.os,
        about.schema_version,
        about.document_version,
        data_dir.display(),
        crate::mcp::audit_time(about.at_ms),
    )
}

/// This computer's settings as JSON, each value cleaned, a secret's value
/// removed by its name; and the names of those left out as a project's.
fn settings_text(
    settings: &std::collections::HashMap<String, String>,
    secrets: &Secrets,
) -> (String, Vec<String>) {
    let mut kept = BTreeMap::new();
    let mut project = Vec::new();
    for (key, value) in settings {
        if crate::db::is_project_key(key) {
            project.push(key.clone());
            continue;
        }
        let shown = if secret_by_name(key) {
            MARK.to_string()
        } else {
            clean(value, secrets).text
        };
        kept.insert(key.clone(), shown);
    }
    project.sort();
    let doc = serde_json::json!({
        "about": "This computer's Corelens settings. A value whose name says it is a secret or an account is removed; settings that belong to a project are left out.",
        "settings": kept,
    });
    (
        serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n",
        project,
    )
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
    out.push_str(
        "Corelens Desktop AI diagnostic bundle\n=====================================\n\n",
    );
    out.push_str(&format!(
        "Written {} by Corelens Desktop AI {}.\n\nThis bundle was made on this computer and saved where you chose. Corelens did not send it anywhere and does not upload crash reports or logs; pass it on yourself if you want someone to read it.\n\n",
        crate::mcp::audit_time(about.at_ms),
        about.version,
    ));
    out.push_str("What is in it\n-------------\n");
    for e in entries {
        let what = match e.kind {
            Kind::Log => "the app's log",
            Kind::Crash => "a crash report",
            Kind::System => "the version and system",
            Kind::Settings => "this computer's settings",
            Kind::Readme => "this file",
        };
        out.push_str(&format!(
            "  {}  ({}, {})\n",
            e.name,
            what,
            size(e.text.len())
        ));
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
    let homes: usize = entries.iter().map(|e| e.homes).sum();
    out.push_str("What was removed\n----------------\n");
    out.push_str(&format!(
        "Every file passed the same redaction Corelens applies to its log and to what it gives an AI assistant, before it was written here:\n\
  - passwords, secrets, community strings, keys and pre-shared keys, known by their keyword, and private-key blocks, crypt hashes and API keys, known by their shape: each replaced with {MARK};\n\
  - every secret held in the unlocked vault and every provider key in the system keychain, by value, wherever it stood;\n\
  - IPv4, IPv6 and MAC addresses: each replaced with {ADDRESS};\n\
  - the home folder of the account Corelens ran under: replaced with ~, and any other account's home folder with {OTHER_HOME}, so no account's name is left;\n\
  - a line that still looked as if it held a secret: left out whole.\n\
In this bundle: {} removed, {} masked, {} replaced, {} left out.\n\n\
Not in this bundle at all: your projects and diagrams, the vault and saved logins, the database, any device's output or configuration, the AI conversations and audit record, and memory dumps.\n",
        counted(removed, "secret", "secrets"),
        counted(masked, "address", "addresses"),
        counted(homes, "home folder", "home folders"),
        counted(withheld, "line", "lines"),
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
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for e in entries {
            w.start_file(e.name.as_str(), opts)
                .map_err(|e| e.to_string())?;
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
    values.extend(
        crate::mcp::vault_secrets(state)
            .values()
            .map(str::to_string),
    );
    Secrets::new(values)
}

fn data_dir() -> PathBuf {
    crate::applog::dir()
        .and_then(|d| d.parent().map(Path::to_path_buf))
        .unwrap_or_else(crate::db::data_dir)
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
        .map(|e| FileRow {
            name: e.name.clone(),
            kind: e.kind,
            bytes: e.text.len() as u64,
            removed: e.removed,
            masked: e.masked,
            withheld_lines: e.withheld_lines,
            homes: e.homes,
        })
        .collect();
    let id = uuid::Uuid::new_v4().to_string();
    let date = crate::mcp::audit_time(about.at_ms)
        .get(..10)
        .unwrap_or("today")
        .to_string();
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
pub fn diagnostic_bundle_save(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> Result<Saved, String> {
    let entries = {
        let mut slot = prepared().lock().map_err(|e| e.to_string())?;
        match slot.take() {
            Some((kept, entries)) if kept == id => entries,
            other => {
                *slot = other;
                return Err(
                    "That bundle is no longer prepared. Open Export diagnostic bundle again."
                        .into(),
                );
            }
        }
    };
    let path = state.export_targets.take(&token)?;
    let bytes = zip(&entries)?;
    std::fs::write(&path, &bytes)
        .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    crate::applog::info(
        "support",
        &format!(
            "diagnostic bundle saved: {} files, {} bytes",
            entries.len(),
            bytes.len()
        ),
    );
    Ok(Saved {
        path: path.to_string_lossy().into_owned(),
        files: entries.len(),
        bytes: bytes.len() as u64,
    })
}

// ------------------------------------------- a report passed on as text

/// How many of the newest crash reports a problem report carries.
pub const PROBLEM_CRASHES: usize = 3;

/// A crash report or a problem report, prepared to be copied or saved:
/// `text` is exactly what leaves, and is what the person is shown.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextReport {
    pub id: String,
    pub text: String,
    pub suggested_name: String,
    /// Whether addresses and names were masked.
    pub masked: bool,
    pub mask_counts: MaskCounts,
    /// Secrets removed (each a mark where one stood).
    pub removed: usize,
    /// Lines left out whole.
    pub withheld_lines: usize,
}

/// The crash report a start offers: the newest the person has not been
/// shown, and how many there are.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingCrash {
    pub name: String,
    pub written_ms: i64,
    pub unseen: usize,
}

/// `raw` made safe to pass on: every net for secrets, then, with `mask`,
/// addresses and the names given replaced with placeholders.
pub fn finish(raw: &str, secrets: &Secrets, mask: Option<&[String]>) -> (Cleaned, MaskCounts) {
    let mut c = clean_secrets(raw, secrets);
    let mut counts = MaskCounts::default();
    if let Some(names) = mask {
        let mut masker = Masker::new(names);
        c.text = masker.mask(&c.text);
        counts = masker.counts();
    }
    (c, counts)
}

/// The newest report in `dir` written after `seen`, with how many there are.
pub fn pending_in(dir: &Path, seen: Option<&str>) -> Option<PendingCrash> {
    let unseen = crate::crashreport::unseen(dir, seen);
    let newest = unseen.last()?;
    let written_ms = std::fs::metadata(newest)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Some(PendingCrash {
        name: file_name(newest),
        written_ms,
        unseen: unseen.len(),
    })
}

/// The crash report `name` in `dir`, before it is made safe to pass on.
pub fn crash_report_raw(dir: &Path, name: &str) -> Result<String, String> {
    let path = crate::crashreport::by_name(dir, name)?;
    read_tail(&path, CRASH_REPORT_LIMIT)
        .map(|(text, _)| text)
        .ok_or_else(|| "That crash report could not be read as text.".to_string())
}

/// The last `n` lines of the app's own log, across its rotations, oldest
/// first.
fn last_log_lines(data_dir: &Path, n: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in log_files(data_dir)
        .into_iter()
        .filter(|p| file_name(p).starts_with(crate::applog::FILE_NAME))
    {
        if out.len() >= n {
            break;
        }
        let Some((text, _)) = read_tail(&p, LOG_LIMIT) else {
            continue;
        };
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let older = lines.split_off(lines.len().saturating_sub(n - out.len()));
        out.splice(0..0, older);
    }
    out
}

/// A problem report, before it is made safe to pass on: the version
/// and system; the names of the settings this computer has, never
/// their values; the last lines of the log; and the newest crash reports.
pub fn problem_report_raw(data_dir: &Path, setting_names: &[String], about: &About) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "Corelens Desktop AI problem report");
    let _ = writeln!(
        out,
        "Made {} on this computer. Corelens sends it nowhere; it leaves only if you pass it on.",
        crate::mcp::audit_time(about.at_ms)
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "Version: {}", about.version);
    let _ = writeln!(out, "System: {}", about.os);
    let _ = writeln!(out, "Database schema: {}", about.schema_version);
    let _ = writeln!(out);
    let mut names: Vec<&String> = setting_names.iter().collect();
    names.sort();
    let _ = writeln!(
        out,
        "Settings on this computer ({}), by name only, without their values:",
        names.len()
    );
    for n in names {
        let _ = writeln!(out, "  {n}");
    }
    let _ = writeln!(out);
    let lines = last_log_lines(data_dir, crate::crashreport::LOG_LINES);
    let _ = writeln!(out, "Last log lines ({}):", lines.len());
    for l in &lines {
        let _ = writeln!(out, "  {l}");
    }
    let _ = writeln!(out);
    let mut ignored = Vec::new();
    let crashes = crash_files(data_dir, &mut ignored);
    let shown = crashes.len().min(PROBLEM_CRASHES);
    let _ = writeln!(
        out,
        "Crash reports: the newest {shown} of {}",
        crashes.len()
    );
    for p in crashes.iter().take(PROBLEM_CRASHES) {
        let _ = writeln!(out);
        let _ = writeln!(out, "----- {} -----", file_name(p));
        match read_tail(p, CRASH_REPORT_LIMIT) {
            Some((text, _)) => out.push_str(text.trim_end()),
            None => out.push_str("(not text, so it is left out)"),
        }
        let _ = writeln!(out);
    }
    out
}

/// The report the last preview showed, until it is saved once.
fn prepared_text() -> &'static Mutex<Option<(String, String)>> {
    static P: OnceLock<Mutex<Option<(String, String)>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

/// Keeps `raw`, made safe, as the report to save, and returns what the
/// person is shown.
fn prepare_text(
    state: &AppState,
    raw: &str,
    mask: bool,
    names: &[String],
    suggested_name: String,
) -> Result<TextReport, String> {
    let secrets = secrets_now(state);
    let (c, mask_counts) = finish(raw, &secrets, mask.then_some(names));
    let id = uuid::Uuid::new_v4().to_string();
    *prepared_text().lock().map_err(|e| e.to_string())? = Some((id.clone(), c.text.clone()));
    Ok(TextReport {
        id,
        text: c.text,
        suggested_name,
        masked: mask,
        mask_counts,
        removed: c.removed,
        withheld_lines: c.withheld_lines,
    })
}

fn seen_report(state: &AppState) -> Result<Option<String>, String> {
    let conn = state.db.lock().map_err(crate::vault_commands::db_err)?;
    Ok(crate::db::all_settings(&conn)
        .map_err(crate::vault_commands::db_err)?
        .remove(crate::crashreport::SEEN_SETTING))
}

fn crash_dir() -> PathBuf {
    crate::crashreport::dir().unwrap_or_else(|| data_dir().join(crate::crashreport::FOLDER))
}

/// The crash report this start offers, if one was written since the person
/// last dealt with one.
#[tauri::command(async)]
pub fn crash_report_pending(state: State<'_, AppState>) -> Result<Option<PendingCrash>, String> {
    let seen = seen_report(&state)?;
    Ok(pending_in(&crash_dir(), seen.as_deref()))
}

/// The crash report `name`, made safe and, with `mask`, with its addresses
/// and `names` (the open project's devices) masked: exactly what Copy and
/// Save pass on.
#[tauri::command(async)]
pub fn crash_report_preview(
    state: State<'_, AppState>,
    name: String,
    mask: bool,
    names: Vec<String>,
) -> Result<TextReport, String> {
    let raw = crash_report_raw(&crash_dir(), &name)?;
    let stem = name.trim_end_matches(".txt");
    prepare_text(
        &state,
        &raw,
        mask,
        &names,
        format!("corelens-crash-{stem}.txt"),
    )
}

/// A problem report, made safe and, with `mask`, masked: exactly what Copy
/// and Save pass on.
#[tauri::command(async)]
pub fn problem_report_preview(
    state: State<'_, AppState>,
    mask: bool,
    names: Vec<String>,
) -> Result<TextReport, String> {
    let setting_names: Vec<String> = {
        let conn = state.db.lock().map_err(crate::vault_commands::db_err)?;
        crate::db::all_settings(&conn)
            .map_err(crate::vault_commands::db_err)?
            .into_keys()
            .collect()
    };
    let about = About::here(crate::mcp::now_ms());
    let raw = problem_report_raw(&data_dir(), &setting_names, &about);
    let date = crate::mcp::audit_time(about.at_ms)
        .get(..10)
        .unwrap_or("today")
        .to_string();
    prepare_text(
        &state,
        &raw,
        mask,
        &names,
        format!("corelens-problem-report-{date}.txt"),
    )
}

/// Writes the report the preview `id` showed where the save dialog behind
/// `token` pointed. Each is spent by this.
#[tauri::command(async)]
pub fn text_report_save(
    state: State<'_, AppState>,
    token: String,
    id: String,
) -> Result<Saved, String> {
    let text = {
        let mut slot = prepared_text().lock().map_err(|e| e.to_string())?;
        match slot.take() {
            Some((kept, text)) if kept == id => text,
            other => {
                *slot = other;
                return Err("That report is no longer prepared. Open it again.".into());
            }
        }
    };
    let path = state.export_targets.take(&token)?;
    std::fs::write(&path, &text).map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    crate::applog::info("support", &format!("report saved: {} bytes", text.len()));
    Ok(Saved {
        path: path.to_string_lossy().into_owned(),
        files: 1,
        bytes: text.len() as u64,
    })
}

/// Deletes the crash report `name` from this computer.
#[tauri::command(async)]
pub fn crash_report_delete(name: String) -> Result<(), String> {
    let path = crate::crashreport::by_name(&crash_dir(), &name)?;
    std::fs::remove_file(&path)
        .map_err(|e| format!("The crash report could not be deleted: {e}"))?;
    crate::applog::info("support", "a crash report was deleted");
    Ok(())
}

/// The crash report `name` and every one before it are not offered at a
/// start again. They stay on this computer.
#[tauri::command(async)]
pub fn crash_report_dismiss(state: State<'_, AppState>, name: String) -> Result<(), String> {
    crate::crashreport::by_name(&crash_dir(), &name)?;
    let conn = state.db.lock().map_err(crate::vault_commands::db_err)?;
    let seen = crate::db::all_settings(&conn)
        .map_err(crate::vault_commands::db_err)?
        .remove(crate::crashreport::SEEN_SETTING);
    if seen.as_deref().is_none_or(|s| name.as_str() > s) {
        crate::db::set_setting(&conn, crate::crashreport::SEEN_SETTING, Some(&name))
            .map_err(crate::vault_commands::db_err)?;
    }
    Ok(())
}

/// Opens the folder the app's log is written in, in the system's file
/// manager.
#[tauri::command(async)]
pub fn open_log_folder() -> Result<(), String> {
    let dir = crate::applog::dir().unwrap_or_else(|| data_dir().join("logs"));
    std::fs::create_dir_all(&dir).map_err(|e| {
        crate::applog::warn("support", &format!("log folder not made: {e}"));
        log_folder_words(&dir, false)
    })?;
    open::that(&dir).map_err(|e| {
        crate::applog::warn("support", &format!("log folder not shown: {e}"));
        log_folder_words(&dir, true)
    })
}

/// Why the log folder is not on the screen, in one sentence that says where
/// it is, so it can be found by hand; the system's own words go to the log.
fn log_folder_words(dir: &Path, made: bool) -> String {
    if made {
        format!(
            "The log folder could not be shown: this computer has no program set to open folders. It is {}.",
            dir.display()
        )
    } else {
        format!(
            "The log folder could not be made at {}: this account may not write there.",
            dir.display()
        )
    }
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
    /// What the kept copy's files hold in these tests.
    const KEPT_CANARY: &str = "FIXTURE-kept-copy-canary";

    fn about() -> About {
        About {
            version: "9.9.9".into(),
            schema_version: 1,
            document_version: 1,
            os: "testos x".into(),
            at_ms: 1_764_806_400_000,
        }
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
        std::fs::write(
            d.join("logs/corelens.log.1"),
            "2026-12-03 09:00:00 UTC INFO [ai] older line from 2001:db8::7\n",
        )
        .unwrap();
        std::fs::create_dir_all(d.join("crash")).unwrap();
        std::fs::write(d.join("crash/1764806400000.txt"), format!("Corelens Desktop AI crash report\nMessage: {CRASH_TEXT} and {VAULT_CANARY} at 198.51.100.9\n")).unwrap();
        std::fs::write(d.join("crash/core.dmp"), b"\0\0binary memory").unwrap();
        // What is in a data folder and never goes in a bundle.
        std::fs::write(d.join("corelens.db"), format!("SQLite {VAULT_CANARY}")).unwrap();
        // What an earlier version kept before an update: a copy of the
        // data, its record, and data set aside.
        let kept = d.join("before-update");
        std::fs::create_dir_all(&kept).unwrap();
        for name in [
            "data-before-9.9.9-1764806400000.db",
            "data-set-aside-from-9.9.9.db",
            "kept.json",
        ] {
            std::fs::write(kept.join(name), format!("{KEPT_CANARY} {VAULT_CANARY}\n")).unwrap();
        }
        std::fs::create_dir_all(d.join("diagnostics/crawl-1/replies/192.0.2.10")).unwrap();
        std::fs::write(
            d.join("diagnostics/crawl-1/replies/192.0.2.10/001-show-run.txt"),
            format!("enable secret {VAULT_CANARY}\n"),
        )
        .unwrap();
        std::fs::create_dir_all(d.join("sessions")).unwrap();
        std::fs::write(d.join("sessions/term.log"), format!("{VAULT_CANARY}\n")).unwrap();
        tmp
    }

    fn settings() -> HashMap<String, String> {
        HashMap::from([
            ("aiProvider".to_string(), "anthropic".to_string()),
            (
                "aiOllamaBaseUrl".to_string(),
                "http://192.0.2.5:11434".to_string(),
            ),
            ("aiExampleToken".to_string(), SETTING_CANARY.to_string()),
            (
                "aiSnowflakeAccount".to_string(),
                "fixture-account-0006".to_string(),
            ),
            (
                "sshExternalCommand".to_string(),
                format!("putty -pw {VAULT_CANARY} {{host}}"),
            ),
            (
                "iconLibraryDir".to_string(),
                "/home/someone/icons".to_string(),
            ),
            ("scanSubnets".to_string(), "192.0.2.0/24".to_string()),
            ("backupShowCommands".to_string(), "show run".to_string()),
        ])
    }

    fn bundle(dir: &Path) -> (BTreeMap<String, String>, Vec<String>) {
        let _turn = crate::applog::tests::TURN
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::applog::remember_secret(REMEMBERED_CANARY);
        let secrets = Secrets::new(vec![VAULT_CANARY.into()]);
        let (entries, left_out) = gather(dir, &settings(), &secrets, &about());
        (unzip(&zip(&entries).unwrap()), left_out)
    }

    /// An earlier version kept a copy of the data before an update, and
    /// set data aside, in a folder of the data folder. Those files hold
    /// everything the database held. The folder is not looked into: nothing of it is in a bundle, by name or by content,
    /// nor listed as left out.
    #[test]
    fn the_copy_kept_before_an_update_never_reaches_the_zip() {
        let tmp = data_folder();
        assert!(tmp
            .path()
            .join("before-update/data-before-9.9.9-1764806400000.db")
            .is_file());
        let (files, left_out) = bundle(tmp.path());
        for (name, text) in &files {
            for part in ["before-update", "data-before", "set-aside", "kept.json"] {
                assert!(!name.contains(part), "{name} is in the bundle");
                // The folder's path is named nowhere either, but for the
                // data folder it is in.
                assert!(!text.contains(part), "{name} names {part}:\n{text}");
            }
            assert!(!text.contains(KEPT_CANARY), "{name} holds the copy's text");
        }
        assert!(
            left_out
                .iter()
                .all(|l| !l.contains("data-before") && !l.contains("set-aside")),
            "{left_out:?}"
        );
    }

    #[test]
    fn no_canary_secret_reaches_the_zip() {
        let tmp = data_folder();
        let (files, _) = bundle(tmp.path());
        let all: String = files.iter().map(|(n, t)| format!("{n}\n{t}\n")).collect();
        for canary in [
            VAULT_CANARY,
            REMEMBERED_CANARY,
            KEYWORD_CANARY,
            SETTING_CANARY,
            API_KEY,
            "fixture-account-0006",
        ] {
            assert!(!all.contains(canary), "{canary} reached the bundle:\n{all}");
        }
        for address in [
            "192.0.2.44",
            "00:11:22:33:44:55",
            "2001:db8::7",
            "198.51.100.9",
            "192.0.2.5",
        ] {
            assert!(
                !all.contains(address),
                "{address} reached the bundle:\n{all}"
            );
        }
        assert!(
            !all.contains("/home/someone"),
            "a home folder reached the bundle:\n{all}"
        );
        // What is not a secret stays, so the bundle is still worth reading.
        let log = &files["logs/corelens.log"];
        assert!(
            log.contains("[ai] started")
                && log.contains("refused by <address>")
                && log.contains(MARK),
            "{log}"
        );
        let crash = &files["crash/1764806400000.txt"];
        assert!(
            crash.contains("crash report")
                && crash.contains(CRASH_TEXT)
                && !crash.contains(VAULT_CANARY),
            "{crash}"
        );
        let settings = &files["settings.json"];
        assert!(
            settings.contains("\"aiProvider\": \"anthropic\"")
                && settings.contains("http://<address>:11434"),
            "{settings}"
        );
        assert!(
            settings.contains(&format!("\"aiExampleToken\": \"{MARK}\"")),
            "a secret by its name keeps its name, not its value: {settings}"
        );
        assert!(
            !settings.contains("scanSubnets") && !settings.contains("backupShowCommands"),
            "a project's settings stay out: {settings}"
        );
    }

    #[test]
    fn the_zip_holds_only_the_expected_files() {
        let tmp = data_folder();
        let (files, left_out) = bundle(tmp.path());
        let names: Vec<&str> = files.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "README.txt",
                "crash/1764806400000.txt",
                "logs/corelens.log",
                "logs/corelens.log.1",
                "settings.json",
                "system.txt"
            ]
        );
        assert!(
            left_out
                .iter()
                .any(|l| l.starts_with("core.dmp: not a text file")),
            "{left_out:?}"
        );
        let readme = &files["README.txt"];
        assert!(
            readme.contains("did not send it anywhere")
                && readme.contains("logs/corelens.log")
                && readme.contains("core.dmp"),
            "{readme}"
        );
        let system = &files["system.txt"];
        assert!(
            system.contains("Corelens Desktop AI 9.9.9") && system.contains("testos x"),
            "{system}"
        );
    }

    #[test]
    fn the_log_folder_not_shown_is_said_once_with_where_it_is() {
        let dir = Path::new("/example/data/logs");
        let said = log_folder_words(dir, true);
        assert_eq!(said.matches("could not be").count(), 1, "{said}");
        assert!(
            said.contains("/example/data/logs")
                && !said.contains("ExitStatus")
                && !said.contains("xdg-open"),
            "{said}"
        );
    }

    #[test]
    fn a_missing_folder_is_not_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("never-made");
        let (files, _) = bundle(&gone);
        let names: Vec<&str> = files.keys().map(String::as_str).collect();
        assert_eq!(names, ["README.txt", "settings.json", "system.txt"]);
        assert!(
            files["README.txt"].contains("(no log files were found)")
                && files["README.txt"].contains("(no crash reports were found)")
        );
    }

    #[test]
    fn a_data_folder_in_a_home_folder_is_cut_once_and_the_list_says_so() {
        // A data folder below a folder called home inside another account's
        // home: the account's name goes, the inner folder stays, and the
        // file's row counts what was replaced.
        let dir = Path::new("/home/someone/runs/r1/home/.local/share/Example");
        let (entries, _) = gather(dir, &settings(), &Secrets::default(), &about());
        let system = entries.iter().find(|e| e.name == "system.txt").unwrap();
        assert!(
            system.text.contains(&format!(
                "Data folder: {OTHER_HOME}/runs/r1/home/.local/share/Example\n"
            )),
            "{}",
            system.text
        );
        assert!(!system.text.contains("someone"), "{}", system.text);
        assert_eq!(system.homes, 1, "{}", system.text);
        let readme = entries.iter().find(|e| e.name == "README.txt").unwrap();
        let homes: usize = entries.iter().map(|e| e.homes).sum();
        assert!(homes >= 1, "{entries:?}");
        assert!(
            readme.text.contains(&format!(
                "{} replaced",
                counted(homes, "home folder", "home folders")
            )),
            "{}",
            readme.text
        );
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
        assert!(
            files.contains_key("crash/panic-1.log")
                && files.contains_key("crash/app.crash")
                && !files.keys().any(|k| k.contains("notes")),
            "{:?}",
            files.keys()
        );
    }

    #[test]
    fn a_report_the_panic_hook_wrote_goes_in() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(crate::crashreport::FOLDER);
        let at = 1_764_806_400_123;
        let written = crate::crashreport::write_report(
            &dir,
            &format!("Corelens Desktop AI crash report\nMessage: {CRASH_TEXT} at 192.0.2.9:443\n"),
            at,
        )
        .unwrap();
        let name = format!("crash/{}", written.file_name().unwrap().to_string_lossy());
        let (files, _) = bundle(tmp.path());
        let report = files
            .get(&name)
            .unwrap_or_else(|| panic!("{name} not in {:?}", files.keys()));
        assert!(
            report.contains(CRASH_TEXT)
                && report.contains("<address>:443")
                && !report.contains("192.0.2.9"),
            "{report}"
        );
    }

    // ------------------------------------------- reports passed on as text

    const HOSTNAME_CANARY: &str = "canary-core-sw9";
    const DEVICE_ADDRESS: &str = "192.0.2.231";

    /// The data folder above, with a device's own words in its log, as a
    /// reply quoted in an error would put them there.
    fn data_folder_with_a_device() -> tempfile::TempDir {
        let tmp = data_folder();
        let log = tmp.path().join("logs/corelens.log");
        let mut text = std::fs::read_to_string(&log).unwrap();
        text.push_str(&format!("2026-12-04 10:00:04 UTC WARN [crawl] {HOSTNAME_CANARY} at {DEVICE_ADDRESS} sent a reply that could not be read: hostname {HOSTNAME_CANARY}\n"));
        std::fs::write(&log, text).unwrap();
        tmp
    }

    fn problem_report(dir: &Path, mask: bool) -> (Cleaned, MaskCounts) {
        let _turn = crate::applog::tests::TURN
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::applog::remember_secret(REMEMBERED_CANARY);
        let names: Vec<String> = settings().into_keys().collect();
        let raw = problem_report_raw(dir, &names, &about());
        let devices = vec![HOSTNAME_CANARY.to_string(), "x".to_string()];
        finish(
            &raw,
            &Secrets::new(vec![VAULT_CANARY.into()]),
            mask.then_some(devices.as_slice()),
        )
    }

    #[test]
    fn a_problem_report_names_the_settings_and_carries_no_value_and_no_secret() {
        let tmp = data_folder_with_a_device();
        let (c, counts) = problem_report(tmp.path(), true);
        let text = &c.text;
        for want in [
            "problem report",
            "sends it nowhere",
            "Version: 9.9.9",
            "System: testos x",
            "aiProvider",
            "scanSubnets",
            "iconLibraryDir",
            "Last log lines (",
            "[ai] started",
            "Crash reports: the newest 1 of 1",
            "----- 1764806400000.txt -----",
            CRASH_TEXT,
        ] {
            assert!(text.contains(want), "{want} missing:\n{text}");
        }
        for canary in [
            VAULT_CANARY,
            REMEMBERED_CANARY,
            KEYWORD_CANARY,
            SETTING_CANARY,
            API_KEY,
        ] {
            assert!(
                !text.contains(canary),
                "{canary} reached the report:\n{text}"
            );
        }
        // A setting's value, whatever it is, is never in it.
        for value in [
            "fixture-account-0006",
            "putty",
            "/home/someone/icons",
            "192.0.2.0/24",
            "show run",
            "11434",
        ] {
            assert!(
                !text.contains(value),
                "the value {value} reached the report:\n{text}"
            );
        }
        // With the mask on, no address and no device's name.
        for gone in [
            HOSTNAME_CANARY,
            DEVICE_ADDRESS,
            "192.0.2.44",
            "00:11:22:33:44:55",
            "2001:db8::7",
            "198.51.100.9",
            "/home/someone",
        ] {
            assert!(
                !text.contains(gone),
                "{gone} reached the masked report:\n{text}"
            );
        }
        assert!(
            text.contains("<device-1> at <address-") && text.contains("hostname <device-1>"),
            "one name, one placeholder:\n{text}"
        );
        assert!(
            counts.names == 1 && counts.macs == 1 && counts.addresses >= 3,
            "{counts:?}"
        );
        assert!(c.removed > 0, "the secrets were taken out and counted");
    }

    #[test]
    fn without_the_mask_addresses_stay_and_secrets_still_go() {
        let tmp = data_folder_with_a_device();
        let (c, counts) = problem_report(tmp.path(), false);
        assert_eq!(counts, MaskCounts::default());
        assert!(
            c.text.contains(DEVICE_ADDRESS) && c.text.contains(HOSTNAME_CANARY),
            "{}",
            c.text
        );
        for canary in [
            VAULT_CANARY,
            REMEMBERED_CANARY,
            KEYWORD_CANARY,
            SETTING_CANARY,
            API_KEY,
        ] {
            assert!(
                !c.text.contains(canary),
                "{canary} reached the report:\n{}",
                c.text
            );
        }
        for value in [
            "fixture-account-0006",
            "putty",
            "/home/someone/icons",
            "192.0.2.0/24",
            "192.0.2.5",
            "show run",
            "11434",
        ] {
            assert!(
                !c.text.contains(value),
                "the value {value} reached the report:\n{}",
                c.text
            );
        }
        assert!(!c.text.contains("/home/someone"), "{}", c.text);
    }

    #[test]
    fn a_crash_report_is_masked_with_placeholders_that_stay_the_same() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(crate::crashreport::FOLDER);
        let written = crate::crashreport::write_report(
            &dir,
            &format!(
                "Corelens Desktop AI crash report\nMessage: {CRASH_TEXT}\nLast log lines (3):\n  [crawl] {HOSTNAME_CANARY} at {DEVICE_ADDRESS}\n  [crawl] {DEVICE_ADDRESS} again, then 198.51.100.7/24\n  [crawl] login {VAULT_CANARY} refused\n"
            ),
            1_764_806_400_123,
        )
        .unwrap();
        let name = written.file_name().unwrap().to_string_lossy().into_owned();
        let raw = crash_report_raw(&dir, &name).unwrap();
        let (c, counts) = finish(
            &raw,
            &Secrets::new(vec![VAULT_CANARY.into()]),
            Some(vec![HOSTNAME_CANARY.to_string()].as_slice()),
        );
        assert!(
            c.text.contains("<device-1> at <address-1>")
                && c.text.contains("<address-1> again, then <address-2>/24"),
            "{}",
            c.text
        );
        for gone in [
            HOSTNAME_CANARY,
            DEVICE_ADDRESS,
            "198.51.100.7",
            VAULT_CANARY,
        ] {
            assert!(!c.text.contains(gone), "{gone} in {}", c.text);
        }
        assert_eq!(
            counts,
            MaskCounts {
                addresses: 2,
                macs: 0,
                names: 1
            }
        );
        // Only a report in the folder, by its own name.
        for bad in ["../logs/corelens.log", "missing.txt", "", "."] {
            assert!(crash_report_raw(&dir, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_start_offers_the_newest_report_not_yet_seen() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(crate::crashreport::FOLDER);
        assert_eq!(pending_in(&dir, None), None, "no folder, nothing offered");
        let start = 1_764_806_400_000;
        let names: Vec<String> = (0..3)
            .map(|i| {
                crate::crashreport::write_report(&dir, &format!("report {i}"), start + i * 60_000)
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        let p = pending_in(&dir, None).unwrap();
        assert_eq!((p.name.as_str(), p.unseen), (names[2].as_str(), 3));
        assert!(p.written_ms > 0);
        let p = pending_in(&dir, Some(names[1].as_str())).unwrap();
        assert_eq!((p.name.as_str(), p.unseen), (names[2].as_str(), 1));
        assert_eq!(
            pending_in(&dir, Some(names[2].as_str())),
            None,
            "every report seen"
        );
        // A seen report deleted since still marks where the person was.
        std::fs::remove_file(dir.join(&names[2])).unwrap();
        assert_eq!(pending_in(&dir, Some(names[2].as_str())), None);
    }

    #[test]
    fn the_last_log_lines_reach_back_into_the_older_file() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("logs")).unwrap();
        let lines = |from: usize, to: usize| {
            (from..to)
                .map(|i| format!("line {i:03}\n"))
                .collect::<String>()
        };
        std::fs::write(tmp.path().join("logs/corelens.log.1"), lines(0, 100)).unwrap();
        std::fs::write(tmp.path().join("logs/corelens.log"), lines(100, 250)).unwrap();
        std::fs::write(tmp.path().join("logs/other.log"), "not the app's own\n").unwrap();
        let got = last_log_lines(tmp.path(), 200);
        assert_eq!(got.len(), 200);
        assert_eq!(
            (got[0].as_str(), got[199].as_str()),
            ("line 050", "line 249")
        );
        assert!(!got.iter().any(|l| l.contains("not the app's own")));
    }
}
