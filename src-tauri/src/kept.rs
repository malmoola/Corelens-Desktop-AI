//! The data as it was before a newer version first opened it, and the data
//! set aside when that copy is put back.
//!
//! **The copy.** At start, before the schema's steps run, a database that
//! was last opened by another version of the application is copied whole
//! into the folder [`FOLDER`] inside the data folder ([`before_opening`]).
//! The copy is made by SQLite's own backup, so it is a consistent database
//! even when the last run ended without closing it, and it is checked
//! before it counts. One copy is kept: a new one takes the place of the old
//! only once it is whole. A small record beside it ([`RECORD`]) says which
//! version was about to open the data, when, how large the copy is and
//! which schema it holds, or, where no copy could be made, that there is
//! none and why. Not enough room, or any other failure, never stops the
//! application from starting.
//!
//! **Which version opened it last.** This build writes its version into the
//! database each time it opens it ([`OPENED_BY`]). A database without that
//! record was left by a version from before the record existed, and counts
//! as another version's. Such a version leaves one trace of itself: its
//! page writes the version it is under `lastSeenVersion`. So where this
//! version's page has written its own there ([`PAGE_SEEN`]) and another
//! version is named there later, that other version has had the data since
//! ([`left_by_another`]).
//!
//! **Putting the copy back.** [`restore`] first sets the current database
//! aside, whole, as a named file in the same folder, and only then lets the
//! kept copy take its place, on the connection that is already open. The
//! trial's marker is carried over so that a restore never moves it back,
//! and the restored database's ledger gets a record of the restore. If any
//! step fails, the database set aside is put back. A file set aside is
//! never removed by anything here but [`delete_set_aside`], which the person
//! asks for, and [`put_back`] once the data in it is the database again.
//!
//! **A going-back that did not finish.** From the moment a restore begins
//! to the moment the earlier version has the data, a small record
//! ([`GOING`]) beside the copy's own says a going-back is under way, which
//! file the data is set aside in, and, once the installer has been started,
//! what the database's files held at that moment. The process ends when
//! the installer starts, so whether the installer finished is found at the
//! next start ([`at_start`]), before anything opens the data: where the
//! earlier version never had it, the data set aside is put back, and the
//! person is told. Data another version has worked on since is never
//! written over.
//!
//! **Data set aside, put back when asked.** A file of data set aside can be
//! made the data again ([`ask_put_back`]): at the next start, the data as
//! it is then is first set aside whole in a file of its own, and only then
//! does the chosen file take its place.
//!
//! **What is in these files.** Everything the database held at that time,
//! saved logins in their encrypted form included. They stay in the data
//! folder, readable by the same account alone, and are part of no export
//! and no diagnostic bundle.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::licence::marker::{self, Place as _};
use crate::mcp::ledger;

/// The folder inside the data folder that holds the copy, its record and
/// any data set aside.
pub const FOLDER: &str = "before-update";

/// The record beside the copy.
pub const RECORD: &str = "kept.json";

/// The setting that holds the version that last opened the database.
pub const OPENED_BY: &str = "dataOpenedBy";

/// The setting that holds the version whose page has written itself as the
/// last seen, while that version was the one that opened the database.
pub const PAGE_SEEN: &str = "dataOpenedBySeen";

/// The record of a going-back under way, beside [`RECORD`].
pub const GOING: &str = "going-back.json";

/// The file in the data folder that a running copy of the application
/// holds locked for as long as it runs.
pub const IN_USE: &str = "in-use.lock";

/// The kind of the ledger's record of a restore.
pub const RESTORED_KIND: &str = "data_restored";

/// The kind of the ledger's record of a going-back that did not finish.
pub const UNFINISHED_KIND: &str = "going_back_unfinished";

/// The kind of the ledger's record of data set aside made the data again.
pub const PUT_BACK_KIND: &str = "data_put_back";

/// The kind of the ledger's record of a kept copy, or data set aside,
/// deleted.
pub const DELETED_KIND: &str = "kept_data_deleted";

const COPY_PREFIX: &str = "data-before-";
const SET_ASIDE_PREFIX: &str = "data-set-aside-from-";
const DB_SUFFIX: &str = ".db";
const PARTIAL_SUFFIX: &str = ".partial";

/// Room left on the disk beyond the copy itself.
const MARGIN: u64 = 16 * 1024 * 1024;

/// How many times a copy waits a tenth of a second for a database in use.
const WAITS: u32 = 50;

/// The copy that is kept.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KeptCopy {
    /// The copy's file, in [`FOLDER`].
    pub file: String,
    /// The version that was about to open the data.
    pub opened_by: String,
    /// The version that had the data before, where the data said.
    pub left_by: Option<String>,
    /// When the copy was made.
    pub at_ms: i64,
    /// Its size.
    pub bytes: u64,
    /// The schema version it holds.
    pub schema: i64,
}

/// A copy that could not be made.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Missed {
    /// The version that was about to open the data.
    pub opened_by: String,
    pub at_ms: i64,
    /// Why there is no copy from then.
    pub why: String,
}

/// What a start did about a going-back that had not finished, or about
/// data set aside that was asked to be put back.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum What {
    /// The going-back did not finish, and the data set aside was put back.
    DataPutBack,
    /// The going-back did not finish; the data had been left as it was.
    DataAsItWas,
    /// The going-back did not finish, and the data set aside could not be
    /// put back: it is still in its file.
    NotPutBack,
    /// Data set aside was made the data again, as asked; the data until
    /// then is set aside.
    PutBackAsAsked,
    /// Data set aside was asked to be put back and could not be.
    NotPutBackAsAsked,
}

/// What the person is told at start, until they have read it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub at_ms: i64,
    pub what: What,
    /// The version that was going back, and the one it was going back to.
    pub from: Option<String>,
    pub to: Option<String>,
    /// The file of data set aside that was put back, or was to be.
    pub file: Option<String>,
    /// The file the data as it was until this start is set aside in.
    pub set_aside: Option<String>,
    /// Why it could not be done, when it could not.
    pub why: Option<String>,
}

/// What [`RECORD`] holds.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Record {
    copy: Option<KeptCopy>,
    missed: Option<Missed>,
    /// The file of data set aside that is put back at the next start.
    #[serde(default)]
    put_back: Option<String>,
    /// What the last start has to say, until it is read.
    #[serde(default)]
    note: Option<Note>,
}

/// How far a going-back had got when [`GOING`] was last written.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// The copy is being put in the data's place, by this process. No
    /// installer has been started, so no other version has the data.
    Restoring,
    /// The data is ready and the installer was started.
    Handed,
}

/// What [`GOING`] holds.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Going {
    /// The version going back, and the one it goes back to.
    pub from: String,
    pub to: String,
    pub stage: Stage,
    /// The file the data is set aside in, when the copy was put back; none
    /// when the data was left as it is.
    pub set_aside: Option<String>,
    /// What the database's files held when the installer was started, when
    /// the copy was put back: files that still hold exactly that were
    /// opened by no version since.
    pub digest: Option<String>,
    pub at_ms: i64,
}

/// The copy as the page is told of it.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CopyView {
    #[serde(flatten)]
    pub copy: KeptCopy,
    /// The file's full path, to show the folder it is in.
    pub path: String,
    /// Whether it was taken the last time the running version first
    /// opened the data: only such a copy is put back.
    pub restorable: bool,
    /// Why it is not put back, when it is not.
    pub why_not: Option<String>,
}

/// A database set aside by a restore.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SetAside {
    pub file: String,
    pub path: String,
    /// When it was written.
    pub at_ms: i64,
    pub bytes: u64,
}

/// Everything kept, for Settings.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub folder: String,
    pub copy: Option<CopyView>,
    pub missed: Option<Missed>,
    pub set_aside: Vec<SetAside>,
    /// The name the current data would be set aside under by a restore now.
    pub set_aside_as: String,
    /// The file of data set aside that is put back at the next start, when
    /// one was asked for.
    pub put_back: Option<String>,
    /// What the last start has to say, until it is read.
    pub note: Option<Note>,
}

/// The kept folder of a data folder.
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

/// The lock this process holds on the data folder, from [`alone`] until
/// the process ends.
static HELD: std::sync::Mutex<Option<std::fs::File>> = std::sync::Mutex::new(None);

/// What taking the lock on a data folder found.
enum Taken {
    /// This process has it, for as long as the file is held.
    Mine(std::fs::File),
    /// Another copy of the application has it.
    Another,
    /// The system could not say, and why.
    Unknown(String),
}

fn take(data_dir: &Path) -> Taken {
    let file = match std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data_dir.join(IN_USE))
    {
        Ok(file) => file,
        Err(e) => return Taken::Unknown(e.to_string()),
    };
    match file.try_lock() {
        Ok(()) => Taken::Mine(file),
        Err(std::fs::TryLockError::WouldBlock) => Taken::Another,
        Err(std::fs::TryLockError::Error(e)) => Taken::Unknown(e.to_string()),
    }
}

/// Whether this process is the only copy of the application running on
/// `data_dir`: it takes a lock on [`IN_USE`] there and holds it until the
/// process ends, however it ends. A second copy started while the first
/// runs finds the lock taken, and leaves alone what the first may be in
/// the middle of: a going-back, or data waiting to be put back.
///
/// Where the system cannot say (the folder takes no locks), the answer is
/// yes: a going-back that did not finish is still seen to.
pub fn alone(data_dir: &Path) -> bool {
    let mut held = HELD.lock().unwrap_or_else(|p| p.into_inner());
    if held.is_some() {
        return true;
    }
    match take(data_dir) {
        Taken::Mine(file) => {
            *held = Some(file);
            true
        }
        Taken::Another => false,
        Taken::Unknown(why) => {
            crate::applog::warn(
                "kept",
                &format!("whether another copy is running could not be told: {why}"),
            );
            true
        }
    }
}

fn read_record(dir: &Path) -> Record {
    read_record_as_written(dir)
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// The record as it is on the disk: `Ok(None)` where there is none, and an
/// error where there is one that cannot be read, which is not the same as
/// a record that names nothing.
fn read_record_as_written(dir: &Path) -> Result<Option<Record>, ()> {
    match std::fs::read_to_string(dir.join(RECORD)) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|_| ()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

/// Writes `text` as the file `name` in `dir`, whole: beside itself first,
/// then into place.
fn write_beside(dir: &Path, name: &str, text: &str) -> std::io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::create_dir_all(dir)?;
    std::fs::write(&tmp, text)?;
    crate::db::owner_only(&tmp);
    std::fs::rename(&tmp, dir.join(name))
}

fn write_record(dir: &Path, record: &Record) -> Result<(), String> {
    let text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())? + "\n";
    write_beside(dir, RECORD, &text)
        .map_err(|e| format!("the record of the copy could not be written: {e}"))
}

/// The going-back under way, when one is on record.
pub fn going(data_dir: &Path) -> Option<Going> {
    std::fs::read_to_string(folder(data_dir).join(GOING))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn write_going(dir: &Path, going: &Going) -> Result<(), String> {
    let text = serde_json::to_string_pretty(going).map_err(|e| e.to_string())? + "\n";
    write_beside(dir, GOING, &text)
        .map_err(|e| format!("the going-back could not be put on record: {e}"))
}

/// The going-back is over, in this process: its record goes. Says whether
/// it is gone.
pub fn going_ended(data_dir: &Path) -> bool {
    let path = folder(data_dir).join(GOING);
    match std::fs::remove_file(&path) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// The data is ready and the installer is about to be started: written
/// down before it is, so that a start which finds the record knows whether
/// the earlier version ever had the data. `set_aside` is the file the data
/// was set aside in when the copy was put back on `conn`; with it the
/// record holds what the database's files hold now.
pub fn going_handed(
    data_dir: &Path,
    conn: &Connection,
    from: &str,
    to: &str,
    set_aside: Option<&Path>,
    now_ms: i64,
) -> Result<(), String> {
    let digest = match set_aside {
        Some(_) => {
            let path = conn
                .path()
                .filter(|p| !p.is_empty())
                .ok_or("the database is not a file")?;
            Some(files_digest(Path::new(path))?)
        }
        None => None,
    };
    write_going(
        &folder(data_dir),
        &Going {
            from: from.to_string(),
            to: to.to_string(),
            stage: Stage::Handed,
            set_aside: set_aside
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned()),
            digest,
            at_ms: now_ms,
        },
    )
}

/// The installer did not take over and the data set aside could not be
/// put back by this process: the record says the restore is unfinished
/// again, so the next start puts the data back before anything opens it.
pub fn going_unfinished(data_dir: &Path) {
    let dir = folder(data_dir);
    if let Some(mut going) = going(data_dir) {
        going.stage = Stage::Restoring;
        going.digest = None;
        if let Err(e) = write_going(&dir, &going) {
            crate::applog::warn("kept", &e);
        }
    }
}

/// What the files of the database at `db_path` hold, as one digest: the
/// file itself and the write-ahead log beside it. A log that is not there
/// counts as an empty one, which is what it is to whoever opens the
/// database.
fn files_digest(db_path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut all = Sha256::new();
    let log = PathBuf::from(format!("{}-wal", db_path.display()));
    for (path, may_be_absent) in [(db_path, false), (log.as_path(), true)] {
        let mut part = Sha256::new();
        match std::fs::File::open(path) {
            Ok(mut file) => {
                std::io::copy(&mut file, &mut part)
                    .map_err(|e| format!("the data could not be read: {e}"))?;
            }
            Err(e) if may_be_absent && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("the data could not be read: {e}")),
        }
        all.update(part.finalize());
    }
    Ok(format!("{:x}", all.finalize()))
}

/// A version as part of a file's name: its digits, letters, dots and
/// dashes, and nothing a path could be made of.
fn plain(version: &str) -> String {
    let kept: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    if kept.trim_matches('.').is_empty() {
        "unknown".into()
    } else {
        kept
    }
}

/// Whether `name` is a file of ours with `prefix`: a plain name, never a
/// path. The record and the page only ever name files, and a name that is
/// not one of these is not acted on.
fn is_ours(name: &str, prefix: &str) -> bool {
    name.starts_with(prefix)
        && name.ends_with(DB_SUFFIX)
        && name.len() > prefix.len() + DB_SUFFIX.len()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && !name.contains("..")
}

/// Whether `v` is a release's version: numbers and dots, not all zero. The
/// `0` a schema step writes for an upgraded install is not one.
fn is_release(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or_default();
    !core.is_empty()
        && core
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && core.bytes().any(|b| b.is_ascii_digit() && b != b'0')
}

/// What a database says of who opened it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    /// [`OPENED_BY`].
    pub by: Option<String>,
    /// [`PAGE_SEEN`].
    pub page_seen: Option<String>,
    /// `lastSeenVersion`, which every version's page writes.
    pub last_seen: Option<String>,
    /// The schema version, absent where the file holds no schema at all.
    pub schema: Option<i64>,
}

fn read_opened(conn: &Connection) -> Opened {
    let setting = |key: &str| {
        conn.query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
    };
    Opened {
        by: setting(OPENED_BY),
        page_seen: setting(PAGE_SEEN),
        last_seen: setting(crate::db::LAST_SEEN_VERSION_KEY),
        schema: schema_of(conn),
    }
}

fn schema_of(conn: &Connection) -> Option<i64> {
    conn.query_row("SELECT version FROM schema_info LIMIT 1", [], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

/// Whether another version than `running` had the data last. `None` when
/// this version did; `Some(None)` when another did and the data does not
/// say which; `Some(Some(version))` when it does.
pub fn left_by_another(opened: &Opened, running: &str) -> Option<Option<String>> {
    // A file with no schema in it was never this application's data.
    opened.schema?;
    let named = opened
        .last_seen
        .as_deref()
        .map(str::trim)
        .filter(|v| is_release(v) && *v != running);
    match opened.by.as_deref().map(str::trim) {
        // No record: left by a version from before the record was kept.
        None | Some("") => Some(named.map(str::to_string)),
        // Another version's record, written by this version when it handed
        // the data to that one, while this version's page is still the
        // last to have named itself: the hand-over never happened. The
        // other version's page would have named itself on its first start.
        Some(by)
            if by != running
                && opened.page_seen.as_deref() == Some(running)
                && opened.last_seen.as_deref().map(str::trim) == Some(running) =>
        {
            None
        }
        // Another version's record. Where that version's page had named
        // it and another is named now, a version that keeps no record had
        // the data later still.
        Some(by) if by != running => Some(Some(
            named
                .filter(|_| opened.page_seen.as_deref() == Some(by))
                .unwrap_or(by)
                .to_string(),
        )),
        // This version opened it before. Its page has since written its own
        // version as the last seen; another version named there now ran
        // afterwards. Before the page has written, the name there is only
        // the one the first copy was taken for.
        Some(_) => match named {
            Some(other) if opened.page_seen.as_deref() == Some(running) => {
                Some(Some(other.to_string()))
            }
            _ => None,
        },
    }
}

/// What [`before_opening`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// There was nothing to keep: no database, or one this version had last.
    Nothing,
    /// The copy that is now the one kept.
    Kept(KeptCopy),
    /// No copy could be made, and why. The record says the same.
    Missed(String),
}

/// What the start found, for [`opened`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Before {
    /// Whether another version had the data last.
    pub another: bool,
    pub outcome: Outcome,
}

/// Before a database is opened for use: when another version had it last,
/// keeps a whole copy of it as it is. Never fails; what could not be done
/// is in the outcome and in the record.
pub fn before_opening(data_dir: &Path, db_path: &Path, running: &str, now_ms: i64) -> Before {
    let nothing = |another| Before {
        another,
        outcome: Outcome::Nothing,
    };
    if !db_path.is_file() {
        return nothing(false);
    }
    // As it is, and never made where there is none.
    let Ok(src) = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return nothing(false);
    };
    let found = read_opened(&src);
    let Some(left_by) = left_by_another(&found, running) else {
        return nothing(false);
    };
    let dir = folder(data_dir);
    let made = found
        .schema
        .ok_or_else(|| "the data holds no schema".to_string())
        .and_then(|schema| {
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("the folder for it could not be made: {e}"))?;
            room_for(database_bytes(&src), &dir)?;
            let file = format!("{COPY_PREFIX}{}-{now_ms}{DB_SUFFIX}", plain(running));
            let bytes = write_whole(&src, &dir.join(&file), Some(schema))?;
            Ok(KeptCopy {
                file,
                opened_by: running.to_string(),
                left_by: left_by.clone(),
                at_ms: now_ms,
                bytes,
                schema,
            })
        });
    drop(src);
    let mut record = read_record(&dir);
    let outcome = match made {
        Ok(copy) => {
            let before = record.clone();
            record.copy = Some(copy.clone());
            record.missed = None;
            match write_record(&dir, &record) {
                Ok(()) => {
                    // Only now does the old copy go: the new one is whole
                    // and the record names it.
                    sweep(&dir, &copy.file);
                    Outcome::Kept(copy)
                }
                Err(why) => {
                    // Not left on the disk where nothing lists it.
                    remove_whole(&dir.join(&copy.file));
                    record = before;
                    Outcome::Missed(why)
                }
            }
        }
        Err(why) => Outcome::Missed(why),
    };
    if let Outcome::Missed(why) = &outcome {
        record.missed = Some(Missed {
            opened_by: running.to_string(),
            at_ms: now_ms,
            why: why.clone(),
        });
        // A record that cannot be written is said in the log by the caller.
        let _ = write_record(&dir, &record);
    }
    Before {
        another: true,
        outcome,
    }
}

/// After the database is open for use: writes down that this version has
/// it. `another` is what [`before_opening`] found.
pub fn opened(conn: &Connection, running: &str, another: bool) -> rusqlite::Result<()> {
    let found = read_opened(conn);
    if another || found.by.as_deref() != Some(running) {
        crate::db::set_setting(conn, OPENED_BY, Some(running))?;
        // Whatever an earlier run of this version noted no longer holds.
        crate::db::set_setting(conn, PAGE_SEEN, None)?;
    }
    if found.last_seen.as_deref() == Some(running) {
        crate::db::set_setting(conn, PAGE_SEEN, Some(running))?;
    }
    Ok(())
}

/// The page has written `value` as the last version seen. When that is the
/// running version and this version is the one that opened the database,
/// it is noted, so another version named there later is known to have run
/// since.
pub fn page_named(conn: &Connection, value: Option<&str>, running: &str) {
    if value != Some(running) || read_opened(conn).by.as_deref() != Some(running) {
        return;
    }
    if let Err(e) = crate::db::set_setting(conn, PAGE_SEEN, Some(running)) {
        crate::applog::warn(
            "kept",
            &format!("the version the page named could not be noted: {e}"),
        );
    }
}

/// Before an earlier version is installed with the data kept as it is:
/// the database says that version has it, so the next newer version to
/// open it keeps a copy first. [`opened`] undoes it.
pub fn handed_to(conn: &Connection, version: &str) -> rusqlite::Result<()> {
    crate::db::set_setting(conn, OPENED_BY, Some(version))
}

/// Everything kept in a data folder, for Settings.
pub fn status(data_dir: &Path, running: &str) -> Kept {
    let dir = folder(data_dir);
    let record = read_record(&dir);
    let missed = record.missed;
    let copy = record
        .copy
        .filter(|c| is_ours(&c.file, COPY_PREFIX) && dir.join(&c.file).is_file())
        .map(|copy| {
            let why_not = not_put_back(&copy, missed.as_ref(), running);
            CopyView {
                path: dir.join(&copy.file).to_string_lossy().into_owned(),
                restorable: why_not.is_none(),
                why_not,
                copy,
            }
        });
    let set_aside = set_aside_files(&dir);
    Kept {
        folder: dir.to_string_lossy().into_owned(),
        copy,
        missed,
        put_back: record
            .put_back
            .filter(|asked| set_aside.iter().any(|f| &f.file == asked)),
        set_aside,
        set_aside_as: next_set_aside(&dir, running),
        note: record.note,
    }
}

/// Why `copy` is not one to put back under `running`, when it is not: it
/// was taken before another version first opened the data, or a later
/// first opening by this version went without a copy, so that this one is
/// from before an earlier time than the last.
fn not_put_back(copy: &KeptCopy, missed: Option<&Missed>, running: &str) -> Option<String> {
    if copy.opened_by != running {
        return Some(format!(
            "The copy that is kept is from before version {} first opened the data, not this version.",
            copy.opened_by
        ));
    }
    match missed {
        Some(missed) if missed.opened_by == running && missed.at_ms > copy.at_ms => Some(format!(
            "The copy that is kept is from an earlier time this version first opened the data: the last time, no copy could be kept ({}).",
            missed.why
        )),
        _ => None,
    }
}

fn set_aside_files(dir: &Path) -> Vec<SetAside> {
    let mut found: Vec<SetAside> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata().ok()?;
            if !meta.is_file() || !is_ours(&file, SET_ASIDE_PREFIX) {
                return None;
            }
            let at_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as i64);
            Some(SetAside {
                path: entry.path().to_string_lossy().into_owned(),
                file,
                at_ms,
                bytes: meta.len(),
            })
        })
        .collect();
    found.sort_by(|a, b| (a.at_ms, &a.file).cmp(&(b.at_ms, &b.file)));
    found
}

/// The first name not taken for data set aside by `running`.
fn next_set_aside(dir: &Path, running: &str) -> String {
    let stem = format!("{SET_ASIDE_PREFIX}{}", plain(running));
    let mut name = format!("{stem}{DB_SUFFIX}");
    let mut n = 2;
    while dir.join(&name).exists() || dir.join(format!("{name}{PARTIAL_SUFFIX}")).exists() {
        name = format!("{stem}-{n}{DB_SUFFIX}");
        n += 1;
    }
    name
}

/// Deletes the kept copy. The record then says there is none.
pub fn delete_copy(data_dir: &Path) -> Result<(), String> {
    let dir = folder(data_dir);
    let mut record = read_record(&dir);
    let Some(copy) = record.copy.take() else {
        return Ok(());
    };
    if is_ours(&copy.file, COPY_PREFIX) {
        let path = dir.join(&copy.file);
        if path.exists() {
            std::fs::remove_file(&path)
                .map_err(|e| format!("The copy could not be deleted: {e}"))?;
        }
        remove_database(&path);
    }
    write_record(&dir, &record).map_err(|e| format!("The copy is deleted, but {e}."))
}

/// Deletes one file of data set aside, by its name as [`status`] lists it.
/// Not the file that is put back at the next start: that is called off
/// first.
pub fn delete_set_aside(data_dir: &Path, file: &str) -> Result<(), String> {
    let dir = folder(data_dir);
    if !is_ours(file, SET_ASIDE_PREFIX) || !dir.join(file).is_file() {
        return Err(format!("{file} is not data set aside here."));
    }
    if read_record(&dir).put_back.as_deref() == Some(file) {
        return Err(format!(
            "{file} is put back as your data when Corelens next starts. Call that off first."
        ));
    }
    std::fs::remove_file(dir.join(file))
        .map_err(|e| format!("{file} could not be deleted: {e}"))?;
    remove_database(&dir.join(file));
    Ok(())
}

/// What a kept file says of itself before it is deleted, for the ledger:
/// its size, and the head of the application's chain in it. `None` where
/// the file is not one of ours or is not there.
pub fn described(data_dir: &Path, file: &str) -> Option<serde_json::Value> {
    let dir = folder(data_dir);
    if !(is_ours(file, COPY_PREFIX) || is_ours(file, SET_ASIDE_PREFIX)) {
        return None;
    }
    let path = dir.join(file);
    let bytes = std::fs::metadata(&path).ok().filter(|m| m.is_file())?.len();
    let head = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()
    .and_then(|conn| {
        chain_heads(&conn)
            .into_iter()
            .find(|(chain, _, _)| chain == ledger::APP_CHAIN)
    });
    Some(json!({
        "file": file,
        "bytes": bytes,
        "head": head.map(|(_, seq, hash)| json!({ "seq": seq, "hash": hash })),
    }))
}

/// The name of the kept copy's file, when one is kept.
pub fn copy_file(data_dir: &Path) -> Option<String> {
    read_record(&folder(data_dir)).copy.map(|c| c.file)
}

/// The head of every chain of the ledger on `conn`: its name, the number
/// of its last record and that record's hash. Empty where there is no
/// ledger to read.
fn chain_heads(conn: &Connection) -> Vec<(String, i64, String)> {
    let read = || -> rusqlite::Result<Vec<(String, i64, String)>> {
        let mut q = conn.prepare(
            "SELECT l.chain, l.seq, l.hash FROM ledger l \
             JOIN (SELECT chain, MAX(seq) AS seq FROM ledger GROUP BY chain) h \
               ON h.chain = l.chain AND h.seq = l.seq ORDER BY l.chain",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect()
    };
    read().unwrap_or_default()
}

/// Asks for the data set aside in `file` to be made the data again when
/// the application next starts ([`at_start`] does it). Refused for a file
/// that is not whole, or that a newer version than this one set aside.
pub fn ask_put_back(data_dir: &Path, file: &str) -> Result<(), String> {
    let dir = folder(data_dir);
    if !is_ours(file, SET_ASIDE_PREFIX) || !dir.join(file).is_file() {
        return Err(format!("{file} is not data set aside here."));
    }
    can_be_put_back(&dir.join(file)).map_err(|why| format!("{file} cannot be put back: {why}."))?;
    let mut record = read_record(&dir);
    record.put_back = Some(file.to_string());
    write_record(&dir, &record).map_err(|e| format!("Nothing was changed: {e}."))
}

/// Calls off what [`ask_put_back`] asked for.
pub fn call_off_put_back(data_dir: &Path) -> Result<(), String> {
    let dir = folder(data_dir);
    let mut record = read_record(&dir);
    if record.put_back.take().is_none() {
        return Ok(());
    }
    write_record(&dir, &record).map_err(|e| format!("It is still asked for: {e}."))
}

/// Whether the file of data set aside at `path` can be the data of this
/// version: it is whole, and no newer version's schema than this one's.
/// Gives its schema.
fn can_be_put_back(path: &Path) -> Result<Option<i64>, String> {
    let from = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(say)?;
    whole(&from, None).map_err(|why| format!("it is not whole ({why})"))?;
    let schema = schema_of(&from);
    match schema {
        None => Err("it holds no data of this application".into()),
        Some(schema) if schema > crate::db::SCHEMA_VERSION => Err(format!(
            "a newer version of Corelens set it aside (its schema is {schema}, and this version's is {}); install that version to put it back",
            crate::db::SCHEMA_VERSION
        )),
        Some(_) => Ok(schema),
    }
}

/// The note the last start left has been read: it goes.
pub fn note_read(data_dir: &Path) -> Result<(), String> {
    let dir = folder(data_dir);
    let mut record = read_record(&dir);
    if record.note.take().is_none() {
        return Ok(());
    }
    write_record(&dir, &record)
}

/// What a restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// The file the data as it was is set aside in.
    pub set_aside: PathBuf,
    /// When the copy now in use was taken.
    pub copy_at_ms: i64,
}

/// Why a restore did not happen, and what state it left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreError {
    /// Nothing was changed: the data is as it was.
    Unchanged(String),
    /// The copy is in the data's place, or part of the way there, and the
    /// data as it was could not be put back by this process. It is whole
    /// in `aside`, and the going-back's record stays, so the next start
    /// puts it back before anything opens the data.
    NotPutBack { why: String, aside: PathBuf },
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RestoreError::Unchanged(why) | RestoreError::NotPutBack { why, .. } => f.write_str(why),
        }
    }
}

/// Puts the kept copy back as the database on `conn`, the connection in
/// use, after setting the current database aside whole.
///
/// Refused unless the copy was taken the last time `running` first opened
/// the data. Nothing is changed unless the data set aside is whole; and
/// when a later step fails, it is put back and the error says so.
///
/// From before the data set aside is written until the caller ends it
/// ([`going_ended`]) or hands over ([`going_handed`]), the going-back is on
/// record as a restore under way: a process that dies in between leaves a
/// start that puts the data set aside back.
pub fn restore(
    conn: &mut Connection,
    data_dir: &Path,
    running: &str,
    going_to: &str,
    now_ms: i64,
) -> Result<Restored, RestoreError> {
    let unchanged = |why: String| RestoreError::Unchanged(why);
    let dir = folder(data_dir);
    let record = read_record(&dir);
    let copy = record
        .copy
        .filter(|c| is_ours(&c.file, COPY_PREFIX) && dir.join(&c.file).is_file())
        .ok_or_else(|| {
            unchanged("There is no copy of the data from before this version to put back.".into())
        })?;
    if let Some(why) = not_put_back(&copy, record.missed.as_ref(), running) {
        return Err(unchanged(format!("{why} It is not put back.")));
    }
    let from = Connection::open_with_flags(
        dir.join(&copy.file),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| unchanged(format!("The copy could not be opened: {e}.")))?;
    // The copy is read through before anything is changed.
    whole(&from, Some(copy.schema))
        .map_err(|why| unchanged(format!("The copy is not whole: {why}.")))?;
    let ledger_held = ledger::verify(&from, ledger::APP_CHAIN)
        .map(|v| v.ok())
        .unwrap_or(false);
    let marker_before = marker_held(conn);
    // What the ledger held when it was set aside: the restored one says
    // which chains end earlier in it, and where each stood.
    let heads_before = chain_heads(conn);

    room_for(database_bytes(conn), &dir).map_err(|why| {
        unchanged(format!(
            "The data as it is now could not be set aside: {why}."
        ))
    })?;
    let name = next_set_aside(&dir, running);
    let aside = dir.join(&name);
    // On record before the first byte is written: whatever happens to this
    // process from here on, the next start knows where the data is.
    write_going(
        &dir,
        &Going {
            from: running.to_string(),
            to: going_to.to_string(),
            stage: Stage::Restoring,
            set_aside: Some(name.clone()),
            digest: None,
            at_ms: now_ms,
        },
    )
    .map_err(|why| unchanged(format!("Nothing was changed: {why}.")))?;
    if let Err(why) = write_whole(conn, &aside, schema_of(conn)) {
        going_ended(data_dir);
        return Err(unchanged(format!(
            "The data as it is now could not be set aside: {why}."
        )));
    }

    let put = (|| -> Result<(), String> {
        copy_pages(&from, conn)?;
        whole(conn, Some(copy.schema))?;
        // The trial's start and the latest time seen never go back.
        marker_never_back(conn, marker_before.as_deref())?;
        // The restore is on record in the database it produced, with what
        // of the ledger is now only in the data set aside.
        let (ended_earlier, records_set_aside) = left_out(&heads_before, &chain_heads(conn));
        ledger::append(
            conn,
            ledger::APP_CHAIN,
            &ledger::Record {
                at_ms: now_ms,
                kind: RESTORED_KIND.to_string(),
                project_id: None,
                actor: ledger::ENGINEER.to_string(),
                body: json!({
                    "what": "The data was put back as it was before a version first opened it; the data as it was until now is set aside in a file. The ledger's records made since the copy are in that file and not here.",
                    "copyTakenAtMs": copy.at_ms,
                    "copyTakenAt": crate::mcp::audit_time(copy.at_ms),
                    "copyTakenBeforeVersion": copy.opened_by,
                    "copyLeftByVersion": copy.left_by,
                    "copySchema": copy.schema,
                    "restoredByVersion": running,
                    "goingBackToVersion": going_to,
                    "setAsideFile": name,
                    "setAsideFolder": format!("{FOLDER}, in the data folder"),
                    "setAsideRecords": records_set_aside,
                    "setAsideChains": ended_earlier,
                    "osAccount": ledger::os_account(),
                }),
            },
        )
        .map_err(|e| format!("the restore could not be put on record in the ledger ({e})"))?;
        let holds = ledger::verify(conn, ledger::APP_CHAIN)
            .map(|v| v.ok())
            .unwrap_or(false);
        if ledger_held && !holds {
            return Err("the ledger did not verify once the copy was in place".into());
        }
        Ok(())
    })();
    drop(from);
    match put {
        Ok(()) => {
            settle(conn);
            Ok(Restored {
                set_aside: aside,
                copy_at_ms: copy.at_ms,
            })
        }
        Err(why) => Err(match put_back(conn, &aside) {
            Ok(()) => {
                going_ended(data_dir);
                unchanged(format!(
                    "The copy could not be put back: {why}. Nothing was changed: the data is as it was."
                ))
            }
            Err(worse) => RestoreError::NotPutBack {
                why: format!(
                    "The copy could not be put back: {why}. The data as it was could not be put back either ({worse}); it is whole in the file {}.",
                    aside.display()
                ),
                aside,
            },
        }),
    }
}

/// The chains of `before` that end earlier in `after`, or are not in it
/// at all, each with the head it had and the record it ends at now; and
/// how many records that is in all.
fn left_out(
    before: &[(String, i64, String)],
    after: &[(String, i64, String)],
) -> (Vec<serde_json::Value>, i64) {
    let mut records = 0;
    let chains = before
        .iter()
        .filter_map(|(chain, seq, hash)| {
            let now = after.iter().find(|(c, _, _)| c == chain);
            if now.is_some_and(|(_, s, h)| s == seq && h == hash) {
                return None;
            }
            let ends_at = now.map_or(0, |(_, s, _)| *s);
            records += (seq - ends_at).max(0);
            Some(json!({
                "chain": chain,
                "head": { "seq": seq, "hash": hash },
                "endsAtHere": ends_at,
            }))
        })
        .collect();
    (chains, records)
}

#[cfg(test)]
thread_local! {
    /// Makes [`put_back`] fail on this thread, as a disk that cannot be
    /// read would: what follows such a failure is tested with it.
    pub(crate) static PUT_BACK_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The trial's marker the database on `conn` holds, when it holds one.
fn marker_held(conn: &Connection) -> Option<String> {
    match marker::DbPlace(conn).read() {
        marker::Read::Present(text) => Some(text),
        _ => None,
    }
}

/// After other data has taken the place of the database on `conn`: the
/// trial's start and the latest time seen are not earlier in it than in
/// `before`, the marker the database held until then.
fn marker_never_back(conn: &Connection, before: Option<&str>) -> Result<(), String> {
    let brought = marker_held(conn);
    if let Some(text) = marker::never_back(before, brought.as_deref()) {
        if brought.as_deref() != Some(text.as_str()) {
            marker::DbPlace(conn).write(&text)?;
        }
    }
    Ok(())
}

/// The database in `file` over the database on `conn`, every page, and
/// read back whole. The file is left as it is.
fn in_place_of(conn: &mut Connection, file: &Path) -> Result<(), String> {
    #[cfg(test)]
    if PUT_BACK_FAILS.with(|f| f.get()) {
        return Err("the file could not be read".into());
    }
    let from = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(say)?;
    let schema = schema_of(&from);
    copy_pages(&from, conn)?;
    whole(conn, schema)
}

/// The file of data set aside that is the database again: gone. It held
/// nothing else.
fn gone_as_a_file(aside: &Path) {
    remove_database(aside);
    if let Err(e) = std::fs::remove_file(aside) {
        crate::applog::warn(
            "kept",
            &format!("the data set aside was put back, and its file could not be removed: {e}"),
        );
    }
}

/// Makes the database set aside in `aside` the database on `conn` again,
/// and removes the file once it is. On an error the file is left.
pub fn put_back(conn: &mut Connection, aside: &Path) -> Result<(), String> {
    in_place_of(conn, aside)?;
    settle(conn);
    gone_as_a_file(aside);
    Ok(())
}

/// What [`at_start`] does about a going-back on record.
fn unfinished(
    dir: &Path,
    db_path: &Path,
    going: &Going,
    running: &str,
    now_ms: i64,
) -> Option<Note> {
    let note = |what, file: Option<&str>, why: Option<String>| Note {
        at_ms: now_ms,
        what,
        from: Some(going.from.clone()),
        to: Some(going.to.clone()),
        file: file.map(str::to_string),
        set_aside: None,
        why,
    };
    // This is the version it went back to: it happened.
    if going.to == running && going.stage == Stage::Handed {
        return None;
    }
    // Only the version that was going back undoes its own going-back. Any
    // other version was installed since, by other means: the data it finds
    // is what it opens, and the data set aside stays in its file, where
    // Settings lists it and can put it back.
    if going.from != running {
        return None;
    }
    let Some(name) = going
        .set_aside
        .as_deref()
        .filter(|n| is_ours(n, SET_ASIDE_PREFIX))
    else {
        // The data was left as it is. Where this version's page is still
        // the last to have named itself, the earlier version never ran.
        let never_ran = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()
        .map(|conn| read_opened(&conn))
        .is_some_and(|found| found.last_seen.as_deref().map(str::trim) == Some(running));
        return never_ran.then(|| note(What::DataAsItWas, None, None));
    };
    let aside = dir.join(name);
    match going.stage {
        // No installer was started. A file under its name is whole: the
        // copy may be in the data's place, and the file is the data. No
        // file: the data was never touched.
        Stage::Restoring => {
            if !aside.is_file() {
                return None;
            }
        }
        // The installer was started. Files that still hold what they held
        // then were opened by no version since; anything else is another
        // version's work, and is left alone.
        Stage::Handed => {
            let untouched = going.digest.is_some()
                && files_digest(db_path).ok().as_deref() == going.digest.as_deref();
            if !untouched {
                return None;
            }
            if !aside.is_file() {
                return Some(note(
                    What::NotPutBack,
                    Some(name),
                    Some("the file it was set aside in is no longer there".into()),
                ));
            }
        }
    }
    let put = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(say)
    .and_then(|mut conn| put_back(&mut conn, &aside));
    Some(match put {
        Ok(()) => note(What::DataPutBack, Some(name), None),
        Err(why) => note(What::NotPutBack, Some(name), Some(why)),
    })
}

/// What [`at_start`] does about data set aside that was asked to be put
/// back: the data as it is now is set aside whole, then `file` takes its
/// place. Anything that fails leaves the data as it was.
fn put_back_as_asked(dir: &Path, db_path: &Path, file: &str, running: &str, now_ms: i64) -> Note {
    let note = |what, set_aside: Option<String>, why: Option<String>| Note {
        at_ms: now_ms,
        what,
        from: None,
        to: None,
        file: Some(file.to_string()),
        set_aside,
        why,
    };
    let done = (|| -> Result<String, String> {
        let asked = dir.join(file);
        if !is_ours(file, SET_ASIDE_PREFIX) || !asked.is_file() {
            return Err("the file is no longer there".into());
        }
        can_be_put_back(&asked)?;
        let mut conn = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(say)?;
        room_for(database_bytes(&conn), dir)?;
        let marker_before = marker_held(&conn);
        let name = next_set_aside(dir, running);
        let aside = dir.join(&name);
        write_whole(&conn, &aside, schema_of(&conn))
            .map_err(|why| format!("the data as it is now could not be set aside: {why}"))?;
        // The file asked for may be older than the data it replaces: the
        // trial's start and the latest time seen never go back with it.
        let put = in_place_of(&mut conn, &asked)
            .and_then(|()| marker_never_back(&conn, marker_before.as_deref()));
        match put {
            Ok(()) => {
                settle(&conn);
                gone_as_a_file(&asked);
                Ok(name)
            }
            // The file asked for is as it was. Whatever of it reached the
            // database is taken out again by the data just set aside.
            Err(why) => Err(match put_back(&mut conn, &aside) {
                Ok(()) => why,
                Err(worse) => format!(
                    "{why}; and the data as it was could not be put back either ({worse}): it is whole in the file {name}"
                ),
            }),
        }
    })();
    match done {
        Ok(name) => note(What::PutBackAsAsked, Some(name), None),
        Err(why) => note(What::NotPutBackAsAsked, None, Some(why)),
    }
}

/// At start, before anything opens the data and before a copy of it is
/// considered: a going-back that did not finish is seen to, data set aside
/// that was asked for is put back, and what a start cut short left in the
/// folder is removed. Never fails; what it did is in the note, which is
/// also kept in the record until it has been read.
pub fn at_start(data_dir: &Path, db_path: &Path, running: &str, now_ms: i64) -> Option<Note> {
    let dir = folder(data_dir);
    if !dir.is_dir() {
        return None;
    }
    tidy(&dir);
    let mut note = None;
    if let Some(going) = going(data_dir) {
        if db_path.is_file() {
            note = unfinished(&dir, db_path, &going, running, now_ms);
        }
        // Seen to, whichever way: it is not acted on twice.
        going_ended(data_dir);
    } else if dir.join(GOING).exists() {
        // A record that cannot be read says nothing that can be acted on.
        going_ended(data_dir);
    }
    let mut record = read_record(&dir);
    if let Some(file) = record.put_back.take() {
        if db_path.is_file() {
            note = Some(put_back_as_asked(&dir, db_path, &file, running, now_ms));
        }
    } else if note.is_none() {
        return None;
    }
    if note.is_some() {
        record.note = note.clone();
    }
    if let Err(e) = write_record(&dir, &record) {
        crate::applog::warn("kept", &e);
    }
    note
}

/// Puts what [`at_start`] did on record in the ledger of the database it
/// left, once that database is open for use.
pub fn on_record(conn: &Connection, note: &Note, running: &str) {
    let (kind, actor, what) = match note.what {
        What::DataPutBack => (
            UNFINISHED_KIND,
            ledger::CORELENS,
            "Going back to an earlier version did not finish: the installer never handed the data to that version. The data set aside for it was put back as the data.",
        ),
        What::DataAsItWas => (
            UNFINISHED_KIND,
            ledger::CORELENS,
            "Going back to an earlier version did not finish: the installer never handed the data to that version. The data had been left as it was.",
        ),
        What::NotPutBack => (
            UNFINISHED_KIND,
            ledger::CORELENS,
            "Going back to an earlier version did not finish, and the data set aside for it could not be put back: the data in use is the copy from before, and the data as it was is in its file.",
        ),
        What::PutBackAsAsked => (
            PUT_BACK_KIND,
            ledger::ENGINEER,
            "Data set aside was made the data again, as asked; the data as it was until then is set aside in a file. The ledger's records made in that data are in that file and not here.",
        ),
        // Nothing was changed, and nothing is recorded.
        What::NotPutBackAsAsked => return,
    };
    let appended = ledger::append(
        conn,
        ledger::APP_CHAIN,
        &ledger::Record {
            at_ms: note.at_ms,
            kind: kind.to_string(),
            project_id: None,
            actor: actor.to_string(),
            body: json!({
                "what": what,
                "fromVersion": note.from,
                "toVersion": note.to,
                "byVersion": running,
                "file": note.file,
                "setAsideFile": note.set_aside,
                "folder": format!("{FOLDER}, in the data folder"),
                "why": note.why,
                "osAccount": ledger::os_account(),
            }),
        },
    );
    if let Err(e) = appended {
        crate::applog::warn(
            "kept",
            &format!("what the start did could not be put on record in the ledger: {e}"),
        );
    }
}

/// The write-ahead log emptied into the database file, so the file alone
/// is the data. Best effort: a log left is read at the next open.
pub fn settle(conn: &Connection) {
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
}

fn say(e: rusqlite::Error) -> String {
    match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DiskFull) => "there was not enough room on the disk".into(),
        _ => e.to_string(),
    }
}

/// Copies every page of `from` over `to`, by SQLite's own backup. A
/// database in use is waited for, for a few seconds, and no longer.
fn copy_pages(from: &Connection, to: &mut Connection) -> Result<(), String> {
    let backup = Backup::new(from, to).map_err(say)?;
    let mut waits = 0;
    loop {
        match backup.step(-1).map_err(say)? {
            StepResult::Done => return Ok(()),
            StepResult::More => {}
            // Busy or locked.
            _ => {
                waits += 1;
                if waits > WAITS {
                    return Err("the database was in use and could not be read whole".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Whether the database on `conn` is whole: SQLite's own check finds
/// nothing, and it holds the schema version expected.
fn whole(conn: &Connection, schema: Option<i64>) -> Result<(), String> {
    let found: String = conn
        .query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))
        .map_err(say)?;
    if found != "ok" {
        return Err(format!("its check found {found}"));
    }
    let holds = schema_of(conn);
    if schema.is_some() && holds != schema {
        return Err(format!(
            "it holds schema {}, not {}",
            holds.map_or("none".to_string(), |v| v.to_string()),
            schema.unwrap_or_default()
        ));
    }
    Ok(())
}

/// Writes the database on `from` to the file `to`, whole or not at all:
/// beside it first, checked, and only then under its name. One file, with
/// no log beside it. Gives its size.
fn write_whole(from: &Connection, to: &Path, schema: Option<i64>) -> Result<u64, String> {
    let partial = PathBuf::from(format!("{}{PARTIAL_SUFFIX}", to.display()));
    remove_database(&partial);
    let _ = std::fs::remove_file(&partial);
    let made = (|| -> Result<(), String> {
        let mut copy = Connection::open(&partial).map_err(say)?;
        copy_pages(from, &mut copy)?;
        // The pages say the database keeps a write-ahead log, as the one
        // they came from does. A copy that is one file is not to need one.
        copy.pragma_update(None, "journal_mode", "DELETE")
            .map_err(say)?;
        whole(&copy, schema)?;
        copy.close().map_err(|(_, e)| say(e))
    })();
    let placed = made.and_then(|()| {
        crate::db::owner_only(&partial);
        std::fs::rename(&partial, to).map_err(|e| e.to_string())
    });
    if let Err(why) = placed {
        remove_database(&partial);
        let _ = std::fs::remove_file(&partial);
        return Err(why);
    }
    std::fs::metadata(to)
        .map(|m| m.len())
        .map_err(|e| e.to_string())
}

/// Removes what SQLite may leave beside a database file: its logs.
fn remove_database(path: &Path) {
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

/// Removes a database file of ours and what SQLite may have left beside it.
fn remove_whole(path: &Path) {
    let _ = std::fs::remove_file(path);
    remove_database(path);
}

/// What a start or a restore that was cut short left in `dir`: gone. A
/// copy or data set aside that was still being written is never the only
/// place its data is; a copy the record does not name is listed nowhere
/// and can be deleted by no one. Where the record cannot be read, no copy
/// is touched. Data set aside under its own name is never touched here.
fn tidy(dir: &Path) {
    let record = read_record_as_written(dir);
    let kept = match &record {
        Ok(Some(record)) => Some(record.copy.as_ref().map(|c| c.file.clone())),
        Ok(None) => Some(None),
        Err(()) => None,
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with(COPY_PREFIX) || name.starts_with(SET_ASIDE_PREFIX)) {
            continue;
        }
        let half_written =
            name.ends_with(PARTIAL_SUFFIX) || name.contains(&format!("{PARTIAL_SUFFIX}-"));
        let unnamed_copy = is_ours(&name, COPY_PREFIX)
            && kept
                .as_ref()
                .is_some_and(|kept| kept.as_deref() != Some(name.as_str()));
        if half_written || unnamed_copy {
            remove_whole(&entry.path());
        }
    }
}

/// Every copy in `dir` but `keep`, and whatever a copy that did not finish
/// left: gone. Data set aside is never touched here.
fn sweep(dir: &Path, keep: &str) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(COPY_PREFIX) && name != keep {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The size of the database on `conn`, as its pages.
fn database_bytes(conn: &Connection) -> u64 {
    let pragma = |name: &str| {
        conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            .max(0) as u64
    };
    pragma("page_count").saturating_mul(pragma("page_size"))
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

/// Whether `dir`'s disk has room for `bytes` more, with some to spare.
/// Where the system does not say how much is free, the copy is tried.
fn room_for(bytes: u64, dir: &Path) -> Result<(), String> {
    enough(bytes, free_bytes(dir))
}

fn enough(bytes: u64, free: Option<u64>) -> Result<(), String> {
    let needs = bytes.saturating_add(MARGIN);
    match free {
        Some(free) if free < needs => Err(format!(
            "there is not enough room on the disk: it needs {} and {} is free",
            megabytes(needs),
            megabytes(free)
        )),
        _ => Ok(()),
    }
}

/// The bytes free for this account on the disk `dir` is on.
#[cfg(unix)]
fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a NUL-terminated string that outlives the call, and
    // `stat` is room for exactly the structure the call fills in.
    let filled = unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } == 0;
    if !filled {
        return None;
    }
    // SAFETY: the call returned success, so it filled the structure in.
    let stat = unsafe { stat.assume_init() };
    // The two fields are of different widths from one system to the next.
    #[allow(clippy::unnecessary_cast)]
    let free = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
    Some(free)
}

/// The bytes free for this account on the disk `dir` is on.
#[cfg(windows)]
fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            free_to_caller: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the
    // call, `free` is room for the one number asked for, and the two
    // numbers not asked for are null, which the call allows.
    let told = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } != 0;
    told.then_some(free)
}

#[cfg(not(any(unix, windows)))]
fn free_bytes(_dir: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
pub(crate) mod tests;
