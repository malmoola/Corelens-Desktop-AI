//! Going back to the version before this one, from inside the application.
//!
//! Nothing here runs unless asked: the page sends these commands when a
//! button under **Go back to the previous version** in Settings is pressed,
//! and never by itself.
//!
//! **Asking.** One GET from the publisher's update address
//! (`updates.ritajit.com`, the host the update check asks) of the file kept
//! there for the version running: `corelens-desktop-ai/before/<version>.json`
//! ([`address`]). It is the update file that was live when this version
//! took its place, so it names the release this one followed, with its
//! installers and their signatures, and it is never written over by a
//! later release. No such file (the address answers 404) means there is no
//! version to go back to; any other answer that is not the file is said as
//! what it is, not as "none". The file is believed only when the version
//! it names is older than the one running ([`older`]). The request names
//! the version running, in the file's name, and carries no credential; an answer
//! that sends it on to another host is not followed.
//!
//! **Going back** ([`go_back`]) takes the version the person was shown and
//! what to do with the data, and then, in order:
//!
//! 1. refuses while a collection, a crawl, a sweep, a backup, a diagnosis,
//!    a change or an assistant's answer is running, naming what is;
//! 2. asks the address again, refuses if it now names another version, and
//!    downloads that version's installer whole. The download is refused
//!    unless its signature verifies against the key compiled into this
//!    build and says it was made for that very version, so a file that
//!    paired the version's name with another installer is not installed.
//!    Until the download has ended nothing has been changed, and the
//!    person can call it off ([`go_back_cancel`]);
//! 3. ends the background work a licence's end would end, and makes every
//!    door the licence guards refuse from then on;
//! 4. leaves the data as it is, or, when asked, sets it aside whole and
//!    puts back the copy kept before this version first opened it
//!    ([`crate::kept`]);
//! 5. runs the installer, which on Windows closes the application and
//!    starts the earlier version, and on a Mac replaces the application,
//!    which then starts again.
//!
//! A step that fails undoes the ones before it: the data set aside is put
//! back, the doors open again, and the message says so. The checks and the
//! terminal sessions that step 3 ended are not started again by anything
//! here, and the message says that too. Once the Windows installer has
//! been started, this process has ended and can undo nothing: a going-back
//! is on record from before that moment, and where the installer then does
//! not finish, the next start of this version finds the record and puts
//! the data set aside back before anything opens it
//! ([`crate::kept::at_start`]).
//!
//! The window stays where it is until the installer has started: the
//! approval the system asks for can be refused, and what is said then has
//! to be seen.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri::{Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::commands::AppState;
use crate::kept;
use crate::updater::{never_left_waiting, DOWNLOAD_STALL, HOST, NETWORK_TIMEOUT};

type CmdResult<T> = Result<T, String>;

/// The folder asked in, under the update address's host: one file for
/// each release, named for it, holding the update file that was live when
/// that release took its place.
pub const BEFORE_FOLDER: &str = "corelens-desktop-ai/before";

/// The newest version that has no part of its own for what is kept on this
/// computer: it lists neither the kept copy nor data set aside, and
/// deletes neither.
pub const LAST_WITHOUT_THIS_PART: &str = "2.31.0";

/// The most of an answer that is read as the file: an update file is a
/// few kilobytes.
const FILE_LIMIT: usize = 1024 * 1024;

/// The oldest version that can run on the data as this version keeps it:
/// every schema step since that version only adds what it does not read.
/// An earlier version than this is offered only with the copy from before
/// put back, never on the data as it is.
pub const OLDEST_THAT_RUNS_ON_THIS_DATA: &str = "2.31.0";

/// The event the page hears a going-back's steps on.
const EVENT: &str = "corelens://go-back";

/// Said with a going-back that ended after its background work was
/// stopped: nothing starts that again by itself.
const STOPPED_FOR_IT: &str = "The checks that were running were stopped and the terminal sessions closed for it: start them again when you want them.";

/// Set while a going-back is under way: one at a time, and nothing kept
/// is deleted meanwhile.
static GOING: AtomicBool = AtomicBool::new(false);

/// A going-back that can still be called off: one that has changed
/// nothing yet. `None` at every other time.
static CALL_OFF: Mutex<Option<Arc<CallOff>>> = Mutex::new(None);

/// What a going-back waits on beside its download.
#[derive(Default)]
struct CallOff {
    asked: AtomicBool,
    told: tokio::sync::Notify,
}

/// What a going-back that was called off says.
const CALLED_OFF: &str = "Going back was called off. Nothing was changed.";

/// From here a going-back can be called off, until [`past_calling_off`].
fn may_be_called_off() -> Arc<CallOff> {
    let fresh = Arc::new(CallOff::default());
    *CALL_OFF.lock().unwrap_or_else(|p| p.into_inner()) = Some(fresh.clone());
    fresh
}

/// The going-back is about to change something: it can no longer be
/// called off. An error when it was called off before this moment, so a
/// calling-off that was accepted is always honoured.
fn past_calling_off() -> Result<(), String> {
    let was = CALL_OFF.lock().unwrap_or_else(|p| p.into_inner()).take();
    match was {
        Some(call) if call.asked.load(Ordering::SeqCst) => Err(CALLED_OFF.into()),
        _ => Ok(()),
    }
}

/// Calls off the going-back that is under way, when it has changed
/// nothing yet. Refused at every other time.
fn call_off() -> Result<(), String> {
    let slot = CALL_OFF.lock().unwrap_or_else(|p| p.into_inner());
    match slot.as_ref() {
        Some(call) => {
            call.asked.store(true, Ordering::SeqCst);
            call.told.notify_one();
            Ok(())
        }
        None if GOING.load(Ordering::SeqCst) => Err(
            "Going back is past its download and can no longer be called off: the background work is stopped or the data is being made ready."
                .into(),
        ),
        None => Err("Corelens is not going back to the previous version.".into()),
    }
}

/// What asking found.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviousCheck {
    /// The version running now.
    pub current: String,
    /// The version before it, when the address offers one.
    pub previous: Option<Previous>,
    /// What is kept of the data on this computer, read at the same moment:
    /// the choice the page offers is made of both.
    pub kept: Status,
}

/// The version that can be gone back to.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Previous {
    pub version: String,
    /// Its release notes, as the file carried them.
    pub notes: Option<String>,
    /// When it was published, as an ISO date and time.
    pub date: Option<String>,
    /// Why it cannot be given the data as it is now, when it cannot.
    pub keep_refused: Option<String>,
    /// Why it cannot be given the copy kept before this version, when a
    /// copy is kept and it cannot.
    pub restore_refused: Option<String>,
    /// Whether it has a part of its own that lists what is kept on this
    /// computer and deletes it. An earlier version than the first with
    /// that part leaves the files where they are, unseen.
    pub lists_what_is_kept: bool,
}

/// What is kept on this computer for going back, for Settings.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The version running now.
    pub current: String,
    #[serde(flatten)]
    pub kept: kept::Kept,
    /// Why the copy cannot be put back now, when it cannot.
    pub restore_refused: Option<String>,
}

/// A step of a going-back, for the page.
#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
struct Step {
    /// `download`, `stop`, `data` or `install`.
    phase: &'static str,
    downloaded: u64,
    total: Option<u64>,
}

/// What is done with the data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// It stays as it is, for the earlier version to open.
    Keep,
    /// It is set aside, and the copy from before this version is put back.
    Restore,
}

impl Choice {
    /// The page's word for it.
    pub fn named(word: &str) -> Result<Choice, String> {
        match word {
            "keep" => Ok(Choice::Keep),
            "restore" => Ok(Choice::Restore),
            other => Err(format!("The data is kept or restored, not {other:?}.")),
        }
    }
}

/// Where the version before `running` is asked: the update address's
/// host, over TLS, and the one file kept there for that version. `None`
/// for a version that is not a release's: no file is kept for it, and
/// nothing is asked.
pub fn address(host: &str, running: &str) -> Option<String> {
    let version = semver::Version::parse(running).ok()?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return None;
    }
    Some(format!("https://{host}/{BEFORE_FOLDER}/{version}.json"))
}

/// The version `file` names, when it is one to go back to from `running`:
/// an older one. `None` when it names this version or a newer one. An
/// error when it names none that can be read.
pub fn named_in(file: &serde_json::Value, running: &str) -> Result<Option<String>, String> {
    const UNREADABLE: &str =
        "The file at the update address names no version that can be read, so nothing is offered.";
    let offered = file["version"]
        .as_str()
        .and_then(|v| semver::Version::parse(v.trim_start_matches('v')).ok())
        .ok_or(UNREADABLE)?;
    let running = semver::Version::parse(running)
        .map_err(|e| format!("This version's own number could not be read: {e}."))?;
    Ok(older(&offered, &running).then(|| offered.to_string()))
}

/// Whether `target` has a part of its own for what is kept on this
/// computer.
pub fn lists_what_is_kept(target: &str) -> bool {
    let last_without = semver::Version::parse(LAST_WITHOUT_THIS_PART);
    match (
        semver::Version::parse(target.trim_start_matches('v')),
        last_without,
    ) {
        (Ok(target), Ok(last_without)) => target > last_without,
        _ => false,
    }
}

/// Whether `offered` is a version to go back to from `running`: an older
/// one. The same version and a newer one are not.
pub fn older(offered: &semver::Version, running: &semver::Version) -> bool {
    offered < running
}

/// Why `target` cannot be handed the data as this version keeps it, when
/// it cannot: it is older than the oldest version that runs on it.
pub fn keep_refused(target: &str) -> Option<String> {
    let oldest = semver::Version::parse(OLDEST_THAT_RUNS_ON_THIS_DATA).ok()?;
    match semver::Version::parse(target.trim_start_matches('v')) {
        Ok(v) if v >= oldest => None,
        _ => Some(format!(
            "Version {target} cannot open the data as this version keeps it, so the data cannot be left as it is."
        )),
    }
}

/// Why the kept copy cannot be put back now, when it cannot: there is
/// none, it is not from the last time this version first opened the data,
/// or the application is read-only. Putting a copy back replaces the
/// working data, which a read-only copy refuses like every other change;
/// going back with the data left as it is stays open to it.
pub fn restore_refused(state: &AppState, kept: &kept::Kept) -> Option<String> {
    match &kept.copy {
        None => Some(match &kept.missed {
            Some(missed) => format!(
                "No copy of the data was kept before this version first opened it: {}.",
                missed.why
            ),
            None => "There is no copy of the data from before this version first opened it.".into(),
        }),
        Some(copy) if !copy.restorable => Some(copy.why_not.clone().unwrap_or_else(|| {
            "The copy that is kept is not from the last time this version first opened the data."
                .into()
        })),
        Some(_) => crate::licence::permit(state, crate::licence::Action::RestoreData).err(),
    }
}

/// Why the kept copy cannot be handed to `target`, when it cannot: the
/// copy is the data as a newer version than `target` left it, and `target`
/// is older than the oldest version known to run on such data. A version
/// no older than the one that left the copy opens it as it would after
/// any update; one that runs on this version's data runs on an earlier
/// form of it too.
pub fn copy_refused_for(target: &str, left_by: Option<&str>) -> Option<String> {
    keep_refused(target)?;
    let parsed = |v: &str| semver::Version::parse(v.trim_start_matches('v')).ok();
    let left_by = left_by.and_then(|v| parsed(v).map(|p| (v, p)));
    match (parsed(target), left_by) {
        (Some(target), Some((_, left_by))) if target >= left_by => None,
        (_, Some((named, _))) => Some(format!(
            "The copy that is kept is your data as version {named} left it, and version {target} is older than that and cannot open it."
        )),
        (_, None) => Some(format!(
            "The copy that is kept does not say which version left it, and version {target} is too old to be known to open it."
        )),
    }
}

/// Why data set aside is waiting to be put back stops a going-back, when
/// it does: the two would each set the data aside for the other.
fn waiting_put_back(kept: &kept::Kept) -> Option<String> {
    kept.put_back.as_ref().map(|file| {
        format!(
            "The data in {file} is put back when Corelens next starts. Call that off, or start Corelens again first, then go back."
        )
    })
}

/// What is kept, as Settings shows it.
fn status_of(state: &AppState) -> Status {
    let current = env!("CARGO_PKG_VERSION");
    let kept = kept::status(&crate::db::data_dir(), current);
    Status {
        current: current.to_string(),
        restore_refused: restore_refused(state, &kept),
        kept,
    }
}

/// Jobs as a sentence names them, from what is running: each job by its
/// kind, a diagnosis, changes on their way to devices or controllers, and
/// answers an assistant is still writing. Empty when nothing is.
pub fn work_in_words(
    jobs: &[&str],
    diagnosing: bool,
    pushing: usize,
    on_controllers: usize,
    answering: usize,
) -> Vec<String> {
    // "A crawl" within a sentence: only the article loses its capital.
    let within = |name: &str| {
        let mut letters = name.chars();
        match letters.next() {
            Some(first) => first.to_lowercase().chain(letters).collect::<String>(),
            None => String::new(),
        }
    };
    let mut said: Vec<String> = jobs.iter().map(|j| within(j)).collect();
    if diagnosing {
        said.push("a diagnosis".into());
    }
    match pushing {
        0 => {}
        1 => said.push("a change being applied to a device".into()),
        n => said.push(format!("{n} changes being applied to devices")),
    }
    match on_controllers {
        0 => {}
        1 => said.push("a change being applied to a controller".into()),
        n => said.push(format!("{n} changes being applied to controllers")),
    }
    match answering {
        0 => {}
        1 => said.push("an answer the assistant is writing".into()),
        n => said.push(format!("{n} answers the assistant is writing")),
    }
    said
}

/// The refusal that names what is running, or `Ok` when nothing is.
pub fn refuse_while(work: &[String]) -> Result<(), String> {
    let named = match work {
        [] => return Ok(()),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    };
    Err(format!(
        "Corelens cannot go back to the previous version while work is running: {named}. Stop it or let it finish, then try again."
    ))
}

/// What is running in this application now that going back would cut off.
fn work_now(app: &AppHandle) -> Vec<String> {
    let state = app.state::<AppState>();
    let jobs: Vec<&str> = state.jobs.list().iter().map(|j| j.kind.name()).collect();
    work_in_words(
        &jobs,
        app.state::<crate::diagnose::DiagnoseHub>().is_running(),
        app.state::<crate::mcp::changes::ChangeHub>().pushing_now(),
        app.state::<crate::mcp::changes::api::ApiHub>().busy_now()
            + app.state::<crate::plan::PlanHub>().busy_now(),
        app.state::<crate::ai::AiState>().answering().len(),
    )
}

/// Steps 4 and 5, once the installer is in hand and every write is
/// stopped: the data made ready as chosen, then `install`. `install`
/// comes back only when it did not take over (an error), or where the
/// application is restarted by the caller afterwards (`Ok`).
///
/// Before `install` is called the going-back is put on record beside the
/// kept copy, with what the data's files hold at that moment: the process
/// ends when the installer starts, and the next start reads the record to
/// learn whether the earlier version ever had the data.
///
/// When `install` fails, what was done to the data is undone: the data
/// set aside is put back and its file removed, the vault is as it was, the
/// record is gone and writes are let through again. The error then says
/// so. Only when the data cannot be put back do the writes stay stopped
/// and the vault's key out of memory, whichever step it was that failed;
/// the error names the file the data is whole in, and the record stays, so
/// the next start puts it back.
pub fn hand_over(
    state: &AppState,
    data_dir: &Path,
    running: &str,
    target: &str,
    choice: Choice,
    now_ms: i64,
    install: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    fn poisoned<T>(_: T) -> String {
        "the application's state was poisoned".to_string()
    }
    const AT_NEXT_START: &str = "Close Corelens and start it again: it is put back then, before anything opens your data. Until then nothing is saved.";
    match choice {
        Choice::Keep => {
            // The data says the earlier version has it, so the next newer
            // version to open it keeps a copy first.
            let ready = {
                let conn = state.db.lock().map_err(poisoned)?;
                kept::handed_to(&conn, target)
                    .map_err(|e| e.to_string())
                    .and_then(|()| {
                        kept::settle(&conn);
                        kept::going_handed(data_dir, &conn, running, target, None, now_ms)
                    })
            };
            let failed = match ready {
                Ok(()) => match install() {
                    Ok(()) => return Ok(()),
                    Err(why) => format!(
                        "{why} Corelens is still version {running}, and your data is as it was."
                    ),
                },
                Err(e) => format!(
                    "The data could not be made ready for version {target}: {e}. Nothing was changed."
                ),
            };
            if let Ok(conn) = state.db.lock() {
                if let Err(e) = kept::handed_to(&conn, running) {
                    crate::applog::warn(
                        "goback",
                        &format!("the version that has the data could not be written back: {e}"),
                    );
                }
            }
            kept::going_ended(data_dir);
            state.licence.resume_writes();
            Err(failed)
        }
        Choice::Restore => {
            // The copy is not handed to a version that cannot open it.
            let left_by = kept::status(data_dir, running)
                .copy
                .and_then(|c| c.copy.left_by);
            if let Some(why) = copy_refused_for(target, left_by.as_deref()) {
                state.licence.resume_writes();
                return Err(format!("{why} Nothing was changed."));
            }
            // What the keychain keeps of the ledger's checkpoints is of the
            // data about to be set aside, because the person chose to. Said
            // before the database is held, and before the installer, which
            // may end this process.
            state.ledger_keys.other_data();
            // The vault before the database, as everywhere. The key in
            // memory is the current data's: it is taken out for as long as
            // the earlier data is in place, and given back if that ends.
            let key = state.vault_key.lock().map_err(poisoned)?.take();
            let give_back = |key| {
                if let Ok(mut held) = state.vault_key.lock() {
                    if held.is_none() {
                        *held = key;
                    }
                }
            };
            // Held from here to the end: nothing reads or writes the
            // earlier data under this version, and if the installer does
            // not take over, the data set aside goes back before anything
            // else sees the database.
            let mut conn = match state.db.lock() {
                Ok(conn) => conn,
                Err(e) => {
                    give_back(key);
                    state.licence.resume_writes();
                    return Err(poisoned(e));
                }
            };
            let restored = match kept::restore(&mut conn, data_dir, running, target, now_ms) {
                Ok(restored) => restored,
                Err(kept::RestoreError::Unchanged(why)) => {
                    drop(conn);
                    give_back(key);
                    state.licence.resume_writes();
                    return Err(why);
                }
                // The earlier data may be in place. Writes stay stopped
                // and the key stays out: this version is not to work on
                // data it could not take away again.
                Err(kept::RestoreError::NotPutBack { why, .. }) => {
                    return Err(format!("{why} {AT_NEXT_START}"));
                }
            };
            // The record first, then the installer: a failure to write it
            // is a failure to go back.
            let handed = kept::going_handed(
                data_dir,
                &conn,
                running,
                target,
                Some(&restored.set_aside),
                now_ms,
            )
            .and_then(|()| install());
            let Err(why) = handed else {
                return Ok(());
            };
            match kept::put_back(&mut conn, &restored.set_aside) {
                Ok(()) => {
                    kept::going_ended(data_dir);
                    drop(conn);
                    give_back(key);
                    state.licence.resume_writes();
                    Err(format!(
                        "{why} Corelens is still version {running}. Your data was put back as it was before you asked: nothing of it was lost, and the copy from before this version is still kept."
                    ))
                }
                // Writes stay stopped: this version is not to work on the
                // earlier data it could not take away again.
                Err(worse) => {
                    kept::going_unfinished(data_dir);
                    Err(format!(
                        "{why} The data as it was could not be put back either ({worse}). It is whole in the file {}. {AT_NEXT_START}",
                        restored.set_aside.display()
                    ))
                }
            }
        }
    }
}

/// Ends the mark that a going-back is under way, however it ends.
struct Under;

impl Under {
    fn way() -> Result<Under, String> {
        if GOING.swap(true, Ordering::SeqCst) {
            return Err("Corelens is already going back to the previous version.".into());
        }
        Ok(Under)
    }
}

impl Drop for Under {
    fn drop(&mut self) {
        // Nothing is left to call off, however this ended.
        CALL_OFF.lock().unwrap_or_else(|p| p.into_inner()).take();
        GOING.store(false, Ordering::SeqCst);
    }
}

/// Refused while a going-back is under way: nothing kept is deleted or
/// put back under it.
fn not_while_going() -> Result<(), String> {
    if GOING.load(Ordering::SeqCst) {
        return Err(
            "Corelens is going back to the previous version: nothing that is kept is deleted or put back until that has ended."
                .into(),
        );
    }
    Ok(())
}

/// Which step a failure came from, for [`said`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Asking,
    Downloading,
    Installing,
}

/// The plugin's errors, in words a person at the button can act on.
fn said(e: tauri_plugin_updater::Error, at: At) -> String {
    use tauri_plugin_updater::Error as E;
    const FROM: &str = "The installers are fetched from GitHub: github.com, which hands the download on to a host under githubusercontent.com.";
    match (e, at) {
        (E::TargetNotFound(target), _) => {
            format!("The previous version has no build for this platform ({target}).")
        }
        (E::TargetsNotFound(targets), _) => format!(
            "The previous version has no build for this platform ({}).",
            targets.join(", ")
        ),
        (E::SignedVersionMismatch { signed, announced }, _) => format!(
            "The installer offered as version {announced} was signed as version {signed}, so it was not installed."
        ),
        (E::MissingSignedVersion, _) => {
            "The installer's signature does not say which version it is, so it was not installed.".into()
        }
        (E::Minisign(_) | E::SignatureUtf8(_) | E::Base64(_), _) => {
            "The installer's signature does not match Corelens's key, so it was not installed.".into()
        }
        (E::Reqwest(err), At::Downloading) if err.is_timeout() => format!(
            "The previous version's download was called off: the connection went quiet and nothing more arrived. Check the connection and try again. {FROM}"
        ),
        (E::Reqwest(err), At::Downloading) => format!(
            "The previous version could not be downloaded: {}. {FROM} If this network does not let both through, ask the publisher for the installer.",
            crate::updater::why_not(&err)
        ),
        (E::Network(why), _) if why.starts_with("Download request failed") => format!(
            "The previous version could not be downloaded ({}). The installer is a public file on GitHub: github.com, which hands the download on to a host under githubusercontent.com. If this network filters what leaves it, that answer may be its own; try again later, or ask the publisher for the installer.",
            why.trim_start_matches("Download request failed with status: ")
        ),
        (E::AuthenticationFailed, _) => {
            "The installer was not allowed to run; it needs an administrator's approval.".into()
        }
        (E::Io(err), At::Installing) => {
            format!("The previous version's installer could not be run: {err}.")
        }
        (E::Serialization(_) | E::Semver(_) | E::UrlParse(_), At::Asking) => {
            "The file at the update address is not an update file that can be read, so nothing is offered.".into()
        }
        (other, _) => crate::updater::explain(other),
    }
}

/// The client that asks the update address, made of `client`: the waits
/// an update check has, a limit on the whole request, and an answer that
/// sends the request on followed only to the same host. `tls_only` is
/// false in tests alone, which ask a server on this machine.
fn asking(client: reqwest::ClientBuilder, tls_only: bool) -> Result<reqwest::Client, String> {
    let same_host = reqwest::redirect::Policy::custom(|attempt| {
        let from = attempt.previous().first().map(|u| {
            (
                u.scheme().to_string(),
                u.host_str().map(str::to_string),
                u.port_or_known_default(),
            )
        });
        let to = (
            attempt.url().scheme().to_string(),
            attempt.url().host_str().map(str::to_string),
            attempt.url().port_or_known_default(),
        );
        if attempt.previous().len() > 3 || from != Some(to) {
            attempt.error("sent on to another address")
        } else {
            attempt.follow()
        }
    });
    never_left_waiting(client, NETWORK_TIMEOUT, DOWNLOAD_STALL)
        .timeout(NETWORK_TIMEOUT)
        .user_agent("corelens-desktop-ai")
        .redirect(same_host)
        .https_only(tls_only)
        .build()
        .map_err(|e| format!("The request could not be made: {e}"))
}

/// Reads the file at `asked` as JSON, with one request that carries no
/// credential. `None` when the address answers that there is no such file (404):
/// no version is kept there to go back to. Every other answer that is not
/// the file is an error that says what was answered, so a proxy's refusal
/// or a server's failure is never read as "there is none".
async fn read_file(
    client: &reqwest::Client,
    asked: reqwest::Url,
) -> CmdResult<Option<serde_json::Value>> {
    let host = asked.host_str().unwrap_or(HOST).to_string();
    let unreachable = |e: reqwest::Error| {
        if e.is_redirect() {
            format!("{host} sent the request on to another address, which is not followed. Nothing was read.")
        } else {
            crate::updater::not_reached(&host, &e)
        }
    };
    let mut answer = client
        .get(asked)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(unreachable)?;
    let status = answer.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if status != reqwest::StatusCode::OK {
        return Err(format!(
            "{host} answered {status} and not the file that names the previous version, so it is not known whether there is one. If this network filters what leaves it, that answer may be its own."
        ));
    }
    let mut text = Vec::new();
    while let Some(piece) = answer.chunk().await.map_err(unreachable)? {
        if text.len() + piece.len() > FILE_LIMIT {
            return Err(format!(
                "{host} answered with more than an update file holds, so it was not read."
            ));
        }
        text.extend_from_slice(&piece);
    }
    serde_json::from_slice(&text).map(Some).map_err(|_| {
        format!("{host} answered with something that is not an update file, so nothing is offered.")
    })
}

/// Asks the address for the version before this one. `None` when it
/// offers none: no file is kept there for this version, or the file names
/// this version or a newer one. Sends exactly one request, with no credential.
async fn ask(app: &AppHandle) -> CmdResult<Option<Update>> {
    let running = env!("CARGO_PKG_VERSION");
    // A build that is no release's has no file kept for it.
    let Some(asked) = address(HOST, running) else {
        return Ok(None);
    };
    const NOT_AN_ADDRESS: &str = "The address of the previous version is not one.";
    // The plugin is given the same one address and asks nothing itself: it
    // reads the file this side fetched, and applies the comparator, the
    // platform's choice and the signature's rule to it. Nothing is hidden
    // before the installer has started: the approval can be refused.
    let updater = app
        .updater_builder()
        .endpoints(vec![asked.parse().map_err(|_| NOT_AN_ADDRESS)?])
        .map_err(|e| said(e, At::Asking))?
        .version_comparator(|running, offered| older(&offered.version, &running))
        .on_before_exit(|| {})
        .configure_client(|client| never_left_waiting(client, NETWORK_TIMEOUT, DOWNLOAD_STALL))
        .build()
        .map_err(|e| said(e, At::Asking))?;
    let asked = reqwest::Url::parse(&asked).map_err(|_| NOT_AN_ADDRESS)?;
    let Some(file) = read_file(&asking(reqwest::Client::builder(), true)?, asked).await? else {
        return Ok(None);
    };
    let Some(named) = named_in(&file, running)? else {
        return Ok(None);
    };
    // Read as a file that is not vouched for by itself: the installer's
    // signature must then name this very version, or it is not installed.
    let found = updater
        .restore_update(file)
        .map_err(|e| said(e, At::Asking))?;
    match found {
        Some(update) if update.version == named => Ok(Some(update)),
        _ => Err("The file at the update address could not be read the same way twice, so nothing is offered.".into()),
    }
}

/// Asks the update address which version came before this one.
#[tauri::command(async)]
pub async fn previous_version_check(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<PreviousCheck> {
    crate::policy::permit_going_back()?;
    let kept = status_of(&state);
    let previous = ask(&app).await?.map(|u| Previous {
        keep_refused: keep_refused(&u.version),
        restore_refused: kept
            .kept
            .copy
            .as_ref()
            .and_then(|copy| copy_refused_for(&u.version, copy.copy.left_by.as_deref())),
        lists_what_is_kept: lists_what_is_kept(&u.version),
        notes: u.body.clone().filter(|b| !b.trim().is_empty()),
        // As the file wrote it (RFC 3339), rather than re-spelt.
        date: u.raw_json["pub_date"].as_str().map(str::to_string),
        version: u.version,
    });
    Ok(PreviousCheck {
        current: env!("CARGO_PKG_VERSION").to_string(),
        previous,
        kept,
    })
}

/// Goes back to `version`, the one the person was shown, with the data
/// kept as it is (`data` is `keep`) or the copy from before this version
/// put back (`restore`). See the module's own text for the steps.
#[tauri::command(async)]
pub async fn go_back(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
    data: String,
) -> CmdResult<()> {
    crate::policy::permit_going_back()?;
    let choice = Choice::named(&data)?;
    let running = env!("CARGO_PKG_VERSION");
    let data_dir = crate::db::data_dir();
    let kept_now = kept::status(&data_dir, running);
    if let Some(why) = waiting_put_back(&kept_now) {
        return Err(why);
    }
    match choice {
        Choice::Keep => {
            if let Some(why) = keep_refused(&version) {
                return Err(why);
            }
        }
        Choice::Restore => {
            // Putting a copy back replaces the working data: refused while
            // read-only, like every other change.
            crate::licence::permit(&state, crate::licence::Action::RestoreData)?;
            if let Some(why) = restore_refused(&state, &kept_now) {
                return Err(why);
            }
            let left_by = kept_now
                .copy
                .as_ref()
                .and_then(|c| c.copy.left_by.as_deref());
            if let Some(why) = copy_refused_for(&version, left_by) {
                return Err(why);
            }
        }
    }
    let _under = Under::way()?;
    refuse_while(&work_now(&app))?;
    // Until the download has ended nothing is changed, and it can be
    // called off.
    let call = may_be_called_off();

    // Asked again now: what is installed is what the address names at this
    // moment, and only if that is what the person was shown.
    let fetched = async {
        let update = ask(&app).await?.ok_or(
            "The update address offers no earlier version to go back to now. Nothing was changed.",
        )?;
        if update.version != version {
            return Err(format!(
                "The update address now names version {} as the previous one, not version {version} which you were shown. Nothing was changed: ask again.",
                update.version
            ));
        }
        let window = app.clone();
        let mut downloaded = 0u64;
        let installer = update
            .download(
                move |chunk, total| {
                    downloaded += chunk as u64;
                    let _ = window.emit(
                        EVENT,
                        Step {
                            phase: "download",
                            downloaded,
                            total,
                        },
                    );
                },
                || {},
            )
            .await
            .map_err(|e| said(e, At::Downloading))?;
        Ok((update, installer))
    };
    let fetched = tokio::select! {
        fetched = fetched => fetched,
        () = call.told.notified() => Err(CALLED_OFF.to_string()),
    };
    // Whatever ended it, it can no longer be called off; one that was
    // called off as the download ended is called off.
    let called_off = past_calling_off();
    let (update, installer) = fetched?;
    called_off?;
    // Nothing can be saved from the next step on: what is not saved yet is
    // saved now, or the person says to go without.
    if !crate::leaving::may_leave(&app, crate::leaving::Why::GoBack).await {
        return Err(
            "The project's changes could not be saved and Corelens was kept open. Nothing was changed."
                .into(),
        );
    }

    let step = |phase| {
        let _ = app.emit(
            EVENT,
            Step {
                phase,
                downloaded: installer.len() as u64,
                total: Some(installer.len() as u64),
            },
        );
    };
    step("stop");
    if !state
        .licence
        .stop_writes(&format!("going back to version {version}"))
    {
        return Err("Corelens is already going back to the previous version.".into());
    }
    // Nothing can start from here on; what started while the installer
    // arrived is found now.
    if let Err(why) = refuse_while(&work_now(&app)) {
        state.licence.resume_writes();
        return Err(why);
    }
    crate::licence::wind_down_now(&app).await;
    step(match choice {
        Choice::Keep => "install",
        Choice::Restore => "data",
    });
    crate::applog::info(
        "goback",
        &format!(
            "going back from {running} to {version}, the data {}",
            match choice {
                Choice::Keep => "kept as it is",
                Choice::Restore => "put back from the copy kept before this version",
            }
        ),
    );
    let handed = {
        let app = app.clone();
        let target = version.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let state = app.state::<AppState>();
            let installing = app.clone();
            hand_over(
                &state,
                &data_dir,
                running,
                &target,
                choice,
                crate::db::now_ms(),
                move || {
                    let _ = installing.emit(
                        EVENT,
                        Step {
                            phase: "install",
                            downloaded: installer.len() as u64,
                            total: Some(installer.len() as u64),
                        },
                    );
                    // Windows does not come back from this when the
                    // installer starts: it took over and the process ended.
                    update
                        .install(&installer)
                        .map_err(|e| said(e, At::Installing))
                },
            )
        })
        .await
    };
    match handed {
        Ok(Ok(())) => {
            // A Mac has the earlier application in place and needs its
            // process.
            app.restart();
        }
        Ok(Err(why)) => {
            crate::applog::warn("goback", &format!("going back did not happen: {why}"));
            in_sight(&app);
            Err(format!("{why} {STOPPED_FOR_IT}"))
        }
        Err(e) => {
            in_sight(&app);
            match choice {
                Choice::Keep => {
                    state.licence.resume_writes();
                    Err(format!("Going back was cut short: {e}."))
                }
                // The copy may be in the data's place. Nothing is saved
                // over it: the next start puts the data set aside back.
                Choice::Restore => Err(format!(
                    "Going back was cut short: {e}. Close Corelens and start it again: your data as it was is put back then, before anything opens it. Until then nothing is saved."
                )),
            }
        }
    }
}

/// The window in front of the person again: what is said of a going-back
/// that did not happen is said where it is seen.
fn in_sight(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Calls off a going-back that has changed nothing yet: while it asks the
/// address and downloads. Refused once the background work is stopped.
#[tauri::command(async)]
pub fn go_back_cancel() -> CmdResult<()> {
    call_off()
}

/// What is kept on this computer for going back: the copy of the data
/// from before a version first opened it, any data set aside, and what
/// the last start had to say. Reads this computer's files; nothing is
/// asked of anyone.
#[tauri::command(async)]
pub fn kept_data(state: State<'_, AppState>) -> CmdResult<Status> {
    Ok(status_of(&state))
}

/// Puts on record in the ledger that a kept file was deleted: which, how
/// large it was, and where the application's chain stood in it. The file
/// is the only place the ledger's records made in that data were.
fn note_deleted(state: &AppState, what: &str, described: Option<serde_json::Value>) {
    let mut body = described.unwrap_or_else(|| serde_json::json!({}));
    body["what"] = serde_json::json!(what);
    body["folder"] = serde_json::json!(format!("{}, in the data folder", kept::FOLDER));
    body["osAccount"] = serde_json::json!(crate::mcp::ledger::os_account());
    crate::mcp::ledger::note_logged(
        state,
        &crate::mcp::redact::Secrets::default(),
        None,
        kept::DELETED_KIND,
        crate::mcp::ledger::ENGINEER,
        body,
    );
}

/// Deletes the kept copy, and says what is kept then.
#[tauri::command(async)]
pub fn kept_copy_delete(state: State<'_, AppState>) -> CmdResult<Status> {
    not_while_going()?;
    let data_dir = crate::db::data_dir();
    let described = kept::copy_file(&data_dir).and_then(|file| kept::described(&data_dir, &file));
    kept::delete_copy(&data_dir)?;
    if described.is_some() {
        note_deleted(
            &state,
            "The copy of the data kept before a version first opened it was deleted.",
            described,
        );
    }
    crate::applog::info(
        "goback",
        "the copy of the data kept before an update was deleted",
    );
    Ok(status_of(&state))
}

/// Deletes one file of data set aside, and says what is kept then.
#[tauri::command(async)]
pub fn set_aside_delete(state: State<'_, AppState>, file: String) -> CmdResult<Status> {
    not_while_going()?;
    let data_dir = crate::db::data_dir();
    let described = kept::described(&data_dir, &file);
    kept::delete_set_aside(&data_dir, &file)?;
    note_deleted(
        &state,
        "A file of data set aside when a copy was put back was deleted. The ledger's records made in that data were in it.",
        described,
    );
    crate::applog::info("goback", "data set aside by a restore was deleted");
    Ok(status_of(&state))
}

/// Asks for the data set aside in `file` to be made the data again when
/// Corelens next starts: the data as it is then is set aside first, whole.
/// Replaces the working data, so refused while read-only like every other
/// change.
#[tauri::command(async)]
pub fn set_aside_put_back(state: State<'_, AppState>, file: String) -> CmdResult<Status> {
    crate::licence::permit(&state, crate::licence::Action::RestoreData)?;
    not_while_going()?;
    kept::ask_put_back(&crate::db::data_dir(), &file)?;
    crate::applog::info(
        "goback",
        "data set aside was asked to be put back at the next start",
    );
    Ok(status_of(&state))
}

/// Calls off what [`set_aside_put_back`] asked for.
#[tauri::command(async)]
pub fn set_aside_put_back_cancel(state: State<'_, AppState>) -> CmdResult<Status> {
    not_while_going()?;
    kept::call_off_put_back(&crate::db::data_dir())?;
    Ok(status_of(&state))
}

/// What the last start had to say has been read.
#[tauri::command(async)]
pub fn kept_note_read(state: State<'_, AppState>) -> CmdResult<Status> {
    kept::note_read(&crate::db::data_dir())?;
    Ok(status_of(&state))
}

#[cfg(test)]
mod tests;
