//! The licence and the trial, and what the application refuses without
//! either.
//!
//! **Where the state comes from.** Only two things decide it: the licence
//! file the person loaded (`licence.json` in the data folder), checked
//! against the publisher's Ed25519 public key by `corelens-licence`, and the
//! trial's markers ([`marker`]). The result is held in memory in
//! [`Licensing`] and nowhere else: no setting and no database row says
//! whether the copy is licensed, so editing the settings or the database
//! cannot unlock anything. The one database row involved is a trial marker,
//! which carries an integrity tag and can only make the trial shorter.
//!
//! **When it is checked.** At start, again in the background with the
//! keychain's marker once the window is up, every hour while running, and
//! when the computer wakes or its clock jumps ([`Licensing::due_at`]). A
//! licence file replaced by a changed one is read-only from the next check.
//!
//! **What it refuses.** With the trial over or the licence expired, the
//! application is read-only: [`Licensing::permit`] refuses, where each
//! action starts in Rust, a new collection run, crawl or backup run, every
//! AI action (a chat turn, an assistant's tool call that reaches a device or
//! proposes something, a diagnosis, an investigation or a live session), and
//! every change, save or rollback proposal and its approval. Each refusal
//! says why and how to load a licence. Opening projects, viewing, exporting,
//! the vault, settings and loading a licence are never refused, nor is the
//! engineer's own Plan rollback on a change already applied: it puts a device
//! back as it was, and nothing is hidden or deleted.
//!
//! **The App Store edition** has no licence file: Apple licenses that copy.
//! In that build the check is off, nothing is read or written, and
//! everything is permitted.
//!
//! **What an offline check cannot do.** Everything here runs on the
//! person's own computer. A modified binary can skip the check entirely,
//! and nothing done offline can stop that; the signature makes a licence
//! impossible to forge, and the markers make the trial deliberate work to
//! reset, but neither can protect a program from its own owner. No hash of
//! the application's files is checked either; in particular the Python
//! sidecar's packages are not covered, so the LGPL component among them
//! stays replaceable as its licence requires.

pub mod marker;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use corelens_licence::ed25519_dalek::VerifyingKey;
use corelens_licence::{Date, Licence};
use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::AppState;
use marker::{DbPlace, FilePlace, KeychainPlace, Place, Read, TrialClock};

type CmdResult<T> = Result<T, String>;

/// The trial's length.
pub const TRIAL_DAYS: i64 = 14;
/// How long before the expiry date a licence is said to be expiring.
pub const WARN_DAYS: i64 = 14;
const DAY: i64 = 86_400;
const TRIAL_SECS: i64 = TRIAL_DAYS * DAY;
/// How often the licence is checked again while the application runs.
pub const RECHECK_SECS: i64 = 3_600;
/// How far the wall clock may run apart from the monotonic one between two
/// looks before it counts as a wake from sleep or a clock that was changed.
const JUMP_SECS: i64 = 120;

/// The licence file in the data folder.
pub const LICENCE_FILE: &str = "licence.json";
/// The event the window hears the state on whenever a check changes it.
pub const EVENT: &str = "corelens://licence";

/// The time, as Unix seconds. Injectable so that tests can move it.
pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
}

/// This computer's clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    /// The App Store edition: no licence file is asked for.
    NotRequired,
    Trial,
    Licensed,
    /// Licensed, and the expiry date is within [`WARN_DAYS`].
    Expiring,
    /// The licence's expiry date has passed: read-only.
    Expired,
    /// No licence, and the trial has ended: read-only.
    TrialOver,
}

/// What the window is told, and what every gate reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub state: Standing,
    pub read_only: bool,
    /// Days of the trial or the licence left, counting today; 0 on the last
    /// day of a licence.
    pub days_left: Option<i64>,
    /// The last day of the trial.
    pub trial_ends: Option<String>,
    pub customer: Option<String>,
    pub licence_id: Option<String>,
    pub expiry: Option<String>,
    pub seats: Option<u32>,
    pub features: Vec<String>,
    /// Why a licence file in the data folder is not being used.
    pub problem: Option<String>,
    /// This computer's clock is more than a day behind a time already seen;
    /// the later time is used.
    pub clock_back: bool,
    pub edition: &'static str,
}

impl View {
    fn blank(state: Standing) -> View {
        View {
            state,
            read_only: matches!(state, Standing::Expired | Standing::TrialOver),
            days_left: None,
            trial_ends: None,
            customer: None,
            licence_id: None,
            expiry: None,
            seats: None,
            features: Vec::new(),
            problem: None,
            clock_back: false,
            edition: crate::edition::name(),
        }
    }

    fn with_licence(mut self, l: &Licence) -> View {
        self.customer = Some(l.customer.clone());
        self.licence_id = Some(l.id.clone());
        self.expiry = Some(l.expiry.to_string());
        self.seats = Some(l.seats);
        self.features = l.features.clone();
        self
    }
}

fn date_of(secs: i64) -> Date {
    Date::from_days_since_epoch(secs.div_euclid(DAY)).unwrap_or_else(|| Date::new(1970, 1, 1).expect("a real day"))
}

/// The state from a licence file's text (if there is one) and the trial's
/// clock. Nothing else is consulted.
pub fn evaluate(store_edition: bool, licence_text: Option<&str>, key: &VerifyingKey, trial: &TrialClock) -> View {
    if store_edition {
        return View::blank(Standing::NotRequired);
    }
    let today = date_of(trial.now);
    let mut problem = None;
    let mut expired = None;
    match licence_text.map(|text| corelens_licence::verify_signed(text, key)) {
        Some(Ok(l)) if !l.is_expired(today) => {
            let left = l.days_left(today);
            let state = if left <= WARN_DAYS { Standing::Expiring } else { Standing::Licensed };
            let mut v = View::blank(state).with_licence(&l);
            v.days_left = Some(left);
            v.clock_back = trial.rolled_back;
            return v;
        }
        Some(Ok(l)) => {
            problem = Some(corelens_licence::Refusal::Expired { days_ago: -l.days_left(today), licence: l.clone() }.to_string());
            expired = Some(l);
        }
        Some(Err(refusal)) => problem = Some(refusal.to_string()),
        None => {}
    }
    let ends = trial.first + TRIAL_SECS;
    let left = ends - trial.now;
    let mut v = if left > 0 {
        let mut v = View::blank(Standing::Trial);
        v.days_left = Some((left + DAY - 1) / DAY);
        v
    } else if let Some(l) = &expired {
        View::blank(Standing::Expired).with_licence(l)
    } else {
        View::blank(Standing::TrialOver)
    };
    // The trial's last day is the day before the moment it ends.
    v.trial_ends = Some(date_of(ends - 1).to_string());
    v.problem = problem;
    v.clock_back = trial.rolled_back;
    v
}

/// What a gate is asked to permit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Collection,
    Crawl,
    Backup,
    AiChat,
    AiTool,
    Diagnose,
    Investigation,
    LiveSession,
    Proposal,
    Change,
    /// A path checked live: a login to each device on it.
    LivePath,
}

impl Action {
    fn what(self) -> &'static str {
        match self {
            Action::Collection => "start a collection run",
            Action::Crawl => "start a crawl",
            Action::Backup => "start a backup run",
            Action::AiChat => "send a question to the assistant",
            Action::AiTool => "let an assistant reach a device or propose a change",
            Action::Diagnose => "run a diagnosis that contacts devices",
            Action::Investigation => "approve an investigation",
            Action::LiveSession => "start a live session",
            Action::Proposal => "propose a change",
            Action::Change => "apply a change",
            Action::LivePath => "check a path live on its devices",
        }
    }
}

/// The assistant's tools that reach a device or propose something; the
/// others only read what the project already holds.
pub const DEVICE_TOOLS: &[&str] = &["run_show_command", "run_diagnostic", "propose_config_change", "propose_save_config", "propose_investigation"];

/// The licence state, held in memory for as long as the application runs.
pub struct Licensing {
    store_edition: bool,
    dir: PathBuf,
    key: VerifyingKey,
    clock: Arc<dyn Clock>,
    keychain: Option<Arc<keyring::Entry>>,
    view: RwLock<View>,
    /// What the last check of this run found.
    last: Mutex<Option<Last>>,
}

/// The last check of this run: the wall and monotonic clocks when it was
/// made, the time it judged by (so a licence loaded later is judged by the
/// same clock), and the marker it kept.
struct Last {
    wall: i64,
    mono: Instant,
    judged: i64,
    install: String,
    marker: marker::Marker,
}

/// A place read before the database was locked, written after it is
/// released: the keychain can be slow, or ask the person to unlock it.
struct Deferred {
    name: &'static str,
    read: Read,
    written: std::cell::RefCell<Option<String>>,
}

impl Place for Deferred {
    fn name(&self) -> &'static str {
        self.name
    }
    fn read(&self) -> Read {
        self.read.clone()
    }
    fn write(&self, text: &str) -> Result<(), String> {
        *self.written.borrow_mut() = Some(text.to_string());
        Ok(())
    }
}

impl Licensing {
    /// Read-only until the first check: nothing is permitted on a state
    /// that has not been worked out.
    pub fn new(store_edition: bool, dir: PathBuf, key: VerifyingKey, clock: Arc<dyn Clock>, keychain: Option<Arc<keyring::Entry>>) -> Licensing {
        let first = if store_edition { View::blank(Standing::NotRequired) } else { View::blank(Standing::TrialOver) };
        Licensing { store_edition, dir, key, clock, keychain, view: RwLock::new(first), last: Mutex::new(None) }
    }

    /// This build's licensing, kept in `dir`, on this computer's clock.
    pub fn for_this_build(dir: PathBuf) -> Licensing {
        let keychain = if crate::edition::STORE { None } else { keyring::Entry::new(crate::keychain::SERVICE, marker::KEYCHAIN_ACCOUNT).ok().map(Arc::new) };
        Licensing::new(crate::edition::STORE, dir, corelens_licence::publisher_key(), Arc::new(SystemClock), keychain)
    }

    /// A state that permits everything, for tests of the actions themselves.
    #[cfg(test)]
    pub fn permitting() -> Licensing {
        let l = Licensing::new(false, std::env::temp_dir(), corelens_licence::publisher_key(), Arc::new(SystemClock), None);
        *l.view.write().unwrap_or_else(|p| p.into_inner()) = View::blank(Standing::Licensed);
        l
    }

    /// A state whose trial has ended: read-only, for tests of what stays
    /// open and what is refused.
    #[cfg(test)]
    pub fn trial_over() -> Licensing {
        let l = Licensing::new(false, std::env::temp_dir(), corelens_licence::publisher_key(), Arc::new(SystemClock), None);
        *l.view.write().unwrap_or_else(|p| p.into_inner()) = View::blank(Standing::TrialOver);
        l
    }

    pub fn view(&self) -> View {
        self.view.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn licence_path(&self) -> PathBuf {
        self.dir.join(LICENCE_FILE)
    }

    fn licence_text(&self) -> Option<String> {
        let bytes = std::fs::read(self.licence_path()).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Checks again, with the keychain's marker when `with_keychain`.
    pub fn check(&self, db: &Mutex<Connection>, with_keychain: bool) -> View {
        self.check_at(db, with_keychain, Instant::now())
    }

    /// [`Self::check`], with the monotonic clock's reading given.
    pub fn check_at(&self, db: &Mutex<Connection>, with_keychain: bool, mono: Instant) -> View {
        if self.store_edition {
            return self.view();
        }
        let keychain = self.keychain.as_deref().filter(|_| with_keychain);
        let deferred = keychain.map(|e| Deferred { name: "keychain", read: KeychainPlace(e).read(), written: Default::default() });
        let view = {
            let conn = db.lock().unwrap_or_else(|p| p.into_inner());
            self.check_conn(&conn, deferred.as_ref().map(|d| d as &dyn Place), mono)
        };
        if let (Some(entry), Some(d)) = (keychain, deferred) {
            if let Some(text) = d.written.into_inner() {
                if let Err(e) = KeychainPlace(entry).write(&text) {
                    crate::applog::warn("licence", &format!("the trial marker in the keychain could not be written: {e}"));
                }
            }
        }
        view
    }

    /// The check itself, on a connection already held; `extra` is a further
    /// marker place (the keychain's, read beforehand).
    pub fn check_conn(&self, conn: &Connection, extra: Option<&dyn Place>, mono: Instant) -> View {
        if self.store_edition {
            return self.view();
        }
        let wall = self.clock.now();
        let db_place = DbPlace(conn);
        let file_place = FilePlace(self.dir.join(marker::FILE));
        let mut places: Vec<&dyn Place> = vec![&db_place, &file_place];
        places.extend(extra);
        let held = self.last.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|l| marker::Held {
            install: l.install.clone(),
            marker: l.marker,
            elapsed: mono.saturating_duration_since(l.mono).as_secs() as i64,
        });
        let found = marker::reconcile(&places, wall, TRIAL_SECS, held.as_ref());
        let trial = found.clock;
        if trial.tampered {
            crate::applog::warn("licence", "a trial marker did not match its integrity tag and was not believed");
        }
        let text = self.licence_text();
        let view = evaluate(false, text.as_deref(), &self.key, &trial);
        *self.view.write().unwrap_or_else(|p| p.into_inner()) = view.clone();
        *self.last.lock().unwrap_or_else(|p| p.into_inner()) = Some(Last { wall, mono, judged: trial.now, install: found.install, marker: found.kept });
        view
    }

    /// Whether a check is due: an hour has passed on either clock since the
    /// last, or the wall clock has moved apart from the monotonic one (the
    /// computer slept, or its clock was changed).
    pub fn due_at(&self, mono: Instant) -> bool {
        let Some((wall, then)) = self.last.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|l| (l.wall, l.mono)) else { return true };
        let wall_elapsed = self.clock.now() - wall;
        let mono_elapsed = mono.saturating_duration_since(then).as_secs() as i64;
        wall_elapsed >= RECHECK_SECS || mono_elapsed >= RECHECK_SECS || (wall_elapsed - mono_elapsed).abs() > JUMP_SECS
    }

    /// Permits `action`, or says why not and how to put it right.
    pub fn permit(&self, action: Action) -> Result<(), String> {
        let v = self.view();
        if !v.read_only {
            return Ok(());
        }
        let why = match (&v.state, &v.customer, &v.expiry) {
            (Standing::Expired, Some(customer), Some(expiry)) => format!("the licence for {customer} expired on {expiry}"),
            _ => match &v.trial_ends {
                Some(day) => format!("its {TRIAL_DAYS}-day trial ended on {day}"),
                None => format!("its {TRIAL_DAYS}-day trial has ended"),
            },
        };
        Err(format!(
            "Corelens Desktop AI is read-only because {why}, so it cannot {}. Load a licence file in Settings → Licence to use it again. \
             Opening projects, viewing, exporting, the vault and settings still work, and nothing has been removed.",
            action.what(),
        ))
    }

    /// Loads a licence file's text: it must be genuine and not past its
    /// expiry. On success it is kept in the data folder, replacing any
    /// earlier one, and the state is checked again; a file refused leaves
    /// the one already kept where it is.
    pub fn install(&self, db: &Mutex<Connection>, text: &str) -> Result<View, String> {
        if self.store_edition {
            return Err("The App Store edition needs no licence file: Apple licenses this copy.".into());
        }
        let licence = corelens_licence::verify_signed(text, &self.key).map_err(|r| r.to_string())?;
        let judged = self.last.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map_or(0, |l| l.judged).max(self.clock.now());
        let today = date_of(judged);
        if licence.is_expired(today) {
            let days_ago = -licence.days_left(today);
            return Err(corelens_licence::Refusal::Expired { licence, days_ago }.to_string());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("The data folder could not be written: {e}"))?;
        let tmp = self.dir.join(format!("{LICENCE_FILE}.tmp"));
        std::fs::write(&tmp, text).map_err(|e| format!("The licence could not be kept in the data folder: {e}"))?;
        std::fs::rename(&tmp, self.licence_path()).map_err(|e| format!("The licence could not be kept in the data folder: {e}"))?;
        crate::applog::info("licence", &format!("licence {} loaded", licence.id));
        Ok(self.check(db, false))
    }
}

/// Permits `action` for the running application, or says why not.
pub fn permit(state: &AppState, action: Action) -> Result<(), String> {
    state.licence.permit(action)
}

fn recheck(app: &AppHandle, with_keychain: bool) {
    let state = app.state::<AppState>();
    let before = state.licence.view();
    let after = state.licence.check(&state.db, with_keychain);
    if after != before {
        if after.read_only != before.read_only {
            crate::applog::info("licence", if after.read_only { "the application is read-only" } else { "the application is no longer read-only" });
        }
        let _ = app.emit(EVENT, &after);
    }
}

/// Checks again with the keychain once the window is up, then every hour
/// and on waking, for as long as the application runs.
pub fn watch(app: AppHandle) {
    if crate::edition::STORE {
        return;
    }
    let spawned = std::thread::Builder::new().name("licence".into()).spawn(move || {
        recheck(&app, true);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
            if app.state::<AppState>().licence.due_at(Instant::now()) {
                recheck(&app, false);
            }
        }
    });
    if let Err(e) = spawned {
        crate::applog::warn("licence", &format!("the licence would not be checked again while running: {e}"));
    }
}

/// The licence state, for Settings → Licence and the notices.
#[tauri::command]
pub fn licence_status(state: State<'_, AppState>) -> View {
    state.licence.view()
}

/// Asks for a licence file with the system's file dialog and loads it.
/// `None` when the dialog was closed without one.
#[tauri::command(async)]
pub fn licence_load(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Option<View>> {
    use tauri_plugin_dialog::DialogExt;
    if crate::edition::STORE {
        return Err("The App Store edition needs no licence file: Apple licenses this copy.".into());
    }
    let Some(picked) = app.dialog().file().add_filter("Corelens licence", &["json", "lic", "txt"]).blocking_pick_file() else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    let meta = std::fs::metadata(&path).map_err(|e| format!("The file could not be read: {e}"))?;
    if meta.len() > 64 * 1024 {
        return Err("This is not a Corelens licence file: it is far larger than one.".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("The file could not be read: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| "This is not a Corelens licence file: it is not text.".to_string())?;
    let view = state.licence.install(&state.db, &text)?;
    let _ = app.emit(EVENT, &view);
    Ok(Some(view))
}
