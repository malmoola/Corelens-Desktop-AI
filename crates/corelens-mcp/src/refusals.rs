//! The refusals a `--mcp` proxy gives on its own, kept for the app.
//!
//! While local only is on, the proxy refuses every call without reaching
//! the app, which therefore never hears of them. Each proxy writes its
//! refusals, one JSON object per line, to a file of its own in the data
//! folder ([`DIR`], named by its process id and start time), up to
//! [`MAX_FILE`] bytes; what does not fit is counted and said on the next
//! line that does. The app takes each file ([`take`]) when it starts and
//! when its bridge starts, records what it holds, and deletes it.
//!
//! **No line is lost to a write made while the file is taken.** A writer
//! holds an exclusive lock on the file while it writes one line, and the
//! app holds the same lock while it reads and deletes it. The app first
//! renames the file, so a writer that opens the name afterwards starts a
//! new file. On Windows a writer's handle does not share deletion, so the
//! rename fails while a line is being written and the file is left for
//! the next time; a writer that opens the name while the rename holds it
//! is refused for that moment, waits, and opens it again. Elsewhere a
//! writer that opened the file before the rename finds, once it holds the
//! lock, that the name no longer leads to the file it opened, and opens
//! the name again.
//!
//! A line that does not end in a line break (a proxy stopped while it
//! wrote) or that is not an object is skipped and counted.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

/// The folder in the data folder that holds the proxies' files.
pub const DIR: &str = "mcp-refusals";

/// The most one proxy's file holds before it is taken.
pub const MAX_FILE: u64 = 256 * 1024;

/// The longest a tool's or a client's name is kept.
pub const MAX_NAME: usize = 100;

/// Why a refusal was given while local only was on.
pub const LOCAL_ONLY: &str = "local only is on";

const LIVE: &str = "jsonl";
const TAKEN: &str = "taking";

/// Refusals that did not fit a file, by the file, said on its next line.
static DROPPED: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

fn dropped(path: &Path, change: impl FnOnce(u64) -> u64) -> u64 {
    let mut map = DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    let was = map.get(path).copied().unwrap_or(0);
    match change(was) {
        0 => map.remove(path),
        now => map.insert(path.to_path_buf(), now),
    };
    was
}

/// This process's file in `dir`: its id and when it started, so two
/// proxies never share one and a later process with the same id does not
/// write into an earlier one's.
pub fn file_in(dir: &Path) -> PathBuf {
    static NAME: OnceLock<String> = OnceLock::new();
    let name = NAME.get_or_init(|| {
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("{}-{started}.{LIVE}", std::process::id())
    });
    dir.join(name)
}

/// A name as kept: control characters out, at most [`MAX_NAME`] characters.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect()
}

/// Appends one refusal to this proxy's file in `dir`. True when it was
/// written; false when the file was full, and it is counted instead.
pub fn append(dir: &Path, tool: &str, client: Option<&str>, why: &str) -> std::io::Result<bool> {
    append_to(&file_in(dir), tool, client, why)
}

fn append_to(path: &Path, tool: &str, client: Option<&str>, why: &str) -> std::io::Result<bool> {
    let at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    // A few tries: each a file taken between the open and the lock, or,
    // on Windows, a moment while the app was renaming it.
    for attempt in 0..8u64 {
        let Some(mut file) = open_for_append(path)? else {
            #[cfg(all(test, windows))]
            turned_away::at(path);
            std::thread::sleep(std::time::Duration::from_millis(5 * attempt));
            continue;
        };
        let before = dropped(path, |n| n);
        let mut line = json!({ "atMs": at_ms, "tool": clean(tool), "client": client.map(clean), "why": clean(why) });
        if before > 0 {
            line["droppedBefore"] = json!(before);
        }
        let mut text = line.to_string();
        text.push('\n');
        if file.metadata()?.len() + text.len() as u64 > MAX_FILE {
            dropped(path, |n| n + 1);
            return Ok(false);
        }
        // One write for the whole line, under the lock.
        file.write_all(text.as_bytes())?;
        file.flush()?;
        dropped(path, |n| n - before);
        return Ok(true);
    }
    Err(std::io::Error::other("the refusal file kept being taken"))
}

/// Writers turned away while a file was being renamed, by file, and the
/// files a test keeps them waiting at: the test ends its rename once a
/// writer has been turned away, rather than guessing when that is.
#[cfg(all(test, windows))]
mod turned_away {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};
    use std::sync::{Condvar, Mutex};
    use std::time::{Duration, Instant};

    struct Seen {
        count: BTreeMap<PathBuf, u64>,
        /// When the first and the latest writer were turned away.
        when: BTreeMap<PathBuf, (Instant, Instant)>,
        held: BTreeSet<PathBuf>,
    }

    static SEEN: Mutex<Seen> = Mutex::new(Seen {
        count: BTreeMap::new(),
        when: BTreeMap::new(),
        held: BTreeSet::new(),
    });
    static CHANGED: Condvar = Condvar::new();
    const HANG: Duration = Duration::from_secs(120);

    fn wait_while(what: &str, mut busy: impl FnMut(&Seen) -> bool) {
        let seen = SEEN.lock().unwrap();
        let (_seen, timeout) = CHANGED.wait_timeout_while(seen, HANG, |s| busy(s)).unwrap();
        assert!(!timeout.timed_out(), "waited {HANG:?} for {what}");
    }

    /// A writer was turned away from `path`: counted, and kept here while
    /// a test holds the file.
    pub(super) fn at(path: &Path) {
        {
            let mut seen = SEEN.lock().unwrap();
            *seen.count.entry(path.to_path_buf()).or_default() += 1;
            let now = Instant::now();
            seen.when
                .entry(path.to_path_buf())
                .and_modify(|w| w.1 = now)
                .or_insert((now, now));
        }
        CHANGED.notify_all();
        wait_while("the test to let the writer go", |s| s.held.contains(path));
    }

    /// Writers turned away from `path` wait until [`let_go`].
    pub(super) fn hold(path: &Path) {
        SEEN.lock().unwrap().held.insert(path.to_path_buf());
    }

    pub(super) fn let_go(path: &Path) {
        SEEN.lock().unwrap().held.remove(path);
        CHANGED.notify_all();
    }

    /// Waits until a writer has been turned away from `path`.
    pub(super) fn wait_for_one(path: &Path) {
        wait_while("a writer to be turned away", |s| {
            s.count.get(path).copied().unwrap_or(0) == 0
        });
    }

    pub(super) fn count(path: &Path) -> u64 {
        SEEN.lock().unwrap().count.get(path).copied().unwrap_or(0)
    }

    /// From the first writer turned away from `path` to the latest.
    pub(super) fn span(path: &Path) -> Duration {
        SEEN.lock()
            .unwrap()
            .when
            .get(path)
            .map(|(first, last)| *last - *first)
            .unwrap_or_default()
    }
}

/// The file at `path`, opened to append and locked; `None` when the app
/// took it between the open and the lock.
fn open_for_append(path: &Path) -> std::io::Result<Option<File>> {
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let mut options = OpenOptions::new();
    // Read as well as append: Windows locks a file only through a handle
    // that may read or write its data, and refuses one that may only append.
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Read and write shared, deletion not: the app cannot rename the
        // file while this handle is open.
        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        // The app's rename holds the name open for deletion, which this
        // handle does not share; the rename is over in a moment.
        #[cfg(windows)]
        Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => return Ok(None),
        Err(e) => return Err(e),
    };
    file.lock()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let held = file.metadata()?;
        match std::fs::metadata(path) {
            Ok(named) if named.ino() == held.ino() && named.dev() == held.dev() => {}
            _ => return Ok(None),
        }
    }
    Ok(Some(file))
}

#[cfg(windows)]
const ERROR_SHARING_VIOLATION: i32 = 32;

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        match std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
        {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(e),
        }
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

/// What one proxy's file held.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Taken {
    /// The file's name as the proxy wrote it.
    pub file: String,
    /// Each refusal, as written: `atMs`, `tool`, `client`, `why` and,
    /// where some did not fit, `droppedBefore`.
    pub refusals: Vec<Value>,
    /// Lines that could not be read: cut off, or not an object.
    pub skipped: usize,
}

/// Takes every proxy's file in `dir`, oldest name first, and hands what
/// each holds to `record`. A file is deleted once `record` says it is
/// recorded and kept, under a name of its own, to be taken again otherwise.
/// A file a proxy is writing to at that moment on Windows is left for the
/// next time. How many files were taken and deleted.
pub fn take(dir: &Path, mut record: impl FnMut(&Taken) -> bool) -> std::io::Result<usize> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(0);
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    let mut taken = 0;
    for name in names {
        let path = dir.join(&name);
        let held = if name.ends_with(&format!(".{LIVE}")) {
            // A name no earlier taking used, so a file kept from one is
            // never written over.
            let Some(held) = (0u32..1000)
                .map(|n| dir.join(format!("{name}.{n}.{TAKEN}")))
                .find(|p| !p.exists())
            else {
                continue;
            };
            if std::fs::rename(&path, &held).is_err() {
                continue;
            }
            held
        } else if name.ends_with(&format!(".{TAKEN}")) && name.contains(&format!(".{LIVE}.")) {
            // Taken before, and not recorded then.
            path
        } else {
            continue;
        };
        let file_name = match name.find(&format!(".{LIVE}")) {
            Some(i) => name[..i + LIVE.len() + 1].to_string(),
            None => name.clone(),
        };
        let Ok(mut file) = File::open(&held) else {
            continue;
        };
        // Waits for a line being written to be finished. A file that
        // cannot be locked or read is left for the next time.
        let mut bytes = Vec::new();
        if file.lock().is_err()
            || (&mut file)
                .take(MAX_FILE * 2)
                .read_to_end(&mut bytes)
                .is_err()
        {
            continue;
        }
        let found = read(&file_name, &bytes);
        // Deleted while still locked, so a writer that opened it before
        // the rename finds the name gone and starts again.
        if record(&found) && std::fs::remove_file(&held).is_ok() {
            taken += 1;
        }
        drop(file);
    }
    Ok(taken)
}

/// The refusals in a file's text, and the lines that could not be read.
fn read(file: &str, bytes: &[u8]) -> Taken {
    let mut found = Taken {
        file: file.to_string(),
        ..Taken::default()
    };
    let mut rest = bytes;
    while !rest.is_empty() {
        let Some(end) = rest.iter().position(|b| *b == b'\n') else {
            // Cut off where its proxy stopped.
            found.skipped += 1;
            break;
        };
        let line = &rest[..end];
        rest = &rest[end + 1..];
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice::<Value>(line) {
            Ok(v @ Value::Object(_)) => found.refusals.push(v),
            _ => found.skipped += 1,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(dir: &Path) -> Vec<Taken> {
        let mut out = Vec::new();
        take(dir, |t| {
            out.push(t.clone());
            true
        })
        .unwrap();
        out
    }

    #[test]
    fn a_refusal_is_written_and_taken_once() {
        let dir = tempfile::tempdir().unwrap();
        assert!(append(
            dir.path(),
            "list_devices",
            Some("a client\u{7}"),
            LOCAL_ONLY
        )
        .unwrap());
        let taken = all(dir.path());
        assert_eq!(taken.len(), 1);
        let r = &taken[0].refusals[0];
        assert_eq!(
            (r["tool"].as_str(), r["client"].as_str(), r["why"].as_str()),
            (Some("list_devices"), Some("a client"), Some(LOCAL_ONLY))
        );
        assert_eq!(taken[0].skipped, 0);
        assert!(all(dir.path()).is_empty(), "a file taken is gone");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_line_cut_off_or_unreadable_is_skipped_and_counted() {
        let dir = tempfile::tempdir().unwrap();
        let ok = json!({ "atMs": 1, "tool": "list_devices", "why": LOCAL_ONLY }).to_string();
        std::fs::write(
            dir.path().join("1-1.jsonl"),
            format!("{ok}\n[1,2]\nnot json\n{ok}\n{{\"atMs\": 2, \"tool\": \"get_dev"),
        )
        .unwrap();
        let taken = all(dir.path());
        assert_eq!(taken[0].refusals.len(), 2);
        assert_eq!(taken[0].skipped, 3);
        assert_eq!(taken[0].file, "1-1.jsonl");
    }

    #[test]
    fn a_file_not_recorded_is_kept_and_taken_again() {
        let dir = tempfile::tempdir().unwrap();
        append(dir.path(), "list_devices", None, LOCAL_ONLY).unwrap();
        take(dir.path(), |_| false).unwrap();
        // A new refusal goes to a new file under the proxy's own name.
        append(dir.path(), "get_device", None, LOCAL_ONLY).unwrap();
        let mut tools: Vec<String> = all(dir.path())
            .iter()
            .flat_map(|t| {
                t.refusals
                    .iter()
                    .map(|r| r["tool"].as_str().unwrap().to_string())
            })
            .collect();
        tools.sort();
        assert_eq!(tools, ["get_device", "list_devices"]);
    }

    /// Windows locks a byte range only through a handle that may read or
    /// write the file's data, and refuses one opened only to append: the
    /// file was then made, empty, and every refusal was lost there. The
    /// handle a refusal is written through can read the file back.
    #[test]
    fn the_handle_a_refusal_is_written_through_can_read_and_lock() {
        use std::io::{Seek, SeekFrom};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1-1.jsonl");
        assert!(append_to(&path, "list_devices", None, LOCAL_ONLY).unwrap());
        let mut file = open_for_append(&path).unwrap().unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        assert!(text.contains("\"list_devices\""), "{text}");
        drop(file);
        assert!(append_to(&path, "get_device", None, LOCAL_ONLY).unwrap());
        let tools: Vec<String> = all(dir.path())[0]
            .refusals
            .iter()
            .map(|r| r["tool"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(tools, ["list_devices", "get_device"]);
    }

    /// While the app renames a file it holds the name open for deletion,
    /// and a writer's open, which does not share deletion, is refused as
    /// a sharing violation for that moment. The writer waits it out.
    #[cfg(windows)]
    #[test]
    fn a_refusal_written_while_the_file_is_renamed_waits_for_the_rename() {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1-1.jsonl");
        std::fs::write(&path, b"").unwrap();
        let renaming = OpenOptions::new()
            .access_mode(DELETE)
            .share_mode(0x7)
            .open(&path)
            .unwrap();
        turned_away::hold(&path);
        let held = {
            let path = path.clone();
            // The rename ends once the writer has been turned away by it.
            std::thread::spawn(move || {
                turned_away::wait_for_one(&path);
                drop(renaming);
                turned_away::let_go(&path);
            })
        };
        assert!(append_to(&path, "list_devices", None, LOCAL_ONLY).unwrap());
        held.join().unwrap();
        assert!(turned_away::count(&path) > 0, "the writer met the rename");
        assert_eq!(all(dir.path())[0].refusals.len(), 1);
    }

    /// A writer turned away by a rename tries again for longer than the
    /// app's rename takes (tens of milliseconds), and gives up only after
    /// that. The span is measured between its own tries, which a pause
    /// never ends early, so a busy machine only lengthens it.
    #[cfg(windows)]
    #[test]
    fn a_writer_turned_away_keeps_trying_for_longer_than_a_rename_takes() {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1-1.jsonl");
        std::fs::write(&path, b"").unwrap();
        // A rename that does not end while the writer tries.
        let renaming = OpenOptions::new()
            .access_mode(DELETE)
            .share_mode(0x7)
            .open(&path)
            .unwrap();
        let err = append_to(&path, "list_devices", None, LOCAL_ONLY).unwrap_err();
        drop(renaming);
        assert!(err.to_string().contains("kept being taken"), "{err}");
        assert_eq!(turned_away::count(&path), 8, "every try met the rename");
        let span = turned_away::span(&path);
        assert!(
            span >= std::time::Duration::from_millis(100),
            "the writer tried again for only {span:?}"
        );
        assert!(
            all(dir.path()).iter().all(|f| f.refusals.is_empty()),
            "nothing was written"
        );
    }

    #[test]
    fn a_full_file_counts_what_did_not_fit_and_says_so_next() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cap.jsonl");
        std::fs::write(&path, vec![b' '; MAX_FILE as usize - 10]).unwrap();
        assert!(!append_to(&path, "list_devices", None, LOCAL_ONLY).unwrap());
        assert!(!append_to(&path, "list_devices", None, LOCAL_ONLY).unwrap());
        take(dir.path(), |_| true).unwrap();
        assert!(append_to(&path, "get_device", None, LOCAL_ONLY).unwrap());
        let taken = all(dir.path());
        assert_eq!(taken[0].refusals[0]["droppedBefore"], 2);
        assert!(append_to(&path, "get_device", None, LOCAL_ONLY).unwrap());
        assert!(
            all(dir.path())[0].refusals[0]
                .get("droppedBefore")
                .is_none(),
            "said once"
        );
    }

    /// Writers in several threads, each as a proxy of its own, while the
    /// app takes the files over and over: every refusal is read exactly once.
    #[test]
    fn writers_and_a_taker_at_once_lose_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        const WRITERS: usize = 4;
        const EACH: usize = 200;
        let writers: Vec<_> = (0..WRITERS)
            .map(|w| {
                let root = root.clone();
                std::thread::spawn(move || {
                    let path = root.join(format!("{w}-1.jsonl"));
                    for i in 0..EACH {
                        assert!(append_to(&path, &format!("t{w}-{i}"), None, LOCAL_ONLY).unwrap());
                    }
                })
            })
            .collect();
        let mut seen: Vec<String> = Vec::new();
        let mut skipped = 0;
        loop {
            // A writer that failed has finished too, and its join says why.
            let finished = writers.iter().all(|w| w.is_finished());
            take(&root, |t| {
                seen.extend(
                    t.refusals
                        .iter()
                        .map(|r| r["tool"].as_str().unwrap().to_string()),
                );
                skipped += t.skipped;
                true
            })
            .unwrap();
            if finished {
                break;
            }
        }
        for w in writers {
            w.join().unwrap();
        }
        take(&root, |t| {
            seen.extend(
                t.refusals
                    .iter()
                    .map(|r| r["tool"].as_str().unwrap().to_string()),
            );
            true
        })
        .unwrap();
        assert_eq!(skipped, 0);
        let total = seen.len();
        seen.sort();
        seen.dedup();
        assert_eq!(
            (total, seen.len()),
            (WRITERS * EACH, WRITERS * EACH),
            "each refusal once"
        );
    }
}
