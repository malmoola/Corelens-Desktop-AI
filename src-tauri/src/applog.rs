//! The app's own log: `logs/corelens.log` in the data folder.
//!
//! **What happened, never what was said.** A line names an event — the
//! bridge started, a provider answered in so many milliseconds, a change
//! was pushed to a device — and never carries a prompt, a reply, a
//! command's output, a configuration or a secret. Two nets catch what a
//! careless call site might pass anyway: every line is scrubbed of every
//! secret this process has opened (vault logins as they are opened,
//! provider keys as they are read) and of the shapes a secret takes
//! (private keys, crypt hashes, API keys), before it reaches the file.
//!
//! **Quiet by default.** Info and warnings only. Per-call and per-token
//! lines (`verbose`) are written only while *Verbose AI logging* is on —
//! a setting that turns itself off 24 hours after it was turned on — or
//! when `CORELENS_MCP_DEBUG=1` is set.
//!
//! **Bounded.** 10 MB a file, five files: `corelens.log` and
//! `corelens.log.1` … `.4`, the oldest dropped.
//!
//! A panic is written here too, through the same scrub, and to stderr
//! scrubbed the same way: a panic message built from an error can quote
//! whatever the error quoted, so quoted text and addresses in it are left
//! out as well. Each panic also leaves a crash report on this computer
//! (`crashreport`), with the last lines written here, which are kept in
//! memory for it.

use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

use zeroize::Zeroizing;

/// A file's size before the next line starts a new one.
pub const FILE_LIMIT: u64 = 10 * 1024 * 1024;
/// How many files are kept, the current one included.
pub const FILES_KEPT: usize = 5;
/// How long *Verbose AI logging* stays on after it is turned on.
pub const VERBOSE_FOR_MS: i64 = 24 * 60 * 60 * 1000;
pub const FILE_NAME: &str = "corelens.log";
/// The app setting holding when verbose logging ends (ms since the epoch).
pub const VERBOSE_SETTING: &str = "aiVerboseLoggingUntil";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Warn,
    Info,
    Verbose,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Verbose => "VERB",
        }
    }
}

struct Sink {
    dir: PathBuf,
    file: Option<File>,
    size: u64,
}

fn sink() -> &'static Mutex<Option<Sink>> {
    static S: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

fn secrets() -> &'static RwLock<Vec<Zeroizing<String>>> {
    static S: OnceLock<RwLock<Vec<Zeroizing<String>>>> = OnceLock::new();
    S.get_or_init(|| RwLock::new(Vec::new()))
}

/// The last lines written, for a crash report.
fn recent() -> &'static Mutex<VecDeque<String>> {
    static R: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(VecDeque::with_capacity(crate::crashreport::LOG_LINES)))
}

/// The last lines this process wrote, oldest first. Never waits: a panic
/// raised while the lines are being added gets none rather than a hang.
pub fn recent_lines() -> Vec<String> {
    for _ in 0..100 {
        match recent().try_lock() {
            Ok(r) => return r.iter().cloned().collect(),
            Err(std::sync::TryLockError::Poisoned(p)) => {
                return p.into_inner().iter().cloned().collect()
            }
            Err(std::sync::TryLockError::WouldBlock) => std::thread::yield_now(),
        }
    }
    Vec::new()
}

static VERBOSE_UNTIL: AtomicI64 = AtomicI64::new(0);

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Starts writing under `dir/logs`, and catches panics from here on.
pub fn init(data_dir: &Path) {
    let dir = data_dir.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut s) = sink().lock() {
        let path = dir.join(FILE_NAME);
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        *s = Some(Sink {
            file: OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .ok(),
            dir,
            size,
        });
    }
    crate::crashreport::set_data_dir(data_dir);
    install_panic_hook();
    // From here a window's first page is taken to have started.
    let _ = page_starts();
}

/// Where the log is written, once [`init`] has run.
pub fn dir() -> Option<PathBuf> {
    sink()
        .lock()
        .ok()
        .and_then(|s| s.as_ref().map(|s| s.dir.clone()))
}

/// A secret this process now holds, so that no line can carry it.
pub fn remember_secret(value: &str) {
    if value.trim().chars().count() < 4 {
        return;
    }
    if let Ok(mut s) = secrets().write() {
        if !s.iter().any(|k| k.as_str() == value) {
            s.push(Zeroizing::new(value.to_string()));
            s.sort_by_key(|v| std::cmp::Reverse(v.len()));
        }
    }
}

/// The secrets this process was given while it runs: a value typed for one
/// change among them, which no vault holds and a device may print back.
pub fn remembered_secrets() -> Vec<String> {
    secrets()
        .read()
        .map(|s| s.iter().map(|v| v.to_string()).collect())
        .unwrap_or_default()
}

/// Verbose lines until `until_ms` (0 turns them off).
pub fn set_verbose_until(until_ms: i64) {
    VERBOSE_UNTIL.store(until_ms, Ordering::Relaxed);
}

/// Whether a per-call line would be written now.
pub fn verbose() -> bool {
    std::env::var("CORELENS_MCP_DEBUG").as_deref() == Ok("1")
        || VERBOSE_UNTIL.load(Ordering::Relaxed) > now_ms()
}

/// `text` with every remembered secret, every value a configuration
/// keyword announces and every secret shape removed.
pub fn scrub(text: &str) -> String {
    let mut out = text.to_string();
    if let Ok(s) = secrets().read() {
        for secret in s.iter() {
            out = out.replace(secret.as_str(), crate::mcp::redact::MARK);
        }
    }
    crate::mcp::redact::as_config(&out)
}

pub fn write(level: Level, area: &str, message: &str) {
    if level == Level::Verbose && !verbose() {
        return;
    }
    let line = format!(
        "{} {} [{area}] {}\n",
        crate::mcp::audit_time(now_ms()),
        level.tag(),
        scrub(message).replace('\n', " ")
    );
    if let Ok(mut r) = recent().lock() {
        if r.len() == crate::crashreport::LOG_LINES {
            r.pop_front();
        }
        r.push_back(line.trim_end().to_string());
    }
    let Ok(mut guard) = sink().lock() else { return };
    let Some(s) = guard.as_mut() else { return };
    if s.size + line.len() as u64 > FILE_LIMIT {
        rotate(&s.dir);
        s.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(s.dir.join(FILE_NAME))
            .ok();
        s.size = 0;
    }
    if let Some(f) = s.file.as_mut() {
        if f.write_all(line.as_bytes()).is_ok() {
            s.size += line.len() as u64;
        }
    }
}

/// `corelens.log` becomes `.1`, `.1` becomes `.2` … and the last is dropped.
fn rotate(dir: &Path) {
    let name = |i: usize| {
        if i == 0 {
            dir.join(FILE_NAME)
        } else {
            dir.join(format!("{FILE_NAME}.{i}"))
        }
    };
    let _ = std::fs::remove_file(name(FILES_KEPT - 1));
    for i in (0..FILES_KEPT - 1).rev() {
        let _ = std::fs::rename(name(i), name(i + 1));
    }
}

pub fn info(area: &str, message: &str) {
    write(Level::Info, area, message);
}

pub fn warn(area: &str, message: &str) {
    write(Level::Warn, area, message);
}

/// A per-call line, written only while verbose logging is on. The
/// message is built only then.
pub fn verbose_with(area: &str, message: impl FnOnce() -> String) {
    if verbose() {
        write(Level::Verbose, area, &message());
    }
}

/// What is known of a window at the moment its web content process ends,
/// from what the application holds itself: nothing is asked of the page,
/// which is gone, and nothing that could wait.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EndedPage {
    pub project_open: bool,
    /// Whether monitoring was running.
    pub monitoring: bool,
    /// Jobs running or stopping: a crawl, a sweep, a backup, a collection.
    pub jobs: usize,
    /// Terminal sessions open.
    pub shells: usize,
}

/// When each window's page was last loaded again, and when the application
/// started, which is when a window's first page is taken to have started.
fn page_starts() -> &'static Mutex<(std::time::Instant, HashMap<String, std::time::Instant>)> {
    static S: OnceLock<Mutex<(std::time::Instant, HashMap<String, std::time::Instant>)>> =
        OnceLock::new();
    S.get_or_init(|| Mutex::new((std::time::Instant::now(), HashMap::new())))
}

/// How many web content processes have ended since the application started.
static ENDINGS: AtomicU32 = AtomicU32::new(0);

/// A window's web content process ended (the system ends one that crashes
/// or takes more memory than it allows), and its page is being loaded again
/// or, where it has ended each time it was (`page_endings`), is left.
///
/// One line: which window, how long its page had been up, how many such
/// endings there have been since the application started, what is done
/// about it, whether a project was open in it (which is what the page that
/// starts next opens again) and what was running. Never which project.
/// Without this line nothing on the computer says why the window started
/// over, or why it stopped.
pub fn web_content_ended(window: &str, page: EndedPage, loaded_again: bool) {
    let ending = ENDINGS.fetch_add(1, Ordering::Relaxed) + 1;
    let now = std::time::Instant::now();
    let up = page_starts().lock().ok().map(|mut starts| {
        let (started, pages) = &mut *starts;
        let up = match pages.get(window) {
            Some(loaded) => PageUp::SinceLoadedAgain(now.duration_since(*loaded).as_secs()),
            None => PageUp::SinceStart(now.duration_since(*started).as_secs()),
        };
        // A window's label is the application's own, and there are few.
        if loaded_again && (pages.len() < 64 || pages.contains_key(window)) {
            pages.insert(window.to_string(), now);
        }
        up
    });
    warn(
        "window",
        &web_content_ended_line(window, page, ending, up, loaded_again),
    );
}

/// How long a page had been up when it ended, by what is known of when it
/// started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageUp {
    /// The window's page had not been loaded again before: seconds since
    /// the application started.
    SinceStart(u64),
    /// Seconds since this window's page was last loaded again.
    SinceLoadedAgain(u64),
}

fn web_content_ended_line(
    window: &str,
    page: EndedPage,
    ending: u32,
    up: Option<PageUp>,
    loaded_again: bool,
) -> String {
    // A window's label is the application's own; kept to what one is made of
    // all the same, so the line is one line whatever it is given.
    let window: String = window
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(40)
        .collect();
    let then = match (page.project_open, loaded_again) {
        (true, true) => "a project was open, and the page that starts opens it again",
        (true, false) => "a project was open",
        (false, _) => "no project was open",
    };
    let done = if loaded_again {
        "its page is loaded again".to_string()
    } else {
        format!(
            "its page is not loaded again, having ended each time it was, {} times in {} s: the application has to be started again",
            crate::page_endings::MOST,
            crate::page_endings::WITHIN.as_secs()
        )
    };
    let up = match up {
        Some(PageUp::SinceStart(s)) => format!(" {s} s after the application started"),
        Some(PageUp::SinceLoadedAgain(s)) => {
            format!(" {s} s after its page was last loaded again")
        }
        None => String::new(),
    };
    let mut running = Vec::new();
    if page.monitoring {
        running.push("monitoring".to_string());
    }
    if page.jobs > 0 {
        running.push(format!("jobs {}", page.jobs));
    }
    if page.shells > 0 {
        running.push(format!("terminal sessions {}", page.shells));
    }
    let running = if running.is_empty() {
        "nothing".to_string()
    } else {
        running.join(", ")
    };
    format!(
        "the web content process of the window \"{window}\" ended{up} (ending {ending} since the application started); {done}; {then}; running then: {running}"
    )
}

/// What a page had noted about itself before its process ended, handed over
/// by the page that started after it.
///
/// Numbers and one word of the page's own. No name, address or text of the
/// project's is in it, and nothing else is accepted.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageNote {
    /// Seconds from the note to the start of the page that hands it over.
    pub age_seconds: u64,
    /// Seconds the page that wrote it had been up by then.
    pub up_seconds: u64,
    /// Devices, links and pages of the project that was open.
    pub devices: u32,
    pub links: u32,
    pub pages: u32,
    /// Objects on the page in front.
    pub in_front: u32,
    pub monitoring: bool,
    pub jobs: u32,
    pub shells: u32,
    /// The last thing of weight the page had done, in a word of its own.
    pub last_action: String,
    /// Seconds from that to the note.
    pub last_action_seconds: u64,
    /// The memory the page's scripts held, in megabytes, where the engine
    /// tells a page that at all.
    pub heap_mb: Option<u32>,
}

/// Writes one `window` line of what the page that ended had noted, unless
/// pages have handed over more than their share in the last minute.
pub fn page_note(limiter: &crate::ratelimit::RateLimiter, note: &PageNote) -> Result<(), String> {
    limiter.allow(crate::ratelimit::Job::PageNote)?;
    info("window", &page_note_line(note));
    Ok(())
}

fn page_note_line(n: &PageNote) -> String {
    // The page's word for what it did: letters, digits and dashes of its
    // own, so the line is one line and carries no text of the project's.
    let action: String = n
        .last_action
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
        .take(24)
        .collect();
    let action = if action.is_empty() {
        "nothing noted".to_string()
    } else {
        format!("{action}, {} s before the note", n.last_action_seconds)
    };
    let memory = match n.heap_mb {
        Some(mb) => format!("{mb} MB"),
        None => "not told by this engine".to_string(),
    };
    format!(
        "the page that ended had noted, {} s before the page after it started: up {} s; devices {}, links {}, pages {}, objects on the page in front {}; monitoring {}, jobs {}, terminal sessions {}; last: {action}; script memory {memory}",
        n.age_seconds,
        n.up_seconds,
        n.devices,
        n.links,
        n.pages,
        n.in_front,
        if n.monitoring { "on" } else { "off" },
        n.jobs,
        n.shells,
    )
}

/// Something that failed in the page: a render error caught by a
/// boundary, an exception nothing caught, a promise nobody handled.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientError {
    /// The part of the interface it happened in, or how it was heard.
    #[serde(rename = "where")]
    pub place: String,
    /// The error's name (`TypeError`), or what was thrown when it was not one.
    pub kind: String,
    pub message: String,
    /// The error's stack as the engine gives it; only its frames' files and
    /// lines are kept.
    pub stack: String,
}

/// How much of a page's message is kept, in characters.
pub const CLIENT_MESSAGE_CHARS: usize = 200;
/// How many stack frames are kept.
pub const CLIENT_FRAMES: usize = 20;
/// A message longer than this is not read at all, so that what is scrubbed
/// is always the whole of what is kept.
const CLIENT_READ_BYTES: usize = 64 * 1024;

/// Writes one `client` line for a page error, unless the page has
/// reported more than its share in the last minute.
///
/// The page is not trusted to have cleaned what it sends. The line is the
/// error's kind, a short message and its frames as file:line: no line end
/// or control character survives, so the page cannot forge a line of its
/// own; the message is scrubbed of secrets, then of what quotes data
/// (quoted text, addresses), then cut short.
pub fn client_error(
    limiter: &crate::ratelimit::RateLimiter,
    e: &ClientError,
) -> Result<(), String> {
    limiter.allow(crate::ratelimit::Job::ClientError)?;
    warn("client", &client_line(e));
    Ok(())
}

fn client_line(e: &ClientError) -> String {
    let place = cut(&one_line(&mask_data(&scrub(head(&e.place, 1024)))), 80);
    let kind: String = e
        .kind
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$' | '-'))
        .take(40)
        .collect();
    let kind = if kind.is_empty() {
        "Error".to_string()
    } else {
        kind
    };
    let message = if e.message.len() > CLIENT_READ_BYTES {
        "(a message too long to keep)".to_string()
    } else {
        cut(
            &one_line(&mask_data(&scrub(&e.message))),
            CLIENT_MESSAGE_CHARS,
        )
    };
    let frames = frames(head(&e.stack, CLIENT_READ_BYTES));
    let mut line = if message.is_empty() {
        format!("{place}: {kind}")
    } else {
        format!("{place}: {kind}: {message}")
    };
    if !frames.is_empty() {
        line.push_str(" | at ");
        line.push_str(&frames.join(" < "));
    }
    line
}

/// At most `bytes` of `text`, cut at a character boundary.
fn head(text: &str, bytes: usize) -> &str {
    if text.len() <= bytes {
        return text;
    }
    let mut end = bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// At most `chars` characters, marked where it was cut.
fn cut(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The text on one line: every control character, line or paragraph
/// separator and direction override becomes a space, and runs of spaces one.
fn one_line(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { ' ' } else { c })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A message for a line of the log without what quotes data: quoted text
/// and addresses of every kind. For an error's own text, whose wording is
/// someone else's.
pub(crate) fn without_data(text: &str) -> String {
    one_line(&mask_data(text))
}

/// The message without what quotes data: text in double quotes or
/// backticks (a parser quotes its input that way), text in single quotes
/// that is not a name in code, and addresses of every kind.
fn mask_data(text: &str) -> String {
    static RES: OnceLock<[regex::Regex; 6]> = OnceLock::new();
    let [double, back, single, mac, v4, v6] = RES.get_or_init(|| {
        let r = |p: &str| regex::Regex::new(p).expect("a fixed regex");
        [
            r(r#""[^"]*(?:"|$)"#),
            r(r"`[^`]*(?:`|$)"),
            r(r"(^|[^A-Za-z0-9])'([^']*)(?:'|$)"),
            r(r"\b(?:[0-9A-Fa-f]{2}[-:]){5}[0-9A-Fa-f]{2}\b|\b[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\b"),
            r(r"\b\d{1,3}(?:\.\d{1,3}){3}(?:/\d{1,2})?\b"),
            r(r"(^|[^0-9A-Za-z_:.])([0-9A-Fa-f.:]+(?:/\d{1,3})?)"),
        ]
    });
    let out = double.replace_all(text, "\"…\"");
    let out = back.replace_all(&out, "`…`");
    let code_name = |s: &str| {
        let mut chars = s.chars();
        s.len() <= 60
            && chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.'))
    };
    let out = single.replace_all(&out, |c: &regex::Captures| {
        if code_name(&c[2]) {
            format!("{}'{}'", &c[1], &c[2])
        } else {
            format!("{}'…'", &c[1])
        }
    });
    let out = mac.replace_all(&out, "<address>");
    let out = v4.replace_all(&out, "<address>");
    // IPv6: a run of hex digits, dots and colons with two colons or more.
    v6.replace_all(&out, |c: &regex::Captures| {
        let run = &c[2];
        if run.matches(':').count() >= 2 && run.chars().any(|ch| ch.is_ascii_hexdigit()) {
            format!("{}<address>", &c[1])
        } else {
            c[0].to_string()
        }
    })
    .into_owned()
}

/// A stack's frames as `folder/file.js:line`, at most [`CLIENT_FRAMES`].
///
/// Only lines that are frames are read (`    at …` in Chromium, `name@url`
/// in WebKit and Firefox), and only a script's file is taken from them, so
/// a message that runs into the stack, or a frame that names an address,
/// gives nothing. The origin, the query and every folder but the last are
/// dropped, so no account or home folder can appear.
fn frames(stack: &str) -> Vec<String> {
    static FRAME: OnceLock<regex::Regex> = OnceLock::new();
    let frame = FRAME.get_or_init(|| regex::Regex::new(r"([^\s()@]+?\.(?:m?js|cjs|jsx|tsx?|mts|cts))(?:\?[^\s():]*)?(?:#[^\s():]*)?:(\d{1,7})(?::\d{1,7})?\)?\s*$").expect("a fixed regex"));
    stack
        .lines()
        .take(200)
        .filter(|l| {
            let l = l.trim_start();
            l.starts_with("at ") || l.contains('@') || l.contains("://")
        })
        .filter_map(|l| {
            let c = frame.captures(l.trim_end())?;
            // After an origin, the path begins at its first slash.
            let path = match c[1].split_once("://") {
                Some((_, rest)) => rest.split_once('/').map_or("", |(_, p)| p),
                None => &c[1],
            };
            let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
            let keep = parts.len().saturating_sub(2);
            let file: String = parts[keep..]
                .join("/")
                .chars()
                .filter(|ch| {
                    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-' | '/' | '@')
                })
                .collect();
            (!file.is_empty()).then(|| format!("{file}:{}", &c[2]))
        })
        .take(CLIENT_FRAMES)
        .collect()
}

fn install_panic_hook() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        std::panic::set_hook(Box::new(|info| {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic with no message".into());
            let current = std::thread::current();
            let thread = current
                .name()
                .map(str::to_string)
                .unwrap_or_else(|| format!("{:?}", current.id()));
            let panic = crate::crashreport::Panic {
                thread: &thread,
                file: info.location().map(|l| l.file()),
                line: info.location().map(|l| l.line()).unwrap_or(0),
                column: info.location().map(|l| l.column()).unwrap_or(0),
                message: &message,
            };
            let at = crate::crashreport::location(&panic);
            let clean = crate::crashreport::said(&message);
            eprintln!("corelens-desktop-ai panicked at {at}: {clean}");
            let report = crate::crashreport::on_panic(&panic);
            let named = report
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| format!("; crash report {}", n.to_string_lossy()))
                .unwrap_or_default();
            write(
                Level::Warn,
                "panic",
                &format!("at {at} on thread {thread}: {clean}{named}"),
            );
            crate::crashreport::tell_the_person(&thread, report.as_deref());
        }));
    });
}

/// Every log file there is, newest first, and their total size.
pub fn files() -> (Vec<PathBuf>, u64) {
    let Some(dir) = dir() else {
        return (Vec::new(), 0);
    };
    let mut out = Vec::new();
    let mut total = 0;
    for i in 0..FILES_KEPT {
        let p = if i == 0 {
            dir.join(FILE_NAME)
        } else {
            dir.join(format!("{FILE_NAME}.{i}"))
        };
        if let Ok(m) = std::fs::metadata(&p) {
            total += m.len();
            out.push(p);
        }
    }
    (out, total)
}

/// The log as Settings shows it: where it is and how big.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogInfo {
    pub folder: String,
    pub files: Vec<(String, u64)>,
    pub total_bytes: u64,
    pub limit_bytes: u64,
    pub verbose_until_ms: i64,
}

#[tauri::command(async)]
pub fn app_log_info() -> LogInfo {
    let (files, total_bytes) = files();
    LogInfo {
        folder: dir()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        files: files
            .iter()
            .map(|p| {
                (
                    p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
                )
            })
            .collect(),
        total_bytes,
        limit_bytes: FILE_LIMIT * FILES_KEPT as u64,
        verbose_until_ms: VERBOSE_UNTIL.load(Ordering::Relaxed),
    }
}

/// *Verbose AI logging*, on for 24 hours from now or off. Remembered so
/// a restart inside the 24 hours keeps it, and ends by itself after.
#[tauri::command(async)]
pub fn app_log_verbose(
    state: tauri::State<'_, crate::commands::AppState>,
    on: bool,
) -> Result<LogInfo, String> {
    let until = if on { now_ms() + VERBOSE_FOR_MS } else { 0 };
    {
        let conn = state.db.lock().map_err(crate::vault_commands::db_err)?;
        crate::db::set_setting(
            &conn,
            VERBOSE_SETTING,
            if on { Some(until.to_string()) } else { None }.as_deref(),
        )
        .map_err(crate::vault_commands::db_err)?;
    }
    set_verbose_until(until);
    info(
        "log",
        if on {
            "verbose AI logging turned on for 24 hours"
        } else {
            "verbose AI logging turned off"
        },
    );
    Ok(app_log_info())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One process, one log: the tests that write through it take turns
    /// and point it at a folder of their own.
    pub(crate) static TURN: Mutex<()> = Mutex::new(());

    pub(crate) fn into(dir: &Path) {
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        *sink().lock().unwrap() = Some(Sink {
            file: OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join(FILE_NAME))
                .ok(),
            dir: logs,
            size: 0,
        });
    }

    /// The page's lines among everything written. The log is the whole
    /// test process's, so a test running at the same moment can add a line
    /// of its own; a test that counts the page's lines counts only those.
    fn client_lines(all: &str) -> Vec<&str> {
        all.lines().filter(|l| l.contains(" [client] ")).collect()
    }

    pub(crate) fn everything_written(dir: &Path) -> String {
        let mut all = String::new();
        for entry in std::fs::read_dir(dir.join("logs")).unwrap().flatten() {
            all.push_str(&std::fs::read_to_string(entry.path()).unwrap_or_default());
        }
        all
    }

    #[test]
    fn a_line_never_carries_a_secret_this_process_holds_or_a_secret_shape() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        remember_secret("fixture-remembered-secret-777");
        info("test", "the login fixture-remembered-secret-777 was used");
        warn("test", "key sk-ant-api03-FIXTUREfixtureFIXTUREfixture and sk-proj-FIXTUREfixtureFIXTUREfixture1234 in an error");
        warn("test", "a hash $9$fixturefixturefixture in a config line");
        let all = everything_written(tmp.path());
        for s in [
            "fixture-remembered-secret-777",
            "sk-ant-api03-FIXTURE",
            "sk-proj-FIXTURE",
            "$9$fixture",
        ] {
            assert!(!all.contains(s), "{s} reached the log: {all}");
        }
        assert_eq!(
            all.lines().filter(|l| l.contains(" [test] ")).count(),
            3,
            "{all}"
        );
    }

    #[test]
    fn a_web_content_process_that_ended_is_one_window_line() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        let before = ENDINGS.load(Ordering::Relaxed);
        web_content_ended(
            "main",
            EndedPage {
                project_open: true,
                monitoring: true,
                jobs: 2,
                shells: 1,
            },
            true,
        );
        web_content_ended("dock-0\nFORGED [vault] line", EndedPage::default(), true);
        web_content_ended("main", EndedPage::default(), true);
        let all = everything_written(tmp.path());
        let lines: Vec<&str> = all.lines().filter(|l| l.contains(" [window] ")).collect();
        assert_eq!(lines.len(), 3, "{all}");
        assert!(
            lines[0].contains(" WARN ")
                && lines[0].contains("the web content process of the window \"main\" ended")
                && lines[0].contains("its page is loaded again")
                && lines[0].contains("a project was open"),
            "{all}"
        );
        assert!(lines[1].contains("no project was open"), "{all}");
        // How long the page had been up: from the application's start the
        // first time a window's page ends, from its last loading after that.
        assert!(
            lines[0].contains(" s after the application started"),
            "{all}"
        );
        assert!(
            lines[2].contains(" s after its page was last loaded again"),
            "{all}"
        );
        // Each ending is counted, across windows.
        for (i, line) in lines.iter().enumerate() {
            let said = format!(
                "(ending {} since the application started)",
                before + 1 + i as u32
            );
            assert!(line.contains(&said), "{line}");
        }
        // What was running, in numbers; and that nothing was.
        assert!(
            lines[0].ends_with("running then: monitoring, jobs 2, terminal sessions 1"),
            "{all}"
        );
        assert!(lines[1].ends_with("running then: nothing"), "{all}");
        // A label cannot start a line of its own or pass as another area's.
        assert!(!all.lines().any(|l| l.starts_with("FORGED")), "{all}");
        assert!(!all.contains("[vault] line"), "{all}");
        // The line is in what a crash report or a problem report carries.
        assert!(
            recent_lines()
                .iter()
                .any(|l| l.contains("the web content process of the window \"main\" ended")),
            "{:?}",
            recent_lines()
        );
    }

    #[test]
    fn a_page_that_is_left_after_ending_says_so_and_does_not_count_as_loaded_again() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        let open = EndedPage {
            project_open: true,
            ..EndedPage::default()
        };
        web_content_ended("left-1", open, true);
        web_content_ended("left-1", open, false);
        web_content_ended("left-1", EndedPage::default(), false);
        let all = everything_written(tmp.path());
        let lines: Vec<&str> = all.lines().filter(|l| l.contains(" [window] ")).collect();
        assert_eq!(lines.len(), 3, "{all}");
        assert!(lines[0].contains("; its page is loaded again; "), "{all}");
        for line in &lines[1..] {
            assert!(
                line.contains(" WARN ")
                    && line.contains(
                        "; its page is not loaded again, having ended each time it was, 3 times in 30 s: the application has to be started again; "
                    )
                    && !line.contains("its page is loaded again"),
                "{all}"
            );
        }
        // A project that was open is said to have been, and not that a page
        // which never starts will open it.
        assert!(
            lines[1].contains("; a project was open; ") && !lines[1].contains("opens it again"),
            "{all}"
        );
        assert!(lines[2].contains("; no project was open; "), "{all}");
        // The page left was not loaded again: the next line still counts
        // from the last time it was.
        assert!(
            lines[1].contains(" s after its page was last loaded again")
                && lines[2].contains(" s after its page was last loaded again"),
            "{all}"
        );
    }

    fn noted(last_action: &str, heap_mb: Option<u32>) -> PageNote {
        PageNote {
            age_seconds: 3,
            up_seconds: 1340,
            devices: 150,
            links: 190,
            pages: 2,
            in_front: 152,
            monitoring: true,
            jobs: 1,
            shells: 2,
            last_action: last_action.to_string(),
            last_action_seconds: 12,
            heap_mb,
        }
    }

    #[test]
    fn what_an_ended_page_had_noted_is_one_window_line_of_numbers() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        let limiter = crate::ratelimit::RateLimiter::default();
        page_note(&limiter, &noted("page-switch", Some(38))).unwrap();
        page_note(
            &limiter,
            &noted(
                "edit\n2026-01-01 00:00:00 ERROR [vault] FORGED CANARY-HOST-7 192.0.2.77",
                None,
            ),
        )
        .unwrap();
        let all = everything_written(tmp.path());
        let lines: Vec<&str> = all
            .lines()
            .filter(|l| l.contains("the page that ended had noted"))
            .collect();
        assert_eq!(lines.len(), 2, "{all}");
        assert!(
            lines[0].contains(" [window] ")
                && lines[0].contains("3 s before the page after it started")
                && lines[0].contains("up 1340 s")
                && lines[0]
                    .contains("devices 150, links 190, pages 2, objects on the page in front 152")
                && lines[0].contains("monitoring on, jobs 1, terminal sessions 2")
                && lines[0].contains("last: page-switch, 12 s before the note")
                && lines[0].ends_with("script memory 38 MB"),
            "{all}"
        );
        // An engine that tells a page nothing of its memory is said so.
        assert!(
            lines[1].ends_with("script memory not told by this engine"),
            "{all}"
        );
        // The page's word is kept to a word: it starts no line of its own
        // and carries no name or address.
        assert!(!all.contains("FORGED"), "{all}");
        assert!(!all.contains("CANARY-HOST-7"), "{all}");
        assert!(!all.contains("192.0.2.77"), "{all}");
        assert!(!all.contains("[vault]"), "{all}");
    }

    #[test]
    fn a_page_cannot_fill_the_log_with_notes() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        let limiter = crate::ratelimit::RateLimiter::default();
        let mut kept = 0;
        for _ in 0..40 {
            if page_note(&limiter, &noted("edit", None)).is_ok() {
                kept += 1;
            }
        }
        assert!((1..=10).contains(&kept), "{kept}");
        let all = everything_written(tmp.path());
        assert_eq!(
            all.lines()
                .filter(|l| l.contains("the page that ended had noted"))
                .count(),
            kept,
            "{all}"
        );
    }

    fn client(place: &str, kind: &str, message: &str, stack: &str) -> ClientError {
        ClientError {
            place: place.into(),
            kind: kind.into(),
            message: message.into(),
            stack: stack.into(),
        }
    }

    const STACK: &str = "TypeError: Cannot read properties of null (reading 'host')\n    at HostKeySettings (http://localhost:1420/src/components/HostKeySettings.tsx?t=1700000000000:81:31)\n    at renderWithHooks (http://localhost:1420/node_modules/.vite/deps/chunk-FIXTURE.js?v=abc123:11548:26)\n    at <anonymous>\nrender@tauri://localhost/assets/index-FIXTURE.js:2:4711\n    at file:///home/someone/build/app/main.js:9:1";

    #[test]
    fn a_page_error_is_one_client_line_of_its_kind_message_and_frames() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        let limiter = crate::ratelimit::RateLimiter::default();
        client_error(
            &limiter,
            &client(
                "The tools",
                "TypeError",
                "Cannot read properties of null (reading 'host')",
                STACK,
            ),
        )
        .unwrap();
        // A message that tries to start a line of its own.
        client_error(
            &limiter,
            &client(
                "window\nINFO [db] forged",
                "Error",
                "boom\nINFO forged\r\nWARN [panic] forged\u{2028}INFO forged\u{1b}[2K",
                "",
            ),
        )
        .unwrap();
        // A long message is cut, a long stack keeps twenty frames.
        let deep: String = (0..60)
            .map(|i| format!("    at f{i} (http://localhost:1420/src/lib/deep.ts:{i}:1)\n"))
            .collect();
        client_error(
            &limiter,
            &client("promise", "RangeError", &"x".repeat(5000), &deep),
        )
        .unwrap();
        let all = everything_written(tmp.path());
        let lines = client_lines(&all);
        assert_eq!(lines.len(), 3, "{all}");
        assert!(lines.iter().all(|l| l.contains(" WARN [client] ")), "{all}");
        assert!(
            lines[0].ends_with("[client] The tools: TypeError: Cannot read properties of null (reading 'host') | at components/HostKeySettings.tsx:81 < deps/chunk-FIXTURE.js:11548 < assets/index-FIXTURE.js:2 < app/main.js:9"),
            "{}",
            lines[0]
        );
        assert!(
            !all.contains("/home/")
                && !all.contains("localhost")
                && !all.contains("t=1700000000000"),
            "{all}"
        );
        assert!(lines[1].contains("[client] window INFO [db] forged: Error: boom INFO forged WARN [panic] forged INFO forged"), "{}", lines[1]);
        assert!(
            !all.contains('\u{1b}') && !all.contains('\u{2028}') && !all.contains('\r'),
            "{all:?}"
        );
        let message = lines[2]
            .split("RangeError: ")
            .nth(1)
            .unwrap()
            .split(" | at ")
            .next()
            .unwrap();
        assert_eq!(message.chars().count(), CLIENT_MESSAGE_CHARS, "{message}");
        assert_eq!(
            lines[2].matches("deep.ts:").count(),
            CLIENT_FRAMES,
            "{}",
            lines[2]
        );
    }

    /// The two canaries: every secret shape the scrubber knows and a secret
    /// this process holds, and a device's name and addresses as a reply
    /// quoted into an error.
    #[test]
    fn a_page_error_carries_neither_a_secret_nor_what_a_device_said() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        let limiter = crate::ratelimit::RateLimiter::default();
        remember_secret("fixture-page-secret-4242");
        let secrets = "fixture-page-secret-4242 sk-ant-api03-FIXTUREfixtureFIXTUREfixture sk-proj-FIXTUREfixtureFIXTUREfixture1234 $9$fixturefixturefixture -----BEGIN RSA PRIVATE KEY-----\nMIIfixturefixturefixture\n-----END RSA PRIVATE KEY-----";
        client_error(
            &limiter,
            &client(
                secrets,
                "Error",
                secrets,
                &format!("Error: {secrets}\n    at x (http://localhost:1420/src/a.ts:1:1)"),
            ),
        )
        .unwrap();
        let reply = "CANARY-HOST-7 uptime is 3 weeks\nInternet 192.0.2.77 0 aabb.cc00.1122 ARPA Vlan10\n2001:db8::77 aa:bb:cc:00:11:22";
        client_error(&limiter, &client("The tools", "SyntaxError", &format!("Unexpected token 'C', \"{reply}\" is not valid JSON"), &format!("SyntaxError: \"{reply}\"\n    at CANARY-HOST-7 (192.0.2.77:22)\n    at parse (http://localhost:1420/src/lib/ipc.ts:40:9)"))).unwrap();
        client_error(&limiter, &client("promise", "Error", "No reply from 192.0.2.77, 2001:db8::77 or fe80::1 at aa-bb-cc-00-11-22; tried 'CANARY-HOST-7' and `CANARY-HOST-7`", "")).unwrap();
        let all = everything_written(tmp.path());
        for s in [
            "fixture-page-secret-4242",
            "sk-ant-api03-FIXTURE",
            "sk-proj-FIXTURE",
            "$9$fixture",
            "MIIfixture",
            "CANARY",
            "192.0.2.77",
            "2001:db8",
            "fe80",
            "aabb.cc00",
            "aa:bb:cc",
            "aa-bb-cc",
            "uptime",
        ] {
            assert!(!all.contains(s), "{s} reached the log: {all}");
        }
        assert_eq!(client_lines(&all).len(), 3, "{all}");
        assert!(
            all.contains(
                "SyntaxError: Unexpected token 'C', \"…\" is not valid JSON | at lib/ipc.ts:40"
            ),
            "{all}"
        );
        assert!(
            all.contains(
                "No reply from <address>, <address> or <address> at <address>; tried '…' and `…`"
            ),
            "{all}"
        );
    }

    proptest::proptest! {
        /// Whatever the page sends, the line is one line, holds no control
        /// character and keeps its message short.
        #[test]
        fn any_page_error_makes_one_short_line(place in "\\PC{0,40}|.{0,40}", kind in ".{0,40}", message in "(.|\n|\r|\u{2028}){0,400}", stack in "(.|\n){0,400}") {
            let line = client_line(&client(&place, &kind, &message, &stack));
            proptest::prop_assert!(!line.chars().any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}'), "{line:?}");
            proptest::prop_assert!(line.chars().count() <= 80 + 2 + 40 + 2 + CLIENT_MESSAGE_CHARS + 6 + CLIENT_FRAMES * 300, "{line:?}");
        }
    }

    /// A page failing in a loop writes the limit's worth and no more.
    #[test]
    fn a_burst_of_page_errors_writes_no_more_than_the_limit() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        let limiter = crate::ratelimit::RateLimiter::default();
        let refused = (0..1000)
            .filter(|i| {
                client_error(
                    &limiter,
                    &client("window", "Error", &format!("loop {i}"), STACK),
                )
                .is_err()
            })
            .count();
        let all = everything_written(tmp.path());
        // The log is the process's: another test running at the same moment
        // can write a line of its own here, so only the page's lines count.
        assert_eq!(client_lines(&all).len(), 30, "{all}");
        assert_eq!(refused, 970);
    }

    #[test]
    fn verbose_lines_wait_for_the_setting_and_it_ends_by_itself() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        if std::env::var("CORELENS_MCP_DEBUG").as_deref() == Ok("1") {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        set_verbose_until(0);
        verbose_with("ai", || "per call, off".into());
        set_verbose_until(now_ms() + VERBOSE_FOR_MS);
        verbose_with("ai", || "per call, on".into());
        set_verbose_until(now_ms() - 1);
        verbose_with("ai", || "per call, expired".into());
        let all = everything_written(tmp.path());
        assert!(
            !all.contains("off") && all.contains("per call, on") && !all.contains("expired"),
            "{all}"
        );
        set_verbose_until(0);
    }

    #[test]
    fn the_files_rotate_at_their_limit_and_only_five_are_kept() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        into(tmp.path());
        let line = "x".repeat(1024 * 1024);
        for _ in 0..60 {
            info("bulk", &line);
        }
        let names: Vec<String> = std::fs::read_dir(tmp.path().join("logs"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), FILES_KEPT, "{names:?}");
        for e in std::fs::read_dir(tmp.path().join("logs"))
            .unwrap()
            .flatten()
        {
            assert!(
                e.metadata().unwrap().len() <= FILE_LIMIT,
                "{:?} is over the limit",
                e.path()
            );
        }
    }
}
