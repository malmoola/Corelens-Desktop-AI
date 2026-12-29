//! The licence and the trial, and what the application refuses without
//! either.
//!
//! **Where the state comes from.** Only three things decide it: the licence
//! file the person loaded (`licence.json` in the data folder), checked
//! against the publisher's Ed25519 public key by `corelens-licence`, this
//! computer's request code ([`machine`]), which the licence must name, and
//! the trial's markers ([`marker`]). The result is held in memory in
//! [`Licensing`] and nowhere else: no setting and no database row says
//! whether the copy is licensed, so editing the settings or the database
//! cannot unlock anything. The one database row involved is a trial marker,
//! which carries an integrity tag and can only make the trial shorter.
//!
//! **When it is checked.** At start, again in the background with the
//! keychain's marker once the window is up, every hour while running, and
//! when the computer wakes or its clock jumps ([`Licensing::due_at`]). Each
//! check reads the licence file and this computer's identifier again, so a
//! licence file replaced by a changed one, or a data folder copied to
//! another computer, is read-only from the next check.
//!
//! **One computer per licence.** A licence is issued for the request code
//! of one computer: a one-way hash of the identifier the operating system
//! keeps for its installation. On any other computer it is refused, with
//! that reason. Where the identifier cannot be read there is no request code
//! and no licence can be checked; the trial is not affected.
//!
//! **What it refuses.** With the trial over or the licence expired, the
//! application is read-only: [`Licensing::permit`] refuses, where each
//! action starts in Rust, a new collection run, crawl or backup run, every
//! AI action (a chat turn, an assistant's tool call that reaches a device or
//! proposes something, a diagnosis, an investigation or a live session), and
//! every change, save or rollback proposal and its approval. It refuses the
//! rest of the work as well: saving a project or anything kept with one,
//! checks, sweeps, terminals and every other login to a device, and every
//! export. When a copy becomes read-only while it runs, checks, sweeps and
//! terminal sessions under way are ended ([`wind_down`]), and the work not
//! yet saved can still be saved for [`SAVE_GRACE_SECS`]. Each refusal says
//! why and how to load a licence. Opening and viewing projects, unlocking
//! the vault, settings, the diagnostic bundle and problem report, and loading
//! a licence are never refused, nor is the engineer's own Plan rollback on a
//! change already applied: it puts a device back as it was. Nothing is hidden
//! or deleted.
//!
//! **What an offline check cannot do.** Everything here runs on the
//! person's own computer. A modified binary can skip the check entirely,
//! and nothing done offline can stop that; the signature makes a licence
//! impossible to forge, and the markers make the trial deliberate work to
//! reset, but neither can protect a program from its own owner. No hash of
//! the application's files is checked either; in particular the Visio
//! converter's files (the `visio` folder) are not covered, so the LGPL
//! component among them stays replaceable as its licence requires.
//!
//! **What ties a licence to a computer, and what it cannot stop.** The
//! request code hashes what the system calls this computer
//! (`corelens-machine`). On Windows that is `MachineGuid` with the
//! firmware's system UUID, so a registry edit or a disk image restored on
//! other hardware does not carry a licence across. On a Mac it is the
//! hardware UUID: a reinstall keeps the code, and a Mac sold after it was
//! erased keeps its code for whoever has the licence file. On Linux it is
//! `machine-id` alone, since the firmware's UUID is readable only by root:
//! root can write another computer's `machine-id` into `/etc/machine-id`,
//! and a disk image or a virtual machine cloned without resetting it keeps
//! it, and no offline check can tell such a copy from the original.

pub mod machine;
pub mod marker;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use corelens_licence::ed25519_dalek::VerifyingKey;
use corelens_licence::{Date, Licence, MachineCode, Refusal};
use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::AppState;
use machine::MachineSource;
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
/// How many times running, a minute apart, the licence in use may be
/// unreadable before it counts as gone.
const UNREAD_CHECKS: u32 = 5;
/// How long after a running copy becomes read-only the work already drawn
/// can still be saved.
pub const SAVE_GRACE_SECS: u64 = 120;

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
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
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
    /// That reason as a short name the window words for itself:
    /// `otherComputer`, `unbound`, `signature`, `expired`, `noMachine`,
    /// `malformed`, `newer` or `invalid`.
    pub problem_kind: Option<&'static str>,
    /// The expiry date of a licence refused as expired.
    pub problem_expiry: Option<String>,
    /// This computer's request code, which a licence for it is issued for.
    pub request_code: Option<String>,
    /// Why this computer has no request code.
    pub machine_problem: Option<String>,
    /// This computer's clock is more than a day behind a time already seen;
    /// the later time is used.
    pub clock_back: bool,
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
            problem_kind: None,
            problem_expiry: None,
            request_code: None,
            machine_problem: None,
            clock_back: false,
        }
    }

    fn with_machine(&mut self, machine: &Result<MachineCode, String>) {
        match machine {
            Ok(code) => self.request_code = Some(code.to_string()),
            Err(why) => self.machine_problem = Some(why.clone()),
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
    Date::from_days_since_epoch(secs.div_euclid(DAY))
        .unwrap_or_else(|| Date::new(1970, 1, 1).expect("a real day"))
}

/// Why a licence was not loaded: a short name for the reason (as
/// [`View::problem_kind`], or `file` when the file itself could not be
/// read), the sentence, and the expiry date of one refused as expired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadError {
    pub kind: &'static str,
    pub message: String,
    pub expiry: Option<String>,
}

impl LoadError {
    fn of(refusal: &Refusal) -> LoadError {
        let expiry = match refusal {
            Refusal::Expired { licence, .. } => Some(licence.expiry.to_string()),
            _ => None,
        };
        LoadError {
            kind: refusal.kind(),
            message: refusal.to_string(),
            expiry,
        }
    }
    /// A file that is no licence, told before it is read as one.
    fn no_licence(why: &str) -> LoadError {
        LoadError::of(&Refusal::Malformed(why.into()))
    }
    fn file(message: impl Into<String>) -> LoadError {
        LoadError {
            kind: "file",
            message: message.into(),
            expiry: None,
        }
    }
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Checks a licence file's text for this computer: genuine, of the current
/// format, and issued for `machine`. Where this computer has no request
/// code, a genuine licence cannot be checked against it.
fn verify_here(
    text: &str,
    key: &VerifyingKey,
    machine: &Result<MachineCode, String>,
) -> Result<Licence, LoadError> {
    match machine {
        Ok(code) => corelens_licence::verify_for(text, key, code).map_err(|r| LoadError::of(&r)),
        Err(why) => {
            corelens_licence::verify_signed(text, key).map_err(|r| LoadError::of(&r))?;
            Err(LoadError {
                kind: "noMachine",
                message: why.clone(),
                expiry: None,
            })
        }
    }
}

/// The state from a licence file's text (if there is one), this computer's
/// request code and the trial's clock. Nothing else is consulted.
pub fn evaluate(
    licence_text: Option<&str>,
    key: &VerifyingKey,
    machine: &Result<MachineCode, String>,
    trial: &TrialClock,
) -> View {
    let today = date_of(trial.now);
    let mut problem: Option<LoadError> = None;
    let mut expired = None;
    match licence_text.map(|text| verify_here(text, key, machine)) {
        Some(Ok(l)) if !l.is_expired(today) => {
            let left = l.days_left(today);
            let state = if left <= WARN_DAYS {
                Standing::Expiring
            } else {
                Standing::Licensed
            };
            let mut v = View::blank(state).with_licence(&l);
            v.days_left = Some(left);
            v.clock_back = trial.rolled_back;
            v.with_machine(machine);
            return v;
        }
        Some(Ok(l)) => {
            problem = Some(LoadError::of(&Refusal::Expired {
                days_ago: -l.days_left(today),
                licence: l.clone(),
            }));
            expired = Some(l);
        }
        Some(Err(refusal)) => problem = Some(refusal),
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
    if let Some(p) = problem {
        v.problem = Some(p.message);
        v.problem_kind = Some(p.kind);
        v.problem_expiry = p.expiry;
    }
    v.clock_back = trial.rolled_back;
    v.with_machine(machine);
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
    /// The project's document written.
    Save,
    /// Anything else kept with a project changed.
    Edit,
    Check,
    Sweep,
    /// A terminal, or any other login to one device.
    Connect,
    Export,
    /// The copy of the data kept before this version first opened it, put
    /// back in place of the data as it is now.
    RestoreData,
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
            Action::Save => "save a project",
            Action::Edit => "change a project",
            Action::Check => "run a check",
            Action::Sweep => "sweep a network",
            Action::Connect => "connect to a device",
            Action::Export => "export",
            Action::RestoreData => "put an earlier copy of the data back",
        }
    }
}

/// The assistant's tools that reach a device or propose something; the
/// others only read what the project already holds.
pub const DEVICE_TOOLS: &[&str] = &[
    "run_show_command",
    "run_windows_read",
    "run_diagnostic",
    "propose_plan",
    "repair_plan",
    "propose_config_change",
    "propose_save_config",
    "propose_device_command",
    "propose_api_change",
    "propose_investigation",
    "propose_discovery",
    "meraki_find_client",
    "meraki_client_health",
    "meraki_wireless_failures",
    "meraki_events",
    "meraki_dhcp_settings",
    "meraki_ssid_auth",
    "meraki_switch_port",
    "meraki_uplinks",
    "meraki_live_tool",
    "fmc_device_health",
    "fmc_interfaces",
    "fmc_deployment_state",
    "fmc_access_rules",
    "fmc_nat",
    "fmc_routes",
    "fmc_vpn_status",
    "fmc_ha_state",
    "ise_auth_failures",
    "ise_sessions",
];

/// The licence state, held in memory for as long as the application runs.
pub struct Licensing {
    dir: PathBuf,
    key: VerifyingKey,
    clock: Arc<dyn Clock>,
    machine: Arc<dyn MachineSource>,
    keychain: Option<Arc<keyring::Entry>>,
    view: RwLock<View>,
    /// What the last check of this run found.
    last: Mutex<Option<Last>>,
    /// When this run went from working to read-only, on the monotonic
    /// clock; `None` when it started read-only or is not.
    ended_at: Mutex<Option<Instant>>,
    /// How many checks running found the licence in use unreadable.
    unread: AtomicU32,
    /// What the application is doing that ends this run, while it hands
    /// over to an installer: nothing is permitted from then on, whatever
    /// the licence says. `None` at every other time.
    stopped: Mutex<Option<String>>,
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
    pub fn new(
        dir: PathBuf,
        key: VerifyingKey,
        clock: Arc<dyn Clock>,
        machine: Arc<dyn MachineSource>,
        keychain: Option<Arc<keyring::Entry>>,
    ) -> Licensing {
        let first = View::blank(Standing::TrialOver);
        Licensing {
            dir,
            key,
            clock,
            machine,
            keychain,
            view: RwLock::new(first),
            last: Mutex::new(None),
            ended_at: Mutex::new(None),
            unread: AtomicU32::new(0),
            stopped: Mutex::new(None),
        }
    }

    /// From now on nothing is permitted: every door the licence guards
    /// refuses, saying the application is `doing` (words that follow "is").
    /// For the moments between the data being made ready for another
    /// version and that version's installer taking over. Says whether this
    /// call is the one that stopped them: `false` when they already were.
    pub fn stop_writes(&self, doing: &str) -> bool {
        let mut stopped = self.stopped.lock().unwrap_or_else(|p| p.into_inner());
        if stopped.is_some() {
            return false;
        }
        *stopped = Some(doing.to_string());
        true
    }

    /// The doors are as the licence leaves them again: the installer did
    /// not take over.
    pub fn resume_writes(&self) {
        *self.stopped.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// What the application is doing that stopped every write, if it is.
    pub fn writes_stopped(&self) -> Option<String> {
        self.stopped
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// This build's licensing, kept in `dir`, on this computer's clock.
    pub fn for_this_build(dir: PathBuf) -> Licensing {
        let keychain = keyring::Entry::new(crate::keychain::SERVICE, marker::KEYCHAIN_ACCOUNT)
            .ok()
            .map(Arc::new);
        Licensing::new(
            dir,
            corelens_licence::publisher_key(),
            Arc::new(SystemClock),
            Arc::new(machine::ThisComputer),
            keychain,
        )
    }

    /// A state that permits everything, for tests of the actions themselves.
    #[cfg(test)]
    pub fn permitting() -> Licensing {
        let l = Licensing::new(
            std::env::temp_dir(),
            corelens_licence::publisher_key(),
            Arc::new(SystemClock),
            Arc::new(machine::ThisComputer),
            None,
        );
        *l.view.write().unwrap_or_else(|p| p.into_inner()) = View::blank(Standing::Licensed);
        l
    }

    /// A state whose trial has ended: read-only, for tests of what stays
    /// open and what is refused.
    #[cfg(test)]
    pub fn trial_over() -> Licensing {
        let l = Licensing::new(
            std::env::temp_dir(),
            corelens_licence::publisher_key(),
            Arc::new(SystemClock),
            Arc::new(machine::ThisComputer),
            None,
        );
        *l.view.write().unwrap_or_else(|p| p.into_inner()) = View::blank(Standing::TrialOver);
        l
    }

    pub fn view(&self) -> View {
        self.view.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn licence_path(&self) -> PathBuf {
        self.dir.join(LICENCE_FILE)
    }

    /// This computer's request code, read afresh each time.
    fn binding(&self) -> Result<MachineCode, String> {
        machine::binding(self.machine.as_ref())
    }

    /// The text of a request file for this computer, made on `version` of
    /// Corelens with the label the person typed, if any.
    pub fn request_text(&self, version: &str, label: Option<&str>) -> Result<String, String> {
        let code = self.binding()?;
        let today = date_of(self.clock.now());
        let request = corelens_licence::Request::new(code, version, today, label)
            .map_err(|e| format!("The request was not made: {e}."))?;
        Ok(request.to_text())
    }

    /// The licence file's text, `None` where there is none; an error where
    /// there is one that could not be read.
    fn licence_text(&self) -> std::io::Result<Option<String>> {
        match std::fs::read(self.licence_path()) {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Checks again, with the keychain's marker when `with_keychain`.
    pub fn check(&self, db: &Mutex<Connection>, with_keychain: bool) -> View {
        self.check_at(db, with_keychain, Instant::now())
    }

    /// [`Self::check`], with the monotonic clock's reading given.
    pub fn check_at(&self, db: &Mutex<Connection>, with_keychain: bool, mono: Instant) -> View {
        let keychain = self.keychain.as_deref().filter(|_| with_keychain);
        let deferred = keychain.map(|e| Deferred {
            name: "keychain",
            read: KeychainPlace(e).read(),
            written: Default::default(),
        });
        let view = {
            let conn = db.lock().unwrap_or_else(|p| p.into_inner());
            self.check_conn(&conn, deferred.as_ref().map(|d| d as &dyn Place), mono)
        };
        if let (Some(entry), Some(d)) = (keychain, deferred) {
            if let Some(text) = d.written.into_inner() {
                if let Err(e) = KeychainPlace(entry).write(&text) {
                    crate::applog::warn(
                        "licence",
                        &format!("the trial marker in the keychain could not be written: {e}"),
                    );
                }
            }
        }
        view
    }

    /// The check itself, on a connection already held; `extra` is a further
    /// marker place (the keychain's, read beforehand).
    pub fn check_conn(&self, conn: &Connection, extra: Option<&dyn Place>, mono: Instant) -> View {
        let wall = self.clock.now();
        let db_place = DbPlace(conn);
        let file_place = FilePlace(self.dir.join(marker::FILE));
        let mut places: Vec<&dyn Place> = vec![&db_place, &file_place];
        places.extend(extra);
        let held = self
            .last
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|l| marker::Held {
                install: l.install.clone(),
                marker: l.marker,
                elapsed: mono.saturating_duration_since(l.mono).as_secs() as i64,
            });
        let found = marker::reconcile(&places, wall, TRIAL_SECS, held.as_ref());
        let trial = found.clock;
        if trial.tampered {
            crate::applog::warn(
                "licence",
                "a trial marker did not match its integrity tag and was not believed",
            );
        }
        let text = self.licence_text();
        let machine = self.binding();
        let unread = text.is_err() || machine.is_err();
        let text = text.unwrap_or(None);
        let mut view = evaluate(text.as_deref(), &self.key, &machine, &trial);
        // One read that fails, of the file or of the computer's identifier,
        // does not end the work of a licensed engineer: the licence last read
        // stands, until its own expiry, while it is read again.
        let before = self.view();
        let today = date_of(trial.now).to_string();
        let was_good = matches!(before.state, Standing::Licensed | Standing::Expiring)
            && before
                .expiry
                .as_deref()
                .is_some_and(|e| e >= today.as_str());
        if view.read_only
            && unread
            && held.is_some()
            && was_good
            && self.unread.load(Ordering::SeqCst) < UNREAD_CHECKS
        {
            self.unread.fetch_add(1, Ordering::SeqCst);
            crate::applog::warn(
                "licence",
                "the licence in use could not be read; trying again",
            );
            view = before;
        } else {
            self.unread.store(0, Ordering::SeqCst);
        }
        {
            let mut ended = self.ended_at.lock().unwrap_or_else(|p| p.into_inner());
            if !view.read_only {
                *ended = None;
            } else if held.is_some() && !self.view().read_only {
                *ended = Some(mono);
            }
        }
        *self.view.write().unwrap_or_else(|p| p.into_inner()) = view.clone();
        *self.last.lock().unwrap_or_else(|p| p.into_inner()) = Some(Last {
            wall,
            mono,
            judged: trial.now,
            install: found.install,
            marker: found.kept,
        });
        view
    }

    /// Whether a check is due: an hour has passed on either clock since the
    /// last, or the wall clock has moved apart from the monotonic one (the
    /// computer slept, or its clock was changed).
    pub fn due_at(&self, mono: Instant) -> bool {
        let Some((wall, then)) = self
            .last
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|l| (l.wall, l.mono))
        else {
            return true;
        };
        let wall_elapsed = self.clock.now() - wall;
        let mono_elapsed = mono.saturating_duration_since(then).as_secs() as i64;
        self.unread.load(Ordering::SeqCst) > 0
            || wall_elapsed >= RECHECK_SECS
            || mono_elapsed >= RECHECK_SECS
            || (wall_elapsed - mono_elapsed).abs() > JUMP_SECS
    }

    /// Permits `action`, or says why not and how to put it right.
    pub fn permit(&self, action: Action) -> Result<(), String> {
        self.permit_at(action, Instant::now())
    }

    /// [`Self::permit`], with the monotonic clock's reading given.
    pub fn permit_at(&self, action: Action, mono: Instant) -> Result<(), String> {
        // Handing over to an installer: asked before the licence, and no
        // save is let through as one is for a while after a licence ends.
        if let Some(doing) = self.writes_stopped() {
            return Err(format!(
                "Corelens Desktop AI is {doing}, so it cannot {} now. Nothing has been removed.",
                action.what()
            ));
        }
        let v = self.view();
        if !v.read_only {
            return Ok(());
        }
        // What was drawn before the licence ended is not lost to it.
        if action == Action::Save {
            let ended = *self.ended_at.lock().unwrap_or_else(|p| p.into_inner());
            if ended
                .is_some_and(|at| mono.saturating_duration_since(at).as_secs() < SAVE_GRACE_SECS)
            {
                return Ok(());
            }
        }
        let why = match (&v.state, &v.customer, &v.expiry) {
            (Standing::Expired, Some(customer), Some(expiry)) => {
                format!("the licence for {customer} expired on {expiry}")
            }
            _ => match &v.trial_ends {
                Some(day) => format!("its {TRIAL_DAYS}-day trial ended on {day}"),
                None => format!("its {TRIAL_DAYS}-day trial has ended"),
            },
        };
        Err(format!(
            "Corelens Desktop AI is read-only because {why}, so it cannot {}. Load a licence file in Settings → Licence to use it again. \
             Projects can still be opened and viewed, and nothing has been removed.",
            action.what(),
        ))
    }

    /// Loads a licence file's text: it must be genuine, issued for this
    /// computer and not past its expiry. On success it is kept in the data
    /// folder, replacing any earlier one, and the state is checked again; a
    /// file refused leaves the one already kept where it is.
    pub fn install(&self, db: &Mutex<Connection>, text: &str) -> Result<View, LoadError> {
        let licence = verify_here(text, &self.key, &self.binding())?;
        let judged = self
            .last
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map_or(0, |l| l.judged)
            .max(self.clock.now());
        let today = date_of(judged);
        if licence.is_expired(today) {
            let days_ago = -licence.days_left(today);
            return Err(LoadError::of(&Refusal::Expired { licence, days_ago }));
        }
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| LoadError::file(format!("The data folder could not be written: {e}")))?;
        let tmp = self.dir.join(format!("{LICENCE_FILE}.tmp"));
        std::fs::write(&tmp, text).map_err(|e| {
            LoadError::file(format!(
                "The licence could not be kept in the data folder: {e}"
            ))
        })?;
        std::fs::rename(&tmp, self.licence_path()).map_err(|e| {
            LoadError::file(format!(
                "The licence could not be kept in the data folder: {e}"
            ))
        })?;
        crate::applog::info("licence", &format!("licence {} loaded", licence.id));
        Ok(self.check(db, false))
    }
}

/// Permits `action` for the running application, or says why not.
pub fn permit(state: &AppState, action: Action) -> Result<(), String> {
    state.licence.permit(action)?;
    // An administrator's policy is asked at the same doors.
    crate::policy::permit(action)
}

fn recheck(app: &AppHandle, with_keychain: bool) {
    let state = app.state::<AppState>();
    let before = state.licence.view();
    let after = state.licence.check(&state.db, with_keychain);
    if after != before {
        if after.read_only != before.read_only {
            crate::applog::info(
                "licence",
                if after.read_only {
                    "the application is read-only"
                } else {
                    "the application is no longer read-only"
                },
            );
        }
        let _ = app.emit(EVENT, &after);
        if after.read_only && !before.read_only {
            wind_down(app);
        }
    }
}

/// Ends what was already running when the copy became read-only: the
/// checks, a sweep, a device's traceroute, a capture's comparison with its
/// device and every terminal session.
fn wind_down(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { wind_down_now(&app).await });
}

/// [`wind_down`], done by the time it comes back: for the caller that
/// goes on to hand the data to another version.
pub async fn wind_down_now(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.jobs.cancel(crate::jobs::Kind::Sweep);
    state.jobs.cancel(crate::jobs::Kind::SweepIdentify);
    state.jobs.cancel(crate::jobs::Kind::Traceroute);
    state.jobs.cancel(crate::jobs::Kind::TraceHere);
    state.jobs.cancel(crate::jobs::Kind::CompareLive);
    if let Err(e) = crate::commands::stop_validation(state.clone()).await {
        crate::applog::warn("licence", &format!("the checks were not all stopped: {e}"));
    }
    if let Err(e) = crate::terminal::ssh_close_all(state).await {
        crate::applog::warn("licence", &format!("the sessions were not all ended: {e}"));
    }
}

/// Checks again with the keychain once the window is up, then every hour
/// and on waking, for as long as the application runs.
pub fn watch(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("licence".into())
        .spawn(move || {
            recheck(&app, true);
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
                if app.state::<AppState>().licence.due_at(Instant::now()) {
                    recheck(&app, false);
                }
            }
        });
    if let Err(e) = spawned {
        crate::applog::warn(
            "licence",
            &format!("the licence would not be checked again while running: {e}"),
        );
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
pub fn licence_load(app: AppHandle, state: State<'_, AppState>) -> Result<Option<View>, LoadError> {
    use tauri_plugin_dialog::DialogExt;
    let Some(picked) = app
        .dialog()
        .file()
        .add_filter("Corelens licence", &["lic", "json", "txt"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|e| LoadError::file(e.to_string()))?;
    let meta = std::fs::metadata(&path)
        .map_err(|e| LoadError::file(format!("The file could not be read: {e}")))?;
    if meta.len() > 64 * 1024 {
        return Err(LoadError::no_licence("it is far larger than one"));
    }
    let bytes = std::fs::read(&path)
        .map_err(|e| LoadError::file(format!("The file could not be read: {e}")))?;
    let text = String::from_utf8(bytes).map_err(|_| LoadError::no_licence("it is not text"))?;
    let view = state.licence.install(&state.db, &text)?;
    let _ = app.emit(EVENT, &view);
    Ok(Some(view))
}

/// Saves a request file for this computer where the person chooses, with
/// the system's save dialog: the request code, this version of Corelens,
/// the date and `label`. Nothing is sent; the person sends the file.
/// `None` when the dialog was closed without a place.
#[tauri::command(async)]
pub fn licence_save_request(
    app: AppHandle,
    state: State<'_, AppState>,
    label: Option<String>,
) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let text = state
        .licence
        .request_text(&app.package_info().version.to_string(), label.as_deref())?;
    let Some(picked) = app
        .dialog()
        .file()
        .add_filter("Corelens licence request", &["json"])
        .set_file_name(REQUEST_FILE_NAME)
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, &text)
        .map_err(|e| format!("The request file could not be written: {e}"))?;
    crate::applog::info("licence", "a licence request file was saved");
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Refuses this product's own request code where a service's key is
/// pasted: it is the one other value Corelens itself puts on the clipboard
/// for a person to send somewhere, a single word like a key. Told by its
/// written form, its groups and its check character, so that no key made of
/// the same letters is taken for one.
pub fn not_our_request_code(pasted: &str) -> CmdResult<()> {
    let grouped = pasted
        .trim()
        .split('-')
        .map(|g| g.chars().count())
        .eq([5, 5, 5, 5, 5, 2]);
    if grouped && MachineCode::parse(pasted).is_ok() {
        return Err("What is on the clipboard is this program's licence request code, from Settings → Licence, not a key. Copy the key itself, then press Paste.".into());
    }
    Ok(())
}

/// The name the save dialog offers for a request file.
pub const REQUEST_FILE_NAME: &str = "corelens-licence-request.json";
