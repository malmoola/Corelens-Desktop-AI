//! Interactive SSH sessions, one per terminal tab.
//!
//! The app could already log into a device, run a command and read the answer
//! back. That is not the same thing as being *at* a device: this gives what
//! SecureCRT gives — right-click a device, get a shell, and have every
//! open shell sitting as tabs beside each other.
//!
//! What is here is the machinery, and it is deliberately thin. Each session is
//! a task owning a `corelens_discover::ssh::Shell`; the task selects between
//! bytes arriving from the device and instructions arriving from the window,
//! and forwards each to the other. Nothing here interprets what passes: the
//! device's escape sequences are the device's business and the terminal
//! emulator in the front end is what draws them.
//!
//! **A session is never part of a project.** It belongs to the window: it is
//! not written to the database, not saved into a `.corelens` file, and closing
//! the project closes the sessions. There is nothing to persist — a live TCP
//! connection cannot be saved — and pretending otherwise is how a document
//! ends up holding a hostname and a username it should not.
//!
//! **A session keeps a cleaned tail in memory.** Its last [`TAIL_LINES`]
//! finished lines, shaped by the same `SessionLog` that writes a transcript,
//! each with the time it arrived, are held beside the session so that an
//! excerpt of what the device said can be quoted by line number
//! ([`terminal_excerpt`]). The tail is never written anywhere and goes with
//! the session when it closes; an excerpt of it is cleaned of secrets before
//! it is handed out. The only file a session writes is the transcript the
//! engineer starts with `ssh_log_start`.
//!
//! A session opened from a device of the project knows that device: its id,
//! its name and the platform the project's inventory gives it. That is the
//! device the engineer opened it from, not one Corelens checked: an excerpt
//! says so, and warns when the prompt names a different host.
use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::{mpsc, watch};

use corelens_discover::backup::{backup_path_named, BackupKind};
use corelens_discover::outbox::Waiting;
use corelens_discover::sessionlog::SessionLog;
use corelens_discover::ssh::{without_os_codes, Credentials, Secret, Shell, SshError, SshOptions};
use corelens_discover::telnet::{ShellLogin, TelnetShell};

use crate::commands::AppState;
use crate::mcp::redact;

type CmdResult<T> = Result<T, String>;

/// What the window asks a live session to do.
enum Instruction {
    Send(Vec<u8>),
    Resize(u32, u32),
    /// Start appending a readable transcript to this file.
    LogTo(PathBuf),
    /// Stop writing the transcript. The file is left where it is.
    LogStop,
    /// How often to tell the device we are still here, or never, and
    /// whether to keep its command line awake on each tick.
    Keepalive(Option<Duration>, Option<bool>),
    /// A break on a serial console. An SSH session has no such thing.
    Break,
}

/// The most that may wait to be taken by a device before more is refused:
/// far more than any configuration that is pasted. What is typed while
/// nothing waits is taken whatever its size, since it is one paste.
const TYPED_MAX: usize = 1024 * 1024;

/// How long an instruction may wait for a session to take it. A session's
/// task takes one at once unless its connection has stopped.
const TELL_WAIT: Duration = Duration::from_secs(5);

/// What was typed into a session and has not gone to its device: on its way
/// to the session's task, and held there until the device takes it.
struct Typed {
    queued: Arc<AtomicUsize>,
    held: Waiting,
    /// The person has been told that the device takes nothing more; said
    /// again only after something was taken.
    said: AtomicBool,
}

impl Typed {
    fn new(held: Waiting) -> Self {
        Typed {
            queued: Arc::default(),
            held,
            said: AtomicBool::new(false),
        }
    }

    /// Counts `bytes` in, or refuses them all where too much is waiting: a
    /// device is never sent a part of what was pasted.
    fn take(&self, bytes: usize) -> bool {
        let waiting = self.queued.load(Ordering::SeqCst) + self.held.bytes();
        if waiting > 0 && waiting + bytes > TYPED_MAX {
            return false;
        }
        self.said.store(false, Ordering::SeqCst);
        self.queued.fetch_add(bytes, Ordering::SeqCst);
        true
    }

    /// Whether a refusal is the first since something was taken.
    fn to_be_said(&self) -> bool {
        !self.said.swap(true, Ordering::SeqCst)
    }
}

/// Why something typed was not sent, and whether the person is still to be
/// told: a key held down is refused many times and told of once.
#[derive(Debug)]
struct NotSent {
    why: String,
    tell: bool,
}

/// A session the window can still reach.
pub struct Session {
    to_device: mpsc::Sender<Instruction>,
    /// Set to end the session. Apart from the instructions, so that ending
    /// it never waits behind them.
    close: watch::Sender<bool>,
    typed: Arc<Typed>,
    /// What the tab is titled with, so the registry can describe itself.
    pub address: String,
    /// The project device the engineer opened it from, when there is one.
    pub device: Option<SessionDevice>,
    /// The last lines the device sent, cleaned of terminal sequences. In
    /// memory only; dropped with the session.
    tail: Arc<Mutex<Tail>>,
    /// The project open when the session was opened. Its lines go only to
    /// a question asked in that project, whose workspace's settings say
    /// where a question may go: a session left over from another project
    /// is never quoted from this one.
    project: Option<String>,
}

/// Every open session, by id. Empty at startup and after a project is closed.
#[derive(Default)]
pub struct Sessions(Mutex<HashMap<String, Session>>);

impl Sessions {
    fn insert(&self, id: String, session: Session) -> CmdResult<()> {
        self.0.lock().map_err(lock_err)?.insert(id, session);
        Ok(())
    }

    fn sender(&self, id: &str) -> CmdResult<mpsc::Sender<Instruction>> {
        let map = self.0.lock().map_err(lock_err)?;
        map.get(id)
            .map(|s| s.to_device.clone())
            .ok_or_else(|| "That session is no longer open.".to_string())
    }

    /// Gives a session an instruction, waiting no longer than
    /// [`TELL_WAIT`] for it to be taken.
    async fn tell(&self, id: &str, what: Instruction) -> CmdResult<()> {
        use mpsc::error::SendTimeoutError;
        let to_device = self.sender(id)?;
        to_device
            .send_timeout(what, TELL_WAIT)
            .await
            .map_err(|e| match e {
                SendTimeoutError::Closed(_) => "That session is no longer open.".into(),
                SendTimeoutError::Timeout(_) => NOT_TAKING.into(),
            })
    }

    /// Types into a session. Refused whole where the device has stopped
    /// taking what is typed and too much of it is waiting.
    async fn send(&self, id: &str, bytes: Vec<u8>) -> Result<(), NotSent> {
        let quietly = |why: String| NotSent { why, tell: false };
        let typed = {
            let map = self.0.lock().map_err(|e| quietly(lock_err(e)))?;
            map.get(id).map(|s| Arc::clone(&s.typed))
        }
        .ok_or_else(|| quietly("That session is no longer open.".into()))?;
        let n = bytes.len();
        if !typed.take(n) {
            return Err(NotSent {
                why: NOT_TAKING.into(),
                tell: typed.to_be_said(),
            });
        }
        self.tell(id, Instruction::Send(bytes))
            .await
            .map_err(|why| {
                typed.queued.fetch_sub(n, Ordering::SeqCst);
                NotSent {
                    tell: why == NOT_TAKING && typed.to_be_said(),
                    why,
                }
            })
    }

    /// Tells a session to end, without waiting for it.
    fn close(&self, id: &str) {
        if let Ok(map) = self.0.lock() {
            if let Some(s) = map.get(id) {
                s.close.send_replace(true);
            }
        }
    }

    /// Who a session is with and a copy of the lines it holds between two
    /// line numbers, taken under the locks and released before anything
    /// else is done with them.
    /// The session's address and device, every line its tail holds, and
    /// the first and last line asked for.
    fn snapshot(
        &self,
        project: Option<&str>,
        id: &str,
        from: Option<u64>,
        to: Option<u64>,
    ) -> CmdResult<TailSnapshot> {
        let (address, device, tail) = {
            let map = self.0.lock().map_err(lock_err)?;
            let s = map
                .get(id)
                .ok_or_else(|| "That session is no longer open.".to_string())?;
            if project.is_none() || s.project.as_deref() != project {
                return Err("That session was not opened in this project, so its lines are not read from here.".into());
            }
            (s.address.clone(), s.device.clone(), Arc::clone(&s.tail))
        };
        let tail = tail.lock().map_err(lock_err)?;
        let (from, to) = tail.range(from, to)?;
        Ok(TailSnapshot {
            address,
            device,
            held: tail.lines(None, None)?,
            from,
            to,
        })
    }

    fn remove(&self, id: &str) -> Option<Session> {
        self.0.lock().ok()?.remove(id)
    }

    /// How many sessions are open, without waiting: none is counted where
    /// the registry is in use at that moment.
    pub fn count(&self) -> usize {
        self.0.try_lock().map(|m| m.len()).unwrap_or(0)
    }

    /// Tells every session to end, and says how many there were.
    fn close_all(&self) -> usize {
        self.0
            .lock()
            .map(|map| {
                for s in map.values() {
                    s.close.send_replace(true);
                }
                map.len()
            })
            .unwrap_or(0)
    }

    /// Tells every session to end and waits, no longer than `within`, for
    /// them to have ended: a session ends by telling the device so, and
    /// one that is only dropped stays open there until the device gives
    /// it up. Says how many were still open.
    pub async fn end_all(&self, within: Duration) -> usize {
        let open = || self.0.lock().map(|m| m.len()).unwrap_or(0);
        if self.close_all() == 0 {
            return 0;
        }
        let until = tokio::time::Instant::now() + within;
        while open() > 0 && tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        open()
    }
}

/// Why a session that was closed here ended.
const CLOSED: &str = "Closed.";

/// Said when a device has stopped taking what is typed.
const NOT_TAKING: &str = "The device is not taking what is typed. Too much of it is still waiting to go, so the last of it was not sent. Wait until the device answers again, or close the session.";

fn lock_err(e: impl std::fmt::Display) -> String {
    format!("Session registry error: {e}")
}

/// What the front end is told about a session, as it happens.
#[derive(Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum SessionEvent {
    /// Bytes from the device, base64 so that a chunk split in the middle of a
    /// multi-byte character survives the trip. Decoding is the terminal's job.
    Data { id: String, bytes: String },
    /// The session ended, with why — the device hung up, or it was closed here.
    Closed { id: String, reason: String },
    /// A keepalive went out, and the connection was still there to
    /// take it. The window shows this so "is it still up" is answered by
    /// looking rather than by typing into somebody's command line.
    Alive { id: String, at: u64 },
    /// The transcript is being written here, or has stopped.
    Logging { id: String, path: Option<String> },
    /// Something went wrong that did not end the session — the log file could
    /// not be written to, most likely.
    Warning { id: String, message: String },
    /// A login is in progress, keyed by the address rather than a
    /// session id, which does not exist until the shell is open. `stage` is
    /// one of "connecting", "hostKey", "authenticating", "secondFactor",
    /// "openingShell", so the panel can show what it is waiting on instead of
    /// a frozen line.
    Progress { address: String, stage: String },
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// A login typed into the terminal's Connect form, for one session.
///
/// It crosses once, for the device named beside it, and is kept nowhere:
/// not in the vault, not in the memory of which login a host accepted, not
/// in the credential use log and not in any log. Deliberately not `Debug`,
/// `Clone` or `Serialize`, so it cannot be printed, copied or sent back;
/// both fields are overwritten when it is dropped.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalLogin {
    username: String,
    password: String,
}

impl TerminalLogin {
    /// Overwrites what was typed.
    fn wipe(&mut self) {
        use zeroize::Zeroize as _;
        self.username.zeroize();
        self.password.zeroize();
    }
}

impl Drop for TerminalLogin {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// The longest user name and password a typed login may have: more than
/// any device takes, and little enough that a field filled by mistake with
/// a file is refused.
const TYPED_USER_MAX: usize = 256;
const TYPED_PASSWORD_MAX: usize = 1024;

/// The login a session is opened with.
enum Offered {
    /// One kept in the vault, by its id.
    Saved(String),
    /// One typed for this session.
    Typed(Credentials),
    /// None: over telnet, the device asks on the screen.
    Ask,
}

/// Reads what a session was asked to log in with: a saved login's id or a
/// typed login, never both. SSH needs one of them, with a user name and a
/// password; telnet takes either, a password alone (a line password), or
/// nothing. A typed login is for the one device this machine connects to,
/// so it is refused for a session through a neighbour, where the same
/// password would be typed at two devices.
fn offered(
    credential_id: Option<String>,
    login: Option<TerminalLogin>,
    telnet: bool,
    through_neighbour: bool,
) -> CmdResult<Offered> {
    let credential_id = credential_id
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty());
    let Some(mut login) = login else {
        return match credential_id {
            Some(id) => Ok(Offered::Saved(id)),
            None if telnet => Ok(Offered::Ask),
            None => Err(
                "Choose a saved login, or type a user name and a password, to connect over SSH."
                    .into(),
            ),
        };
    };
    if credential_id.is_some() {
        return Err("A session is opened with a saved login or a typed one, not both.".into());
    }
    if through_neighbour {
        return Err("A typed login is given to one device only, so it is not used through a neighbour. Choose a saved login for that.".into());
    }
    let username = login.username.trim().to_string();
    // A line end in a user name would be typed at a telnet login as a
    // second line, and no account has one.
    if username.chars().any(char::is_control) {
        return Err(
            "The user name has a character in it that cannot be typed at a login. Type it again."
                .into(),
        );
    }
    if username.chars().count() > TYPED_USER_MAX {
        return Err("That user name is too long to be one.".into());
    }
    if login.password.len() > TYPED_PASSWORD_MAX {
        return Err("That password is too long to be one.".into());
    }
    if login.password.contains(['\r', '\n', '\0']) {
        return Err(
            "The password has a line end in it, which a device would read as two lines. Type it again."
                .into(),
        );
    }
    match (username.is_empty(), login.password.is_empty()) {
        // Nothing typed after all.
        (true, true) if telnet => return Ok(Offered::Ask),
        (true, _) if !telnet => return Err("Type the user name to log in with.".into()),
        (false, true) => return Err("Type the password for that user name.".into()),
        _ => {}
    }
    Ok(Offered::Typed(Credentials {
        username,
        // Moved, not copied: what is left behind is empty.
        password: Secret::new(std::mem::take(&mut login.password)),
        enable_password: None,
    }))
}

/// What an answer of [`ssh_open`] begins with where logins kept to chosen
/// devices were left out: a line of their names follows, then what is said.
/// The window asks about them by name and, on a yes, asks again with
/// `marked_too`.
pub const MARKED_LEFT: &str = "marked-logins-left";

fn marked_left(names: &[String], said: &str) -> String {
    let names = names.join(", ");
    format!("{MARKED_LEFT}\n{names}\n{said} Not tried, because they are marked Only where chosen: {names}. Choose one on the device to use it there.")
}

/// Opens a shell on a device and returns the id of the session.
///
/// With a saved login, the credential comes out of the vault by id,
/// exactly as a crawl's does, its use is recorded the same way, and the
/// project's other SSH logins follow it for a device that refuses it: with
/// `any_saved`, for a device with no login of its own, the ones not kept to
/// chosen devices, and with `marked_too` those as well, once the person said
/// yes to them for this device (see [`MARKED_LEFT`]). With
/// a login typed in the Connect form, that login alone is offered, once:
/// nothing follows it, nothing of it is recorded or remembered, and it is
/// dropped, and overwritten, as soon as the device has answered.
// A Tauri command's arguments are named fields of one JSON object, so they are
// flat by construction; grouping them into a struct here would only move the
// same names one level down and change the isolation frame's table with them.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn ssh_open(
    app: AppHandle,
    state: State<'_, AppState>,
    address: String,
    credential_id: Option<String>,
    login: Option<TerminalLogin>,
    port: Option<u16>,
    cols: Option<u32>,
    rows: Option<u32>,
    keepalive_seconds: Option<u64>,
    via: Option<String>,
    via_port: Option<u16>,
    keep_awake: Option<bool>,
    device_id: Option<String>,
    any_saved: Option<bool>,
    marked_too: Option<bool>,
) -> CmdResult<String> {
    // A login saved for Windows servers goes to a server of the project
    // and to nothing else: alone, once, the way `server_open` sends it,
    // and no login of a network device follows it.
    if let (Some(id), None) = (credential_id.as_deref(), login.as_ref()) {
        if crate::vault_commands::credential_kind(&state, id)
            .is_ok_and(|kind| kind == crate::vault_commands::WINDOWS)
        {
            let Some(device_id) = device_id else {
                return Err(SERVER_LOGIN_ELSEWHERE.into());
            };
            if via.as_deref().is_some_and(|v| !v.trim().is_empty()) {
                return Err("A Windows server is signed in to directly, not through a neighbour: its login is sent to the server alone.".into());
            }
            return server_open(
                app,
                state,
                device_id,
                cols,
                rows,
                keepalive_seconds,
                keep_awake,
            )
            .await;
        }
    }
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    state.limiter.allow(crate::ratelimit::Job::SshSession)?;
    // Which project this login is for: one closed before the login lands
    // has no session to keep, and the login's use is that project's.
    let epoch = crate::commands::project_epoch();
    let project = crate::commands::open_project(&state);
    let address = address.trim().to_string();
    if address.is_empty() {
        return Err("That device has no address to connect to.".into());
    }
    // Through a neighbour: this machine logs in to `via`, and `via` to the
    // device, for one this machine cannot reach itself.
    let via = via.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if via.as_deref() == Some(address.as_str()) {
        return Err("A device cannot be reached through itself.".into());
    }

    // The chosen login, then every other SSH login the project keeps, for
    // a device that refuses it: of those, the one it accepted last time,
    // in any job, before the rest. The logins are offered to the device
    // this machine connects to, which is the neighbour when there is one.
    // A typed login is offered alone: another tried after it would be a
    // password the person did not choose for this device.
    let offered_to = via.as_deref().unwrap_or(address.as_str());
    // The device's own port, and, through a neighbour, the neighbour's: this
    // machine dials the neighbour, and the neighbour is told the device's.
    let ssh = crate::device_port::Over::Ssh;
    let target_port =
        crate::device_port::for_page(&state, device_id.as_deref(), &address, port, ssh);
    let dialled = match &via {
        Some(via) => crate::device_port::for_page(&state, None, via, via_port, ssh),
        None => target_port,
    };
    let store = crate::discovery::load_host_keys(&state)?;
    let mut first_contact = false;
    let at = (offered_to, dialled);
    let mut kept = |offer: crate::vault_commands::LoginChain| {
        let mut logins = offer.credentials();
        // A host met for the first time is not yet known to be the device:
        // one that refuses would be handed every password kept. It is
        // offered one; its key is remembered, and a second try goes on to
        // the rest.
        first_contact = offer.remembered_at.is_none()
            && logins.len() > 1
            && store
                .lock()
                .map(|s| s.known(offered_to, dialled).is_none())
                .unwrap_or(true);
        if first_contact {
            logins.truncate(1);
        }
        (Some(offer), logins)
    };
    // A device with no login of its own is offered every one the project
    // keeps. Not through a neighbour, which would be handed them all in the
    // device's place.
    let in_turn = any_saved == Some(true) && login.is_none() && via.is_none();
    let marked_too = marked_too == Some(true);
    let (offer, logins) = if in_turn {
        let first = credential_id.as_deref().filter(|id| !id.trim().is_empty());
        let chain = crate::vault_commands::ssh_login_chain_any(
            &state,
            project.as_deref(),
            first,
            marked_too,
            at,
        )?;
        match chain {
            Some(chain) => kept(chain),
            None => {
                let marked = crate::vault_commands::marked_left_out(&state, &[]);
                return Err(if marked.is_empty() {
                    "No SSH login is saved for this project. Type a user name and a password to connect.".into()
                } else {
                    marked_left(
                        &marked,
                        "No saved login is tried on this device by itself, so nothing was sent.",
                    )
                });
            }
        }
    } else {
        match offered(credential_id, login, false, via.is_some())? {
            Offered::Saved(id) => kept(crate::vault_commands::ssh_login_chain_for(
                &state,
                project.as_deref(),
                &id,
                true,
                at,
            )?),
            Offered::Typed(typed) => {
                corelens_discover::ssh::say_login_kind("Terminal", false, 0);
                (None, vec![typed])
            }
            Offered::Ask => return Err(
                "Choose a saved login, or type a user name and a password, to connect over SSH."
                    .into(),
            ),
        }
    };

    let options = crate::device_port::ssh_options(dialled);

    // Forward each login stage to the panel so the wait is legible
    // instead of a frozen "Connecting…". Keyed by address: the session id
    // does not exist until the shell is open. The forwarder ends when the
    // sender is dropped, which is when the open call returns.
    let (progress_tx, mut progress_rx) = mpsc::channel::<corelens_discover::ssh::SshProgress>(16);
    let progress_app = app.clone();
    let progress_address = address.clone();
    let progress_task = tauri::async_runtime::spawn(async move {
        use corelens_discover::ssh::SshProgress::*;
        while let Some(p) = progress_rx.recv().await {
            let stage = match p {
                Connecting { .. } => "connecting",
                CheckingHostKey { .. } => "hostKey",
                Authenticating { .. } => "authenticating",
                AwaitingSecondFactor { .. } => "secondFactor",
                OpeningShell { .. } => "openingShell",
                Ready { .. } | Running { .. } => continue,
            };
            let _ = progress_app.emit(
                "corelens://ssh",
                SessionEvent::Progress {
                    address: progress_address.clone(),
                    stage: stage.to_string(),
                },
            );
        }
    });

    let opened = match &via {
        Some(via) => corelens_discover::ssh::open_shell_through(
            via,
            &logins,
            &address,
            target_port,
            options,
            Arc::clone(&store),
            cols.unwrap_or(120),
            rows.unwrap_or(30),
            Some(progress_tx),
        )
        .await
        .map(|(shell, _landed, taken)| (shell, taken)),
        None => {
            corelens_discover::ssh::open_shell_first_accepted(
                &address,
                &logins,
                options,
                Arc::clone(&store),
                cols.unwrap_or(120),
                rows.unwrap_or(30),
                Some(progress_tx),
            )
            .await
        }
    };
    // The device has answered: the logins are not needed again, and a
    // typed one is overwritten here.
    drop(logins);
    // The sender is dropped with `opened` either way; make sure the forwarder
    // is finished before the session's own events start.
    progress_task.abort();
    // A typed login has no place in the vault, so there is nothing of it to
    // remember for the next job and no saved login whose use to record.
    if let Some(offer) = &offer {
        let chain = &offer.logins;
        let sent = match &opened {
            Ok((_, taken)) => taken + 1,
            Err(SshError::AuthFailed { .. }) if !first_contact => chain.len(),
            Err(_) => 1,
        };
        // What it accepted is the first the next job offers it; one it has
        // stopped accepting is forgotten.
        match &opened {
            Ok((_, taken)) => offer.accepted(&state, *taken, None),
            Err(SshError::AuthFailed { .. }) if !first_contact => offer.refused_all(&state),
            Err(_) => {}
        }
        for (i, (id, _)) in chain.iter().take(sent).enumerate() {
            let what = match (&via, i) {
                (Some(via), 0) => format!("SSH session through {via}"),
                (Some(via), _) => format!("SSH session through {via} (fallback login)"),
                (None, 0) => "SSH session".to_string(),
                (None, _) => "SSH session (fallback login)".to_string(),
            };
            let place = crate::device_port::place(&address, target_port);
            crate::vault_commands::note_use(&state, project.as_deref(), id, &what, &place);
        }
    }
    // Asked about only once the rest were refused.
    let marked = match (&offer, &opened) {
        (Some(offer), Err(SshError::AuthFailed { .. }))
            if in_turn && !marked_too && !first_contact =>
        {
            crate::vault_commands::marked_left_out(&state, &offer.logins)
        }
        _ => Vec::new(),
    };
    drop(offer);
    let (shell, _) = opened.map_err(|e| {
        let refused = matches!(e, SshError::AuthFailed { .. });
        if refused {
            // The key of a host that refused is remembered as any other's.
            crate::discovery::persist_host_keys(&app, &store);
        }
        let said = describe_open(Over::Ssh, &address, via.as_deref(), dialled, e);
        if refused && first_contact {
            format!("{said} Corelens had not connected to it before, so it offered only this login. If this is the right device, connect again and the project's other saved logins are tried too.")
        } else if !marked.is_empty() {
            marked_left(&marked, &said)
        } else {
            said
        }
    })?;
    // A login can wait as long as a push takes to be approved, and closing
    // a project closes the sessions there are, not the one still on its
    // way: it used to land afterwards and stay logged in.
    if left_meanwhile(epoch, crate::commands::project_epoch()) {
        shell.close().await;
        return Err(
            "The project was closed before the login finished, so the session was closed.".into(),
        );
    }
    crate::discovery::persist_host_keys(&app, &store);

    let device = project_device(&state, device_id.as_deref());
    start_session(
        &app,
        &state,
        "ssh",
        Line::Ssh(shell),
        Who { address, device },
        keepalive_seconds,
        keep_awake,
    )
}

/// Opens a telnet session on a device and returns the id of the session.
///
/// For a device that offers nothing better: everything typed, the password
/// among it, crosses the network unencrypted, which is why it is only ever
/// opened when asked for by name. With a saved login, named by its vault id
/// as for SSH, the session logs in with that login alone (another one
/// tried would be one more password sent in the clear) and starts at the
/// device's prompt; with a login typed in the Connect form the same, and
/// nothing of that login is recorded or kept; with none, the device's own
/// questions are on the screen and the person answers them. A password
/// typed with no user name answers a device that asks for a password
/// alone. The session is the terminal's like any
/// other: typed into with `ssh_send`, logged with `ssh_log_start`, kept
/// alive with `ssh_keepalive` and closed with `ssh_close`.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn telnet_open(
    app: AppHandle,
    state: State<'_, AppState>,
    address: String,
    credential_id: Option<String>,
    login: Option<TerminalLogin>,
    port: Option<u16>,
    cols: Option<u32>,
    rows: Option<u32>,
    keepalive_seconds: Option<u64>,
    keep_awake: Option<bool>,
    device_id: Option<String>,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    crate::policy::permit_telnet()?;
    state.limiter.allow(crate::ratelimit::Job::SshSession)?;
    let epoch = crate::commands::project_epoch();
    let project = crate::commands::open_project(&state);
    let address = address.trim().to_string();
    if address.is_empty() {
        return Err("That device has no address to connect to.".into());
    }
    // A device's login, and only that: over telnet a password crosses in
    // clear text, and an SFTP server's or an API's is not the device's.
    // `saved` is the vault id of a saved one, whose use is recorded.
    let (saved, credentials, typed) = match offered(credential_id, login, true, false)? {
        Offered::Saved(id) => {
            if crate::vault_commands::credential_kind(&state, &id)? != "ssh" {
                return Err("That saved login is not a device login, so it is not sent to a device over telnet.".into());
            }
            let credentials = crate::vault_commands::ssh_credentials(&state, &id)?;
            (Some(id), Some(credentials), false)
        }
        Offered::Typed(credentials) => (None, Some(credentials), true),
        Offered::Ask => (None, None, false),
    };
    let _ = app.emit(
        "corelens://ssh",
        SessionEvent::Progress {
            address: address.clone(),
            stage: "connecting".into(),
        },
    );
    let defaults = SshOptions::default();
    let port = crate::device_port::for_page(
        &state,
        device_id.as_deref(),
        &address,
        port,
        crate::device_port::Over::Telnet,
    );
    let how = match &credentials {
        Some(c) if typed => ShellLogin::Typed(c),
        Some(c) => ShellLogin::Saved(c),
        None => ShellLogin::Ask,
    };
    let opened = TelnetShell::open(
        &address,
        port,
        how,
        defaults.connect_timeout,
        // A login over telnet answers in seconds or not at all.
        Duration::from_secs(30),
        cols.unwrap_or(120),
        rows.unwrap_or(30),
    )
    .await;
    // The device has answered: the login is not needed again, and a typed
    // one is overwritten here.
    drop(credentials);
    let place = match port {
        23 => address.clone(),
        port => crate::device_port::place(&address, port),
    };
    if let Some(id) = &saved {
        crate::vault_commands::note_use(&state, project.as_deref(), id, "Telnet session", &place);
    }
    let shell = opened.map_err(|e| describe_open(Over::Telnet, &address, None, port, e))?;
    if left_meanwhile(epoch, crate::commands::project_epoch()) {
        shell.close().await;
        return Err(
            "The project was closed before the login finished, so the session was closed.".into(),
        );
    }
    let device = project_device(&state, device_id.as_deref());
    start_session(
        &app,
        &state,
        "telnet",
        Line::Telnet(shell),
        Who { address, device },
        keepalive_seconds,
        keep_awake,
    )
}

/// Said where a login saved for Windows servers is chosen for an address
/// that is no device of the project.
const SERVER_LOGIN_ELSEWHERE: &str = "That login is saved for Windows servers, so it is sent only to a server drawn in the project: open the session from the server's own Connect menu.";

/// Opens a session on a Windows server of the project, over SSH, and
/// returns the id of the session.
///
/// The server is a device of the open project, signed in to as Ask AI
/// signs in to it: through its own SSH service, with the Windows login
/// saved on the device, or the one saved for Windows servers, once, its
/// host key checked first. No login is typed here, none of a network
/// device is offered, and no other login follows one the server refused.
/// The session is the terminal's like any other SSH session.
#[tauri::command]
pub async fn server_open(
    app: AppHandle,
    state: State<'_, AppState>,
    device_id: String,
    cols: Option<u32>,
    rows: Option<u32>,
    keepalive_seconds: Option<u64>,
    keep_awake: Option<bool>,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    state.limiter.allow(crate::ratelimit::Job::SshSession)?;
    let epoch = crate::commands::project_epoch();
    let project = crate::commands::open_project(&state)
        .ok_or("Open the project the server is drawn in first.")?;
    let server = crate::windows::server_of(&state, &project, &device_id, None)
        .map_err(crate::windows::for_person)?;
    let _ = app.emit(
        "corelens://ssh",
        SessionEvent::Progress {
            address: server.address.clone(),
            stage: "connecting".into(),
        },
    );
    let line = if server.over == crate::windows::way::Over::Ssh {
        crate::windows::shell(
            &state,
            &project,
            &server,
            cols.unwrap_or(120),
            rows.unwrap_or(30),
        )
        .await
        .map(Line::Ssh)
    } else {
        // The remote shell has no console: a line is edited here and sent
        // when Enter is pressed.
        crate::windows::typed(&state, &project, &server)
            .await
            .map(|typed| Line::Windows(Box::new(typed)))
    }
    .map_err(crate::windows::for_person)?;
    if left_meanwhile(epoch, crate::commands::project_epoch()) {
        line.close().await;
        return Err(
            "The project was closed before the login finished, so the session was closed.".into(),
        );
    }
    let device = project_device(&state, Some(&device_id));
    start_session(
        &app,
        &state,
        if matches!(line, Line::Ssh(_)) {
            "ssh"
        } else {
            "windows"
        },
        line,
        Who {
            address: server.address,
            device,
        },
        keepalive_seconds,
        keep_awake,
    )
}

/// A live command line: an SSH shell or a telnet session, read from and
/// typed into the same way.
enum Line {
    Ssh(Shell),
    Telnet(TelnetShell),
    /// PowerShell on a Windows server, over WinRM.
    Windows(Box<corelens_winrm::typed::Typed>),
}

impl Line {
    async fn read(&mut self) -> Option<Vec<u8>> {
        match self {
            Line::Ssh(s) => s.read().await,
            Line::Telnet(t) => t.read().await,
            Line::Windows(w) => w.read().await,
        }
    }

    async fn send(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        match self {
            Line::Ssh(s) => s.send(bytes).await,
            Line::Telnet(t) => t.send(bytes).await,
            // Shown at once and sent a line at a time; a session that has
            // ended says so where it is read.
            Line::Windows(w) => {
                w.send(bytes);
                Ok(())
            }
        }
    }

    /// How much of what was typed the device has not taken yet.
    fn waiting(&self) -> Waiting {
        match self {
            Line::Ssh(s) => s.waiting(),
            Line::Telnet(t) => t.waiting(),
            // Nothing waits here: a line goes when it is complete.
            Line::Windows(_) => Waiting::default(),
        }
    }

    async fn resize(&mut self, cols: u32, rows: u32) -> Result<(), SshError> {
        match self {
            Line::Ssh(s) => s.resize(cols, rows).await,
            Line::Telnet(t) => t.resize(cols, rows).await,
            // The remote shell has no window to be told the size of.
            Line::Windows(_) => Ok(()),
        }
    }

    async fn stay_awake(
        &mut self,
        awake: &mut corelens_discover::awake::KeepAwake,
    ) -> Result<bool, SshError> {
        match self {
            Line::Ssh(s) => s.stay_awake(awake).await,
            Line::Telnet(t) => t.stay_awake(awake).await,
            // It is heard all the time, which is what keeps it up.
            Line::Windows(_) => Ok(true),
        }
    }

    async fn close(self) {
        match self {
            Line::Ssh(s) => s.close().await,
            Line::Telnet(t) => t.close().await,
            Line::Windows(w) => w.close().await,
        }
    }
}

/// Where a session goes: the address dialled, and the project device the
/// engineer opened it from.
struct Who {
    address: String,
    device: Option<SessionDevice>,
}

/// What a session's task runs with.
struct Running {
    id: String,
    instructions: mpsc::Receiver<Instruction>,
    closing: watch::Receiver<bool>,
    /// [`Typed`]'s count of what is on its way here.
    queued: Arc<AtomicUsize>,
    tail: Arc<Mutex<Tail>>,
    every: Option<Duration>,
    awake: corelens_discover::awake::KeepAwake,
    over: Over,
    /// What a line that is lost is called when its end is said.
    ended_at: String,
}

/// Runs an open line until it ends or is told to, and closes it: `say` is
/// given what the window is to know. Answers with why it ended.
async fn run_line(mut shell: Line, with: Running, say: impl Fn(SessionEvent)) -> String {
    let Running {
        id: session_id,
        mut instructions,
        mut closing,
        queued,
        tail,
        mut every,
        mut awake,
        over,
        ended_at,
    } = with;
    // The transcript, when one is asked for: the file it is appended to
    // and the state machine that makes it readable.
    let mut log: Option<(PathBuf, std::fs::File)> = None;
    let mut shaper = SessionLog::new();
    // Never zero: `tokio::time::interval` panics on a zero period, and a
    // keepalive that is switched off is a timer that never fires rather
    // than a branch that is missing.
    let mut ticker = tokio::time::interval(every.unwrap_or(Duration::from_secs(3600)));
    // The first tick of an interval is immediate, which would send a
    // keepalive to a device we have only just finished logging into.
    ticker.tick().await;

    let running = async {
        loop {
            tokio::select! {
                // Bytes from the device go straight to the window.
                chunk = shell.read() => match chunk {
                    Some(bytes) => {
                        awake.saw(&bytes);
                        if let Ok(mut t) = tail.lock() {
                            t.feed(&bytes, now_ms());
                        }
                        if let Some((path, file)) = log.as_mut() {
                            let readable = shaper.feed(&bytes);
                            if !readable.is_empty() {
                                if let Err(e) = file.write_all(&readable) {
                                    say(SessionEvent::Warning {
                                        id: session_id.clone(),
                                        message: plain("a session log could not be written", format!("The session log at {} could not be written: {e}", path.display())),
                                    });
                                    // Stop rather than warn on every chunk. The
                                    // session itself is not in trouble.
                                    log = None;
                                    say(SessionEvent::Logging {
                                        id: session_id.clone(),
                                        path: None,
                                    });
                                }
                            }
                        }
                        say(SessionEvent::Data {
                            id: session_id.clone(),
                            bytes: base64::engine::general_purpose::STANDARD.encode(&bytes),
                        });
                    }
                    None => break "The device closed the session.".to_string(),
                },
                // Still here.
                _ = ticker.tick(), if every.is_some() => {
                    if let Err(e) = shell.stay_awake(&mut awake).await {
                        break describe_end(over, &ended_at, e);
                    }
                    say(SessionEvent::Alive {
                        id: session_id.clone(),
                        at: now_ms(),
                    });
                }
                // Instructions from the window go straight to the device.
                instruction = instructions.recv() => match instruction {
                    None => break CLOSED.to_string(),
                    Some(Instruction::Send(bytes)) => {
                        awake.typed();
                        // Counted by the line from here on.
                        queued.fetch_sub(bytes.len(), Ordering::SeqCst);
                        if let Err(e) = shell.send(&bytes).await {
                            break describe_end(over, &ended_at, e);
                        }
                    }
                    Some(Instruction::Resize(cols, rows)) => {
                        if let Err(e) = shell.resize(cols, rows).await {
                            break describe_end(over, &ended_at, e);
                        }
                    }
                    Some(Instruction::LogTo(path)) => {
                        match open_session_log(&path) {
                            Ok(file) => {
                                end_transcript(&mut log, &mut shaper);
                                shaper = SessionLog::new();
                                let said = path.display().to_string();
                                log = Some((path, file));
                                say(SessionEvent::Logging {
                                    id: session_id.clone(),
                                    path: Some(said),
                                });
                            }
                            Err(e) => {
                                say(SessionEvent::Warning {
                                    id: session_id.clone(),
                                    message: plain("a session log could not be opened", format!("The session log at {} could not be opened: {e}", path.display())),
                                });
                            }
                        }
                    }
                    Some(Instruction::LogStop) => {
                        end_transcript(&mut log, &mut shaper);
                        say(SessionEvent::Logging {
                            id: session_id.clone(),
                            path: None,
                        });
                    }
                    // A serial line's signal; there is none to send here.
                    Some(Instruction::Break) => {}
                    Some(Instruction::Keepalive(next, keep)) => {
                        if let Some(keep) = keep {
                            awake.set_enabled(keep);
                        }
                        every = next.filter(|d| !d.is_zero());
                        ticker = tokio::time::interval(every.unwrap_or(Duration::from_secs(3600)));
                        ticker.tick().await;
                    }
                },
            }
        }
    };
    // Ending it does not wait for what the line is doing: a device that
    // takes nothing more would hold a write, a keepalive or a break
    // until the system gave the connection up.
    let reason = tokio::select! {
        biased;
        _ = closing.wait_for(|c| *c) => CLOSED.to_string(),
        reason = running => reason,
    };
    end_transcript(&mut log, &mut shaper);
    shell.close().await;
    reason
}

/// Registers an open line as a session of the terminal and runs it: bytes
/// from the device to the window, the window's instructions to the device,
/// the keepalive, the transcript and the tail between.
fn start_session(
    app: &AppHandle,
    state: &State<'_, AppState>,
    kind: &str,
    shell: Line,
    who: Who,
    keepalive_seconds: Option<u64>,
    keep_awake: Option<bool>,
) -> CmdResult<String> {
    let id = format!("{kind}-{}", uuid::Uuid::new_v4());
    let (to_device, instructions) = mpsc::channel::<Instruction>(64);
    let emitter = app.clone();
    let session_id = id.clone();
    // The task holds the registry itself rather than reaching back through the
    // app handle: a session whose task has ended must come out of the map, or
    // the next send to it waits forever on a channel nobody is reading.
    let registry = Arc::clone(&state.sessions);
    let tail = Arc::new(Mutex::new(Tail::new()));
    // In the registry before its task runs: the task takes the session out
    // when the line ends, and a line that ended at once, taken out before
    // it was put in, was put in afterwards and listed for ever.
    let project = crate::commands::open_project(state);
    let (close, closing) = watch::channel(false);
    let closer = close.clone();
    let typed = Arc::new(Typed::new(shell.waiting()));
    let said = app.clone();
    let running = Running {
        id: id.clone(),
        instructions,
        closing,
        queued: Arc::clone(&typed.queued),
        tail: Arc::clone(&tail),
        every: keepalive_seconds
            .filter(|s| *s > 0)
            .map(Duration::from_secs),
        // On unless switched off: the device's own idle timer counts only
        // what arrives in the session, which the SSH keepalive is not.
        awake: corelens_discover::awake::KeepAwake::new(keep_awake.unwrap_or(true)),
        over: Over::of(kind),
        ended_at: who.address.clone(),
    };
    if let Err(why) = state.sessions.insert(
        id.clone(),
        Session {
            to_device,
            close,
            typed,
            address: who.address,
            device: who.device,
            tail,
            project,
        },
    ) {
        // Nothing can reach the session, so it is not left logged in.
        tauri::async_runtime::spawn(shell.close());
        return Err(why);
    }
    tauri::async_runtime::spawn(async move {
        let reason = run_line(shell, running, move |event| {
            let _ = said.emit("corelens://ssh", event);
        })
        .await;
        let _ = emitter.emit(
            "corelens://ssh",
            SessionEvent::Closed {
                id: session_id.clone(),
                reason,
            },
        );
        registry.remove(&session_id);
    });

    // The licence may have ended while it was being opened, after the open
    // sessions were ended.
    if let Err(why) = crate::licence::permit(state, crate::licence::Action::Connect) {
        let _ = closer.send(true);
        return Err(why);
    }
    Ok(id)
}

/// The machine's serial ports, the likely console cable first, and the one
/// that would be opened without asking — when exactly one of them is a USB
/// serial adapter.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsolePorts {
    pub ports: Vec<corelens_discover::console::PortInfo>,
    pub chosen: Option<String>,
}

#[tauri::command(async)]
pub fn console_ports() -> CmdResult<ConsolePorts> {
    let ports = corelens_discover::console::ports()
        .map_err(|e| plain("the serial ports could not be listed", e.to_string()))?;
    let chosen = corelens_discover::console::chosen(&ports).map(|p| p.name.clone());
    Ok(ConsolePorts { ports, chosen })
}

/// Opens a serial console and returns the id of its session.
///
/// The session is one of the terminal's own: it is typed into with
/// `ssh_send`, logged with `ssh_log_start`, closed with `ssh_close`, and
/// speaks on the same event. No login is involved and nothing is sent to
/// the device by opening it. `keepalive_seconds` and `keep_awake` are the
/// terminal's: on each tick a bare prompt nobody is typing at gets a space
/// and a backspace, so the device's idle timeout does not log the console
/// out; `ssh_keepalive` changes them on an open console as on a shell.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn console_open(
    app: AppHandle,
    state: State<'_, AppState>,
    port: String,
    baud: Option<u32>,
    data_bits: Option<u8>,
    parity: Option<corelens_discover::console::Parity>,
    stop_bits: Option<u8>,
    flow: Option<corelens_discover::console::FlowControl>,
    device_id: Option<String>,
    keepalive_seconds: Option<u64>,
    keep_awake: Option<bool>,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    use corelens_discover::console::{Console, Settings};
    state.limiter.allow(crate::ratelimit::Job::SshSession)?;
    let port = port.trim().to_string();
    if port.is_empty() {
        return Err("Choose a serial port to open.".into());
    }
    // Only a port the machine lists: the name comes from the page, and a
    // path that is not a serial port is not opened on its say-so.
    let known = corelens_discover::console::ports()
        .map_err(|e| plain("the serial ports could not be listed", e.to_string()))?;
    if !known.iter().any(|p| p.name == port) {
        return Err(format!(
            "{port} is not one of this computer's serial ports. Was the cable unplugged?"
        ));
    }
    let defaults = Settings::default();
    let settings = Settings {
        baud: baud.unwrap_or(defaults.baud),
        data_bits: data_bits.unwrap_or(defaults.data_bits),
        parity: parity.unwrap_or(defaults.parity),
        stop_bits: stop_bits.unwrap_or(defaults.stop_bits),
        flow: flow.unwrap_or(defaults.flow),
    };
    // Opening blocks while the driver sets the line up.
    let opening = port.clone();
    let mut console =
        tauri::async_runtime::spawn_blocking(move || Console::open(&opening, &settings))
            .await
            .map_err(|e| {
                plain(
                    "a serial port could not be opened",
                    format!("{port} could not be opened: {e}"),
                )
            })?
            .map_err(|e| plain("a serial port could not be opened", e.to_string()))?;

    let id = format!("console-{}", uuid::Uuid::new_v4());
    let (to_device, mut instructions) = mpsc::channel::<Instruction>(64);
    let emitter = app.clone();
    let session_id = id.clone();
    let registry = Arc::clone(&state.sessions);
    let tail = Arc::new(Mutex::new(Tail::new()));
    let tail_fed = Arc::clone(&tail);
    let mut every = keepalive_seconds
        .filter(|s| *s > 0)
        .map(Duration::from_secs);
    // A serial line has no connection to keep up, so the tick is only the
    // nudge, and with the nudge off it sends nothing at all.
    let mut awake = corelens_discover::awake::KeepAwake::new(keep_awake.unwrap_or(true));
    // A console's cable goes wherever it was plugged in: the device is the
    // one the engineer opened it from, which an excerpt says.
    let device = project_device(&state, device_id.as_deref());
    let project = crate::commands::open_project(&state);
    let (close, mut closing) = watch::channel(false);
    let closer = close.clone();
    let typed = Arc::new(Typed::new(console.waiting()));
    let queued = Arc::clone(&typed.queued);
    // In the registry before its task runs, as a shell is: a port that
    // fails its first read is taken out by the task, not put in after it.
    if let Err(why) = state.sessions.insert(
        id.clone(),
        Session {
            to_device,
            close,
            typed,
            address: port,
            device,
            tail,
            project,
        },
    ) {
        console.close();
        return Err(why);
    }
    tauri::async_runtime::spawn(async move {
        let mut log: Option<(PathBuf, std::fs::File)> = None;
        let mut shaper = SessionLog::new();
        // As on a shell: never a zero period, and no tick at once.
        let mut ticker = tokio::time::interval(every.unwrap_or(Duration::from_secs(3600)));
        ticker.tick().await;
        let running = async {
            loop {
                tokio::select! {
                    chunk = console.read() => match chunk {
                        Some(Ok(bytes)) => {
                            awake.saw(&bytes);
                            if let Ok(mut t) = tail_fed.lock() {
                                t.feed(&bytes, now_ms());
                            }
                            if let Some((path, file)) = log.as_mut() {
                                let readable = shaper.feed(&bytes);
                                if !readable.is_empty() {
                                    if let Err(e) = file.write_all(&readable) {
                                        let _ = emitter.emit("corelens://ssh", SessionEvent::Warning {
                                            id: session_id.clone(),
                                            message: plain("a session log could not be written", format!("The session log at {} could not be written: {e}", path.display())),
                                        });
                                        log = None;
                                        let _ = emitter.emit("corelens://ssh", SessionEvent::Logging {
                                            id: session_id.clone(),
                                            path: None,
                                        });
                                    }
                                }
                            }
                            let _ = emitter.emit("corelens://ssh", SessionEvent::Data {
                                id: session_id.clone(),
                                bytes: base64::engine::general_purpose::STANDARD.encode(&bytes),
                            });
                        }
                        Some(Err(e)) => break plain("a console session ended", e.to_string()),
                        None => break "The port was closed.".to_string(),
                    },
                    _ = ticker.tick(), if every.is_some() => {
                        match console.stay_awake(&mut awake) {
                            Err(e) => break plain("a console session ended", e.to_string()),
                            Ok(true) => {
                                let _ = emitter.emit("corelens://ssh", SessionEvent::Alive {
                                    id: session_id.clone(),
                                    at: now_ms(),
                                });
                            }
                            Ok(false) => {}
                        }
                    }
                    instruction = instructions.recv() => match instruction {
                        None => break CLOSED.to_string(),
                        Some(Instruction::Send(bytes)) => {
                            awake.typed();
                            // Counted by the line from here on.
                            queued.fetch_sub(bytes.len(), Ordering::SeqCst);
                            if let Err(e) = console.send(&bytes) {
                                break plain("a console session ended", e.to_string());
                            }
                        }
                        Some(Instruction::Break) => {
                            if let Err(e) = console.send_break().await {
                                break plain("a console session ended", e.to_string());
                            }
                        }
                        // A serial line has no window size to be told.
                        Some(Instruction::Resize(..)) => {}
                        Some(Instruction::Keepalive(next, keep)) => {
                            if let Some(keep) = keep {
                                awake.set_enabled(keep);
                            }
                            every = next.filter(|d| !d.is_zero());
                            ticker = tokio::time::interval(every.unwrap_or(Duration::from_secs(3600)));
                            ticker.tick().await;
                        }
                        Some(Instruction::LogTo(path)) => {
                            match open_session_log(&path) {
                                Ok(file) => {
                                    end_transcript(&mut log, &mut shaper);
                                    shaper = SessionLog::new();
                                    let said = path.display().to_string();
                                    log = Some((path, file));
                                    let _ = emitter.emit("corelens://ssh", SessionEvent::Logging {
                                        id: session_id.clone(),
                                        path: Some(said),
                                    });
                                }
                                Err(e) => {
                                    let _ = emitter.emit("corelens://ssh", SessionEvent::Warning {
                                        id: session_id.clone(),
                                        message: plain("a session log could not be opened", format!("The session log at {} could not be opened: {e}", path.display())),
                                    });
                                }
                            }
                        }
                        Some(Instruction::LogStop) => {
                            end_transcript(&mut log, &mut shaper);
                            let _ = emitter.emit("corelens://ssh", SessionEvent::Logging {
                                id: session_id.clone(),
                                path: None,
                            });
                        }
                    },
                }
            }
        };
        // Ending it does not wait for what the line is doing: a device that
        // takes nothing more would hold a write, a keepalive or a break
        // until the system gave the connection up.
        let reason = tokio::select! {
            biased;
            _ = closing.wait_for(|c| *c) => CLOSED.to_string(),
            reason = running => reason,
        };
        end_transcript(&mut log, &mut shaper);
        console.close();
        let _ = emitter.emit(
            "corelens://ssh",
            SessionEvent::Closed {
                id: session_id.clone(),
                reason,
            },
        );
        registry.remove(&session_id);
    });

    // The licence may have ended while it was being opened, after the open
    // sessions were ended.
    if let Err(why) = crate::licence::permit(&state, crate::licence::Action::Connect) {
        let _ = closer.send(true);
        return Err(why);
    }
    Ok(id)
}

/// A break on a console session: what a boot loader waits for. Sent only
/// when asked for, and to a session that is not a console it is nothing.
#[tauri::command]
pub async fn console_break(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    if !id.starts_with("console-") {
        return Err("Only a console session can be sent a break.".into());
    }
    state.sessions.tell(&id, Instruction::Break).await
}

/// Keystrokes, base64 as they came off the terminal.
#[tauri::command]
pub async fn ssh_send(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    bytes: String,
) -> CmdResult<()> {
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(bytes.as_bytes())
        .map_err(|_| "Those keystrokes were not readable.".to_string())?;
    state.sessions.send(&id, decoded).await.map_err(|e| {
        // The window does not wait for a key's answer, so a refusal is said
        // where the session's other warnings are.
        if e.tell {
            let _ = app.emit(
                "corelens://ssh",
                SessionEvent::Warning {
                    id: id.clone(),
                    message: e.why.clone(),
                },
            );
        }
        e.why
    })
}

/// The clipboard's text, for the terminal's right-click paste.
///
/// Read here rather than by the page: a web view lets the page read the
/// clipboard only inside a paste it started itself, and WKWebView refuses a
/// right-click's read outright. The text goes back to the terminal, which
/// types it into the session the way a paste from the keyboard is typed.
/// Nothing is kept and the clipboard is left as it was.
#[tauri::command(async)]
pub fn terminal_clipboard_text() -> CmdResult<String> {
    clipboard_text(|| arboard::Clipboard::new()?.get_text())
}

/// An empty clipboard, or one holding no text (a picture, a file), is
/// nothing to paste; anything else is a clipboard that could not be read.
fn clipboard_text(read: impl FnOnce() -> Result<String, arboard::Error>) -> CmdResult<String> {
    match read() {
        Ok(text) => Ok(text),
        Err(arboard::Error::ContentNotAvailable) => Ok(String::new()),
        Err(e) => Err(format!("The clipboard could not be read: {e}")),
    }
}

/// The terminal changed size, so the device should rewrap its output.
#[tauri::command]
pub async fn ssh_resize(
    state: State<'_, AppState>,
    id: String,
    cols: u32,
    rows: u32,
) -> CmdResult<()> {
    state
        .sessions
        .tell(&id, Instruction::Resize(cols, rows))
        .await
}

/// Ends one session. Closing a tab that has already gone is not an error.
#[tauri::command]
pub async fn ssh_close(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.sessions.close(&id);
    Ok(())
}

/// Starts appending this session's transcript to a file.
///
/// The file goes exactly where a backup of the same device would: the
/// configuration folder the project already points at, one folder per device,
/// named by the same pattern with `session` as the kind, so transcripts and
/// configuration backups live side by side under the same names — and
/// reusing `backup_path_named` means it also inherits the check that a
/// device calling itself `../../etc` cannot write outside the folder.
///
/// One file to a session, named with `began`, the moment the session of the
/// tab began, as a capture is stamped with its run's. Appended, not replaced:
/// a log stopped and started again, and a session opened again in its tab,
/// carry the same moment and go on in the same file, while another session to
/// the device has a file of its own.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn ssh_log_start(
    state: State<'_, AppState>,
    id: String,
    folder: String,
    device: String,
    address: String,
    site: Option<String>,
    pattern: Option<String>,
    began: Option<String>,
) -> CmdResult<String> {
    let folder = folder.trim();
    if folder.is_empty() {
        return Err(
            "No folder for this project's configuration backups has been chosen yet. Choose one on the Backups tab or under Settings → Folders in this project: the session log is written there, beside the device's backups.".into(),
        );
    }
    let path = backup_path_named(
        std::path::Path::new(folder),
        device.trim(),
        address.trim(),
        site.as_deref().unwrap_or("").trim(),
        &log_stamp(began.as_deref(), now_ms()),
        BackupKind::Session,
        pattern.as_deref(),
    )
    .map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            plain(
                "a folder for a session log could not be made",
                format!("Could not make {}: {e}", parent.display()),
            )
        })?;
    }
    let said = path.display().to_string();
    state.sessions.tell(&id, Instruction::LogTo(path)).await?;
    Ok(said)
}

/// A session log is only ever opened for appending. One file to a
/// session (`ssh_log_start`), so one reopened from its tab, or a log
/// stopped and started again, writes on after what is there, never over
/// it.
pub fn open_session_log(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    // A transcript is what a device said: its owner's to read.
    crate::db::owner_only(path);
    Ok(file)
}

/// Ends a transcript. The shaper hands a line over when the line is finished,
/// so what it is still holding (the prompt the session stopped at, a line
/// half typed) is written first: it would otherwise never reach the file.
fn end_transcript(log: &mut Option<(PathBuf, std::fs::File)>, shaper: &mut SessionLog) {
    let rest = shaper.finish();
    if let Some((_, file)) = log.as_mut() {
        if !rest.is_empty() {
            // The file is being closed either way; a failure here has no
            // one left to be told that a warning on the last chunk did not.
            let _ = file.write_all(&rest);
        }
    }
    *log = None;
}

/// Stops writing the transcript. What is already on disk stays.
#[tauri::command]
pub async fn ssh_log_stop(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.sessions.tell(&id, Instruction::LogStop).await
}

/// How often this session tells the device it is still there, or never.
#[tauri::command]
pub async fn ssh_keepalive(
    state: State<'_, AppState>,
    id: String,
    seconds: Option<u64>,
    keep_awake: Option<bool>,
) -> CmdResult<()> {
    let every = seconds.filter(|s| *s > 0).map(Duration::from_secs);
    state
        .sessions
        .tell(&id, Instruction::Keepalive(every, keep_awake))
        .await
}

/// The stamp a session's log is named with: the moment it began, as the
/// window stamps it in this computer's time, or, where the window gives
/// none that is a stamp, `now` in UTC. To the second, as a capture's: the
/// day alone gave every session of the day one file, with a time in its
/// name that was no time.
fn log_stamp(began: Option<&str>, now: u64) -> String {
    if let Some(stamp) = began.filter(|b| corelens_discover::backup::stamp_in(b) == Some(*b)) {
        return stamp.to_string();
    }
    let secs = now / 1000;
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let day = secs % 86_400;
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        day / 3600,
        day / 60 % 60,
        day % 60
    )
}

/// Days since the epoch as a calendar date. Howard Hinnant's `civil_from_days`,
/// which is the standard way to do this without a date library.
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Ends every session. Closing a project must not leave a shell logged in,
/// and must not wait for one either: each is told, and ends by itself.
#[tauri::command]
pub async fn ssh_close_all(state: State<'_, AppState>) -> CmdResult<usize> {
    Ok(state.sessions.close_all())
}

/// Which protocol a session speaks, for what is said when it fails.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Over {
    Ssh,
    Telnet,
}

impl Over {
    fn of(kind: &str) -> Over {
        if kind == "telnet" {
            Over::Telnet
        } else {
            Over::Ssh
        }
    }
    fn name(self) -> &'static str {
        match self {
            Over::Ssh => "SSH",
            Over::Telnet => "Telnet",
        }
    }
}

/// Why a session could not be opened, in plain words with what to try. The
/// kind of failure, with the operating system's error number, goes to the
/// application's log, where a problem report finds it, and not to the
/// person. `via`: the device the session goes through, when it does.
fn describe_open(over: Over, address: &str, via: Option<&str>, port: u16, e: SshError) -> String {
    let said = said_open(over, address, via, port, &e);
    crate::applog::warn(
        "terminal",
        &format!("{} did not open: {}", over.name(), logged(&e)),
    );
    said
}

/// Why an open session ended, in plain words; the kind of failure to the
/// log.
fn describe_end(over: Over, address: &str, e: SshError) -> String {
    let said = said_end(address, &e);
    crate::applog::warn(
        "terminal",
        &format!("{} session ended: {}", over.name(), logged(&e)),
    );
    said
}

/// How a backup, and a capture compared with its device, put a failure to
/// the person: in the terminal's words, with the kind of failure in the
/// application's log.
pub(crate) const BACKUP_WORDS: corelens_discover::capture::FailureWords =
    corelens_discover::capture::FailureWords {
        unreached: |address, port, telnet, e| {
            let over = if telnet { Over::Telnet } else { Over::Ssh };
            crate::applog::warn(
                "backup",
                &format!("{} did not open: {}", over.name(), logged(e)),
            );
            said_open(over, address, None, port, e)
        },
        broken: |address, telnet, e| {
            let over = if telnet { Over::Telnet } else { Over::Ssh };
            crate::applog::warn(
                "backup",
                &format!("{} session ended: {}", over.name(), logged(e)),
            );
            said_end(address, e)
        },
    };

/// A failure as the application's log keeps it: what kind it was and the
/// operating system's error number. Never the device it happened with: no
/// address or name, no key, nothing the device sent but the names of the
/// methods it offers. The log goes into a problem report and a diagnostic
/// bundle, and says what happened, not where.
fn logged(e: &SshError) -> String {
    match e {
        SshError::Connect { source, .. } => format!("no connection: {}", io_logged(source)),
        SshError::ConnectTimeout { timeout, .. } => {
            format!("no answer within {}s", timeout.as_secs())
        }
        SshError::HostKeyChanged(_) => "the host key is not the one remembered".into(),
        SshError::AuthFailed { .. } => "the login was refused".into(),
        SshError::NoPasswordLogin { offered, .. } => {
            format!("no password login is taken (offered: {offered}); none was sent")
        }
        SshError::EnableRefused { .. } => "the enable password was refused".into(),
        SshError::EnableMissing { .. } => {
            "an enable password was asked for and none was given".into()
        }
        SshError::AuthTimeout { timeout, .. } => {
            format!("the login was not completed within {}s", timeout.as_secs())
        }
        SshError::NoPrompt { .. } => "no command prompt came".into(),
        SshError::CommandTimeout { .. } => "a command was not answered".into(),
        SshError::ClosedMidCommand { .. } => "closed while a command was being answered".into(),
        SshError::OutputTooLarge { .. } => "an answer passed the size limit".into(),
        SshError::StillAnswering { .. } => "an earlier command was still being answered".into(),
        SshError::Protocol {
            source: russh::Error::IO(source),
            ..
        } => format!("the connection failed: {}", io_logged(source)),
        SshError::Protocol {
            source: russh::Error::NoCommonAlgo { kind, ours, theirs },
            ..
        } => format!(
            "no {kind:?} method in common; offered here: {}; offered by the device: {}",
            method_names(ours),
            method_names(theirs)
        ),
        SshError::Protocol { source, .. } => format!(
            "protocol: {}",
            crate::applog::without_data(&source.to_string())
        ),
        SshError::Unanswered { what, wait, .. } => {
            format!("{what} was not answered within {}s", wait.as_secs())
        }
        SshError::Hop { .. } => "the way through another device did not land".into(),
        SshError::WindowsHost { .. } => "a Windows computer; no login was sent".into(),
        SshError::ServerHost { .. } => {
            "a server, and Servers is not ticked; no login was sent".into()
        }
        SshError::KeyExchange { again, .. } => format!(
            "the key exchange did not complete{}",
            if *again {
                ", nor without group exchange"
            } else {
                ""
            }
        ),
    }
}

/// The operating system's error for the log: its kind and its number.
/// Its text is left out except to say that a name was not found, because
/// the text of a lookup can carry the name.
fn io_logged(source: &std::io::Error) -> String {
    let kind = if is_lookup(source) {
        "name lookup failed".to_string()
    } else {
        format!("{:?}", source.kind())
    };
    match source.raw_os_error() {
        Some(code) => format!("{kind} (os error {code})"),
        None => kind,
    }
}

/// Method names for the log, as names only: what a device sends in its
/// offer is the device's to choose, so one that holds anything but a
/// method name's own characters is left out, the list is held to a
/// length, and an address among them is masked as in any line.
fn method_names<T: AsRef<str>>(names: &[T]) -> String {
    let clean: Vec<&str> = names
        .iter()
        .take(40)
        .map(|n| n.as_ref())
        .filter(|n| {
            !n.is_empty()
                && n.len() <= 64
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '+'))
        })
        .collect();
    if clean.is_empty() {
        "none".into()
    } else {
        crate::applog::without_data(&clean.join(","))
    }
}

/// The device an error says it happened with.
fn failed_at(e: &SshError) -> Option<&str> {
    match e {
        SshError::Connect { host, .. }
        | SshError::ConnectTimeout { host, .. }
        | SshError::AuthFailed { host }
        | SshError::NoPasswordLogin { host, .. }
        | SshError::AuthTimeout { host, .. }
        | SshError::NoPrompt { host }
        | SshError::Protocol { host, .. }
        | SshError::Unanswered { host, .. }
        | SshError::KeyExchange { host, .. }
        | SshError::WindowsHost { host, .. }
        | SshError::ServerHost { host, .. } => Some(host),
        _ => None,
    }
}

/// The words for a failure to open. A session that goes through another
/// device fails at that device when it is the one the error names: the
/// connection and the logins were that device's to take, and the words
/// name it, not the device the session was for.
fn said_open(over: Over, address: &str, via: Option<&str>, port: u16, e: &SshError) -> String {
    let at_via = via.map(str::trim).filter(|via| {
        !via.eq_ignore_ascii_case(address.trim())
            && failed_at(e).is_some_and(|host| host.trim().eq_ignore_ascii_case(via))
    });
    match at_via {
        Some(via) => format!(
            "The session to {address} goes through {via}, and it stopped there. {}",
            said_open_at(over, via, port, e)
        ),
        None => said_open_at(over, address, port, e),
    }
}

/// The words for a failure to open a session to `address` itself.
fn said_open_at(over: Over, address: &str, port: u16, e: &SshError) -> String {
    let name = over.name();
    match e {
        SshError::Connect { source, port, .. } => io_open(over, address, *port, source),
        SshError::Protocol {
            source: russh::Error::IO(source),
            ..
        } => io_open(over, address, port, source),
        SshError::Protocol {
            source: russh::Error::HUP | russh::Error::Disconnect,
            ..
        } => closed_early(over, address, port),
        SshError::Protocol {
            source:
                russh::Error::ConnectionTimeout
                | russh::Error::Elapsed(_)
                | russh::Error::InactivityTimeout
                | russh::Error::KeepaliveTimeout,
            ..
        }
        | SshError::ConnectTimeout { .. } => format!(
            "Nothing answered at {address} on port {port}. Check the address and the port, that the device is on, and that this computer can reach it (a VPN connected, a route to that network) with no firewall dropping {name} on the way."
        ),
        SshError::Protocol {
            source: russh::Error::NoCommonAlgo { .. },
            ..
        } => {
            let (what, offers) = e.device_offers().unwrap_or(("SSH", Vec::new()));
            let offered = if offers.is_empty() {
                String::new()
            } else {
                format!(
                    " For the {what} the device offers only: {}.",
                    method_names(&offers)
                )
            };
            format!(
                "{address} answers SSH, but it and Corelens have no {what} algorithm in common, so no session could be set up.{offered} Its SSH settings may need a newer method turned on."
            )
        }
        SshError::Protocol { .. } => format!(
            "{address} answered on port {port}, but the {name} session could not be set up. Try again; if it repeats, the application's log has the details for a problem report."
        ),
        SshError::HostKeyChanged(why) => format!(
            "{why}\n\nIf the device was replaced, its old key is cleared under Settings → SSH host keys in this project."
        ),
        SshError::AuthFailed { .. } => format!(
            "{address} refused the login. Check the user name and the password, or choose another saved login."
        ),
        // Already said in plain words, with what to try.
        other => strip_os_code(&other.to_string()),
    }
}

/// The words for an end of a session that was open.
fn said_end(address: &str, e: &SshError) -> String {
    let source = match e {
        SshError::Connect { source, .. } => Some(source),
        SshError::Protocol {
            source: russh::Error::IO(source),
            ..
        } => Some(source),
        _ => None,
    };
    match source.map(|s| s.kind()) {
        Some(
            std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::BrokenPipe
            | std::io::ErrorKind::UnexpectedEof,
        ) => format!("{address} closed the connection."),
        Some(std::io::ErrorKind::TimedOut) => {
            format!("{address} stopped answering, and the connection was given up.")
        }
        Some(
            std::io::ErrorKind::HostUnreachable
            | std::io::ErrorKind::NetworkUnreachable
            | std::io::ErrorKind::NetworkDown,
        ) => format!("The way to {address} was lost: this computer has no route to it any more (a VPN dropped?)."),
        Some(_) => format!("The connection to {address} was lost."),
        None => match e {
            SshError::Protocol {
                source: russh::Error::HUP | russh::Error::Disconnect,
                ..
            } => format!("{address} closed the connection."),
            SshError::Protocol {
                source: russh::Error::KeepaliveTimeout | russh::Error::InactivityTimeout,
                ..
            } => format!("{address} stopped answering, and the connection was given up."),
            SshError::Protocol { .. } => format!("The connection to {address} was lost."),
            other => strip_os_code(&other.to_string()),
        },
    }
}

/// A connection the operating system could not make, or that it saw end
/// during the login.
fn io_open(over: Over, address: &str, port: u16, source: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    let name = over.name();
    if is_lookup(source) {
        return format!(
            "The name {address} is not known to this computer. Check how it is spelled, or use the device's address; a VPN that hands out the network's own name servers may need to be connected."
        );
    }
    match source.kind() {
        ConnectionRefused => match over {
            Over::Ssh => format!(
                "Nothing is listening for SSH at {address} on port {port}: the device turned the connection away. Check the port; the device may offer Telnet only, or SSH may be off or on another port."
            ),
            Over::Telnet => format!(
                "Nothing is listening for Telnet at {address} on port {port}: the device turned the connection away. Check the port; the device may offer SSH only."
            ),
        },
        ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => {
            closed_early(over, address, port)
        }
        TimedOut | WouldBlock => format!(
            "Nothing answered at {address} on port {port}. Check the address and the port, that the device is on, and that this computer can reach it (a VPN connected, a route to that network) with no firewall dropping {name} on the way."
        ),
        HostUnreachable | NetworkUnreachable | NetworkDown => format!(
            "This computer has no route to {address}. Is the VPN connected, and does it reach that network?"
        ),
        AddrNotAvailable | AddrInUse => format!(
            "This computer could not make a connection to {address}: none of its own addresses can be used for it. Check the network connection and try again."
        ),
        PermissionDenied => format!(
            "This computer did not let Corelens connect to {address}: a firewall or security program on it may be blocking {name}."
        ),
        _ => format!(
            "Could not connect to {address} on port {port}. Check the address, the port and the network connection; the application's log has the details."
        ),
    }
}

/// Whether the operating system's error is a name that could not be
/// looked up, which it says only in its text.
fn is_lookup(source: &std::io::Error) -> bool {
    // Windows says it with a number of its own and in its own language.
    if cfg!(windows) && matches!(source.raw_os_error(), Some(11001..=11004)) {
        return true;
    }
    let text = source.to_string().to_lowercase();
    text.contains("lookup")
        || text.contains("resolve")
        || text.contains("name or service")
        || text.contains("no such host")
        || text.contains("nodename")
        || text.contains("no address associated")
}

/// A connection made and then closed by the device before the login was
/// done.
fn closed_early(over: Over, address: &str, port: u16) -> String {
    match over {
        Over::Ssh => format!(
            "{address} took the connection on port {port} and then closed it before the login. A device that offers Telnet only does this to SSH; so do a limit on sessions and a filter that allows only some computers. Try Telnet, or try again in a moment."
        ),
        Over::Telnet => format!(
            "{address} took the connection on port {port} and then closed it before the login. A limit on sessions, or a filter that allows only some computers, does this. Try again in a moment, or try SSH."
        ),
    }
}

/// Text with any "(os error N)" the operating system added taken out.
fn strip_os_code(text: &str) -> String {
    without_os_codes(text).0
}

/// A failure said to the person (a console's, a transcript's), with any
/// error number the operating system added taken out. The number goes to
/// the application's log beside `what`, the kind of thing that failed:
/// the text itself names a folder, a file or a port of this computer, and
/// stays with the person.
fn plain(what: &'static str, raw: String) -> String {
    let (said, codes) = without_os_codes(&raw);
    if let Some(line) = plain_logged(what, &codes) {
        crate::applog::warn("terminal", &line);
    }
    said
}

/// What [`plain`] writes to the log: nothing where the operating system
/// gave no number.
fn plain_logged(what: &str, codes: &[String]) -> Option<String> {
    (!codes.is_empty()).then(|| {
        format!(
            "{what}: {}",
            codes
                .iter()
                .map(|c| format!("os error {c}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

/// An address as a person types it, with the port it may carry:
/// `192.0.2.10`, `192.0.2.10:2222`, `switch.example.net:2222`,
/// `[2001:db8::10]:2222` or a bare IPv6 address, which has no port.
fn address_and_port(text: &str) -> Result<(String, Option<u16>), String> {
    let text = text.trim();
    let port = |p: &str| {
        p.parse::<u16>().ok().filter(|n| *n > 0).ok_or_else(|| {
            format!("{text}: the port after the colon is not a number from 1 to 65535.")
        })
    };
    if let Some(rest) = text.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or_else(|| format!("{text}: the IPv6 address has no closing bracket."))?;
        return match after.strip_prefix(':') {
            Some(p) => Ok((host.to_string(), Some(port(p)?))),
            None if after.is_empty() => Ok((host.to_string(), None)),
            None => Err(format!(
                "{text}: only a port may follow the IPv6 address, after a colon."
            )),
        };
    }
    match text.matches(':').count() {
        1 => {
            let (host, p) = text.split_once(':').unwrap_or((text, ""));
            Ok((host.to_string(), Some(port(p)?)))
        }
        _ => Ok((text.to_string(), None)),
    }
}

// --------------------------------------------------- the tail in memory

/// How many finished lines a session keeps, newest last.
pub const TAIL_LINES: usize = 400;
/// The most text the tail holds, whatever the number of lines: a device that
/// prints very long lines is held to this rather than to 400 of them.
const TAIL_BYTES: usize = 1024 * 1024;
/// The longest excerpt handed out, in characters.
pub const EXCERPT_CHARS: usize = 8_000;

/// The device a session was opened from, as the project's inventory has it.
#[derive(Clone, Debug, Default)]
pub struct SessionDevice {
    /// The device's id in the project.
    pub id: String,
    /// Its name on the diagram.
    pub label: String,
    /// Every name it goes by in the project, to compare a prompt with.
    names: Vec<String>,
    /// Vendor, model and software as the inventory gives them; empty when
    /// it gives none.
    pub platform: String,
}

/// The device of the open project with this id, or none: a session to an
/// address with no device behind it, or one the saved project does not hold.
fn project_device(state: &AppState, device_id: Option<&str>) -> Option<SessionDevice> {
    let id = device_id.map(str::trim).filter(|d| !d.is_empty())?;
    let project = crate::commands::open_project(state)?;
    let package = {
        let conn = state.db.lock().ok()?;
        crate::db::load_project(&conn, &project).ok()??
    };
    let devices = crate::mcp::project::devices(&package.document);
    devices.iter().find(|d| d.id == id).map(session_device)
}

fn session_device(d: &crate::mcp::project::Device) -> SessionDevice {
    let platform = ["vendor", "model", "osVersion"]
        .iter()
        .map(|k| d.field(k).trim())
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let names = ["label", "hostname", "dnsName"]
        .iter()
        .map(|k| d.field(k).trim().to_string())
        .filter(|v| !v.is_empty())
        .collect();
    SessionDevice {
        id: d.id.clone(),
        label: d.label().trim().to_string(),
        names,
        platform,
    }
}

/// One finished line of a session: its number since the session opened,
/// counted from 1, and when it arrived by Corelens's clock.
#[derive(Clone, Debug)]
pub struct TailLine {
    pub number: u64,
    pub at: u64,
    pub text: String,
}

/// The last lines a session sent, as a transcript would write them.
pub struct Tail {
    shaper: SessionLog,
    /// What the shaper has handed over of a line not yet ended.
    partial: Vec<u8>,
    lines: VecDeque<TailLine>,
    bytes: usize,
    next: u64,
}

impl Default for Tail {
    fn default() -> Self {
        Tail::new()
    }
}

impl Tail {
    pub fn new() -> Tail {
        Tail {
            shaper: SessionLog::new(),
            partial: Vec::new(),
            lines: VecDeque::new(),
            bytes: 0,
            next: 1,
        }
    }

    /// Bytes from the device, as they arrived at `at`.
    pub fn feed(&mut self, bytes: &[u8], at: u64) {
        for b in self.shaper.feed(bytes) {
            if b == b'\n' {
                self.end_line(at);
            } else {
                self.partial.push(b);
                // The shaper hands over a line that never ends once it is
                // long enough; it is kept as a line of its own.
                if self.partial.len() >= 64 * 1024 {
                    self.end_line(at);
                }
            }
        }
    }

    fn end_line(&mut self, at: u64) {
        let text = String::from_utf8_lossy(&std::mem::take(&mut self.partial)).into_owned();
        self.bytes += text.len();
        self.lines.push_back(TailLine {
            number: self.next,
            at,
            text,
        });
        self.next += 1;
        while self.lines.len() > TAIL_LINES || (self.bytes > TAIL_BYTES && self.lines.len() > 1) {
            if let Some(gone) = self.lines.pop_front() {
                self.bytes -= gone.text.len();
            }
        }
    }

    /// The first and last line numbers held, when any is.
    pub fn span(&self) -> Option<(u64, u64)> {
        Some((self.lines.front()?.number, self.lines.back()?.number))
    }

    /// The lines held between two line numbers, both included; either left
    /// out means the first or the last held.
    pub fn lines(&self, from: Option<u64>, to: Option<u64>) -> CmdResult<Vec<TailLine>> {
        let (from, to) = self.range(from, to)?;
        Ok(self
            .lines
            .iter()
            .filter(|l| l.number >= from && l.number <= to)
            .cloned()
            .collect())
    }

    /// The first and last line numbers asked for, either left out meaning
    /// the first or the last held, refused where no line between them is
    /// held.
    pub fn range(&self, from: Option<u64>, to: Option<u64>) -> CmdResult<(u64, u64)> {
        let Some((first, last)) = self.span() else {
            return Err("The session has not sent a whole line yet.".into());
        };
        let from = from.unwrap_or(first);
        let to = to.unwrap_or(last);
        if from > to {
            return Err(format!("Line {from} comes after line {to}."));
        }
        if !self
            .lines
            .iter()
            .any(|l| l.number >= from && l.number <= to)
        {
            return Err(format!(
                "Lines {from}–{to} are not held. A session keeps its last {TAIL_LINES} lines, which are now lines {first}–{last}."
            ));
        }
        Ok((from, to))
    }
}

/// What an excerpt is made from: a session's address and device, every
/// line its tail holds, and the first and last line asked for.
struct TailSnapshot {
    address: String,
    device: Option<SessionDevice>,
    held: Vec<TailLine>,
    from: u64,
    to: u64,
}

/// A part of a session's output, cleaned of secrets, with where it came from.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Excerpt {
    pub session_id: String,
    /// The project device the session was opened from.
    pub device_id: Option<String>,
    pub device: Option<String>,
    /// Which device it is was said by the engineer opening it, not checked.
    pub identity: &'static str,
    pub address: String,
    pub platform: Option<String>,
    /// Where the platform comes from.
    pub platform_source: Option<&'static str>,
    pub from_line: u64,
    pub to_line: u64,
    /// When the first and the last line arrived, in milliseconds since the
    /// epoch by Corelens's clock.
    pub first_at: u64,
    pub last_at: u64,
    /// The excerpt's provenance in a sentence or two.
    pub header: String,
    /// The lines, or nothing when they were withheld.
    pub text: Option<String>,
    /// Why the lines were withheld.
    pub withheld: Option<String>,
    /// Older lines were left out to keep the excerpt to [`EXCERPT_CHARS`].
    pub truncated: bool,
    pub warnings: Vec<String>,
}

const AS_OPENED: &str = "as opened by the engineer";
const FROM_INVENTORY: &str = "the project inventory";
const EXCERPT_WITHHELD: &str = "These lines were withheld: after removing passwords, keys and community strings they still \
looked as if they held one. Choose fewer lines, or lines that do not show a configuration's secrets.";

/// What is said of lines left out because what they are the end of has gone.
const EXCERPT_GONE: &str = "they are the end of a configuration block or a key whose beginning the session no longer holds, \
so whether they hold a secret cannot be told";

/// A prompt at the start of a line: `SW1#`, `SW1(config-if)#`, `user@host> `,
/// `FGT-01 (root) # `, `admin@fw-01:~$ `, `RP/0/RSP0/CPU0:XR-1#`, and the
/// bracketed ones: Huawei's and Comware's system view `[~HUAWEI]`,
/// `[HUAWEI-aaa]`, `[H3C]`, RouterOS's `[admin@MikroTik] > ` and a shell's
/// `[user@host ~]$ `.
fn prompt_re() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"^(?:\[[~*]{0,2}[A-Za-z0-9][\w.@:/~+-]{0,62}(?: [^\[\]\s]{1,40})?\] ?(?:[#>$%] ?)?|[A-Za-z0-9][\w.@:/~+-]{0,62}(?:\([^()\s]{1,40}\))?(?: \([^()]{1,30}\))? ?[#>$%] ?)",
        )
        .expect("a fixed regex")
    })
}

/// A line split into the prompt it starts with, if any, and the rest.
fn split_prompt(line: &str) -> (&str, &str) {
    match prompt_re().find(line) {
        Some(m) => line.split_at(m.end()),
        None => ("", line),
    }
}

/// The hostname a prompt shows, where it plausibly is one, and whether a
/// view may follow it after a dash, as in Huawei's `[~CORE-1-aaa]`.
///
/// A bracket with neither Huawei's commit mark nor a user in it names
/// nobody: `[OK]` and a log's `[INFO]` look the same as Comware's `[H3C]`.
fn prompt_host(prompt: &str) -> Option<(String, bool)> {
    let p = prompt.trim_end();
    let named = |h: &str| h.chars().any(|c| c.is_ascii_alphabetic());
    if let Some(inner) = p.strip_prefix('[') {
        let (inner, _) = inner.split_once(']')?;
        let host = inner.trim_start_matches(['~', '*']);
        if host.len() < inner.len() {
            return named(host).then(|| (host.to_string(), true));
        }
        let (_, host) = inner.split_once('@')?;
        let host = host.split([' ', ':']).next().unwrap_or("");
        return named(host).then(|| (host.to_string(), false));
    }
    if !p.ends_with(['#', '>', '$']) {
        return None;
    }
    let host = crate::mcp::project::hostname_from_prompt(p);
    named(&host).then_some((host, false))
}

fn same_host(a: &str, b: &str) -> bool {
    let short = |s: &str| s.split('.').next().unwrap_or(s).to_lowercase();
    a.eq_ignore_ascii_case(b) || short(a) == short(b)
}

/// `2026-12-03 09:14:02 UTC`.
fn clock(ms: u64) -> String {
    let secs = ms / 1000;
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let s = secs % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// `name` is the host itself or, where a view may follow, the host and a
/// view after a dash.
fn is_named(name: &str, host: &str, viewed: bool) -> bool {
    same_host(name, host)
        || (viewed
            && host.len() > name.len() + 1
            && host.is_char_boundary(name.len() + 1)
            && host[..name.len() + 1].eq_ignore_ascii_case(&format!("{name}-")))
}

/// How many of the oldest lines held are the end of something whose
/// beginning the tail no longer holds, and so cannot be told clean: the
/// inside of a FortiOS block up to the `end` that closes one whose `config`
/// line has gone, and the body of a private key whose first and last lines
/// have both gone. Only lines before the first prompt are output whose
/// command has gone.
fn orphaned_lead(prompts: &[&str], rests: &[&str]) -> usize {
    let lead = prompts
        .iter()
        .position(|p| prompt_host(p).is_some())
        .unwrap_or(prompts.len());
    let mut cut = 0;
    let mut depth = 0usize;
    for (i, rest) in rests[..lead].iter().enumerate() {
        let words = rest.trim();
        if words.starts_with("config ") {
            depth += 1;
        } else if words == "end" {
            if depth == 0 {
                cut = i + 1;
            } else {
                depth -= 1;
            }
        }
    }
    let base64 = |s: &str, min: usize| {
        s.trim().len() >= min
            && s.trim()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    };
    let body = if rests.first().is_some_and(|r| base64(r, 40)) {
        rests[..lead].iter().take_while(|r| base64(r, 16)).count()
    } else {
        0
    };
    cut.max(body)
}

/// The excerpt of the lines `from` to `to` of those held: each line's
/// prompt kept, the rest cleaned as a configuration is, the whole then
/// through the gate that knows the vault's secrets, and the newest lines
/// kept within [`EXCERPT_CHARS`].
///
/// Everything held is cleaned before the lines are cut out of it, since a
/// secret can be known only from a line above them: the heading of
/// FortiOS's community block, the first line of a private key. Where that
/// line has gone from the tail, the lines it would have explained are left
/// out.
pub fn excerpt_of(
    session_id: &str,
    address: &str,
    device: Option<&SessionDevice>,
    held: &[TailLine],
    from: u64,
    to: u64,
    secrets: &redact::Secrets,
) -> Excerpt {
    // The rules that know a secret by its keyword begin at the start of a
    // line, where a prompt stands on a typed line; they are given the line
    // without it.
    let (prompts, rests): (Vec<&str>, Vec<&str>) =
        held.iter().map(|l| split_prompt(&l.text)).unzip();
    // The saved values are taken out with the shapes, from the whole text: a
    // shape removed first can leave the rest of a value behind.
    let cleaned = redact::without_secrets(&rests.join("\n"), secrets);
    let cleaned: Vec<&str> = cleaned.split('\n').collect();
    let orphaned = if held.first().is_some_and(|l| l.number > 1) {
        orphaned_lead(&prompts, &rests)
    } else {
        0
    };
    let asked: Vec<usize> = (0..held.len())
        .filter(|&i| (from..=to).contains(&held[i].number))
        .collect();
    let (gone, quoted): (Vec<usize>, Vec<usize>) =
        asked.iter().copied().partition(|&i| i < orphaned);
    let lines: Vec<&TailLine> = quoted.iter().map(|&i| &held[i]).collect();
    let gated = if cleaned.len() == held.len() && !quoted.is_empty() {
        let joined: Vec<String> = quoted
            .iter()
            .map(|&i| format!("{}{}", prompts[i], cleaned[i]))
            .collect();
        // A line more or fewer would put text beside the wrong line number.
        redact::gate(&joined.join("\n"), secrets)
            .ok()
            .filter(|t| t.split('\n').count() == quoted.len())
    } else {
        None
    };

    // The newest lines that fit.
    let mut kept: Vec<(&TailLine, String)> = Vec::new();
    let mut truncated = false;
    if let Some(text) = &gated {
        let mut room = EXCERPT_CHARS;
        let texts: Vec<&str> = text.split('\n').collect();
        for (&line, text) in lines.iter().zip(texts).rev() {
            let n = text.chars().count() + usize::from(!kept.is_empty());
            if n > room {
                truncated = true;
                if kept.is_empty() {
                    let skip = text.chars().count() - room;
                    kept.push((line, text.chars().skip(skip).collect()));
                }
                break;
            }
            room -= n;
            kept.push((line, text.to_string()));
        }
        kept.reverse();
    }
    let shown: Vec<&TailLine> = if !kept.is_empty() {
        kept.iter().map(|(l, _)| *l).collect()
    } else if !lines.is_empty() {
        lines.clone()
    } else {
        asked.iter().map(|&i| &held[i]).collect()
    };
    let (first, last) = (shown.first().copied(), shown.last().copied());
    let (from_line, first_at) = first.map(|l| (l.number, l.at)).unwrap_or_default();
    let (to_line, last_at) = last.map(|l| (l.number, l.at)).unwrap_or_default();

    // What the project says of the device is handed out beside the header,
    // so it is cleaned as the header is: a vault value can have been typed
    // into a label.
    let clean = |s: &str| redact::gate(s, secrets).unwrap_or_else(|_| redact::MARK.to_string());
    let label = device.map(|d| clean(&d.label));
    let platform = device
        .map(|d| d.platform.as_str())
        .filter(|p| !p.is_empty())
        .map(clean);
    let address = clean(address);

    let mut warnings = Vec::new();
    if !gone.is_empty() && !kept.is_empty() {
        let (a, b) = (held[gone[0]].number, held[gone[gone.len() - 1]].number);
        warnings.push(format!("Lines {a}–{b} were left out: {EXCERPT_GONE}."));
    }
    if let (Some(d), Some(label)) = (device, &label) {
        let mut seen: Vec<String> = Vec::new();
        for l in &shown {
            if let Some((host, viewed)) = prompt_host(split_prompt(&l.text).0) {
                if !d.names.iter().any(|n| is_named(n, &host, viewed))
                    && !seen.iter().any(|s| s.eq_ignore_ascii_case(&host))
                {
                    seen.push(host);
                }
            }
        }
        for host in seen {
            let said = format!("The prompt shows {host}, but this session was opened from {label} in the project. These lines may be from another device.");
            warnings.push(
                redact::gate(&said, secrets)
                    .unwrap_or_else(|_| format!("The prompt shows a host other than {label}, the device this session was opened from in the project.")),
            );
        }
    }

    let who = match &label {
        Some(label) => {
            let platform = match &platform {
                Some(p) => format!("{p}, from the project inventory"),
                None => "no platform in the project inventory".to_string(),
            };
            format!("Terminal output from {label} ({platform}), {AS_OPENED}, at {address}")
        }
        None => format!("Terminal output from a session to {address}, which was not opened from a device of the project"),
    };
    let header = format!(
        "{who}: lines {from_line}–{to_line}, which arrived between {} and {} by Corelens's clock.",
        clock(first_at),
        clock(last_at)
    );
    let header = redact::gate(&header, secrets)
        .unwrap_or_else(|_| format!("Terminal output: lines {from_line}–{to_line}."));

    let text = (!kept.is_empty()).then(|| {
        kept.iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    });
    let withheld = match (&text, quoted.is_empty()) {
        (Some(_), _) => None,
        (None, true) => Some(format!(
            "These lines were withheld: {EXCERPT_GONE}. Choose later lines."
        )),
        (None, false) => Some(EXCERPT_WITHHELD.to_string()),
    };
    Excerpt {
        session_id: session_id.to_string(),
        device_id: device.map(|d| d.id.clone()),
        device: label,
        identity: AS_OPENED,
        address,
        platform_source: platform.as_ref().map(|_| FROM_INVENTORY),
        platform,
        from_line,
        to_line,
        first_at,
        last_at,
        header,
        withheld,
        text,
        truncated,
        warnings,
    }
}

/// Lines of a session's output between two line numbers, cleaned of secrets
/// and stamped with the device, its address and platform, and when the
/// lines arrived.
///
/// Only line numbers into what the session holds are taken, never text from
/// the page: what is quoted is what the device sent. Left out, `from_line`
/// is the oldest line held and `to_line` the newest.
#[tauri::command(async)]
pub fn terminal_excerpt(
    state: State<'_, AppState>,
    id: String,
    from_line: Option<u64>,
    to_line: Option<u64>,
) -> CmdResult<Excerpt> {
    let project = crate::commands::open_project(&state);
    excerpt_for(&state, project.as_deref(), &id, from_line, to_line)
}

/// What [`terminal_excerpt`] hands out, for Rust's own use: the copilot
/// rebuilds the lines a question is about from this, never from the page.
pub(crate) fn excerpt_for(
    state: &AppState,
    project: Option<&str>,
    id: &str,
    from_line: Option<u64>,
    to_line: Option<u64>,
) -> CmdResult<Excerpt> {
    let snap = state.sessions.snapshot(project, id, from_line, to_line)?;
    let secrets = crate::mcp::vault_secrets(state);
    Ok(excerpt_of(
        id,
        &snap.address,
        snap.device.as_ref(),
        &snap.held,
        snap.from,
        snap.to,
        &secrets,
    ))
}

#[cfg(test)]
impl Sessions {
    /// A session opened in `project` that holds `text` as a device sent
    /// it, with nothing behind it, opened from `device` (its id, name and
    /// platform) where one is given.
    pub(crate) fn hold_for_test(
        &self,
        project: &str,
        id: &str,
        address: &str,
        device: Option<(&str, &str, &str)>,
        text: &str,
    ) {
        let (to_device, _) = mpsc::channel(1);
        let mut tail = Tail::new();
        tail.feed(text.as_bytes(), 1_764_752_042_000);
        let device = device.map(|(id, label, platform)| SessionDevice {
            id: id.into(),
            label: label.into(),
            names: vec![label.into()],
            platform: platform.into(),
        });
        self.insert(
            id.to_string(),
            Session {
                to_device,
                close: watch::channel(false).0,
                typed: Arc::new(Typed::new(Waiting::default())),
                address: address.into(),
                device,
                tail: Arc::new(Mutex::new(tail)),
                project: Some(project.into()),
            },
        )
        .unwrap();
    }
}

// ----------------------------------------------- somebody else's terminal

/// The default command for opening a session in whatever the machine already
/// has, when nothing has been configured.
///
/// `{user}`, `{host}` and `{port}` are filled in. These are the clients people
/// actually have: PuTTY on Windows, the `ssh://` handler on macOS — which is
/// Terminal unless something else has claimed it — and the desktop's own
/// terminal on Linux, which `x-terminal-emulator` is the Debian answer to.
pub fn default_external_command() -> &'static str {
    if cfg!(target_os = "windows") {
        "putty -ssh {user}@{host} -P {port}"
    } else if cfg!(target_os = "macos") {
        "open ssh://{user}@{host}:{port}"
    } else {
        "x-terminal-emulator -e ssh -p {port} {user}@{host}"
    }
}

/// Splits a command template into a program and its arguments.
///
/// **There is no shell here, and that is the whole design.** The template is
/// split first and the host, user and port are substituted into the pieces
/// afterwards, so a device that calls itself `; rm -rf ~` can only ever end up
/// as one argument to PuTTY. Double quotes group a piece that contains spaces,
/// which is what a Windows path needs.
pub fn split_command(template: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    for ch in template.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

/// Whether the project a login was begun in (`began`) is no longer the one
/// that is open (`now`): the count moves each time the open project does.
fn left_meanwhile(began: u64, now: u64) -> bool {
    began != now
}

/// The exact argument list to run, with the device's details filled in.
///
/// Pure, so what would be executed is testable without executing it.
pub fn argv_for(template: &str, user: &str, host: &str, port: u16) -> Result<Vec<String>, String> {
    let pieces = split_command(template);
    if pieces.is_empty() {
        return Err("The external terminal command is empty.".into());
    }
    let port = port.to_string();
    // With no name to give, the host is asked for alone: `ssh @host` is not
    // a destination a client takes, and the client asks for the name
    // itself. A device that takes the project's login has none of its own.
    let nameless = user.trim().is_empty();
    let filled: Vec<String> = pieces
        .into_iter()
        .map(|p| {
            let p = if nameless {
                p.replace("{user}@", "")
            } else {
                p
            };
            p.replace("{user}", user.trim())
                .replace("{host}", host)
                .replace("{port}", &port)
        })
        .collect();
    Ok(filled)
}

/// Why this address or user name is not handed to another program, or
/// `None`. Both come from the project, which may be somebody else's file:
/// one that begins with `-` would be read by the client as an option, and an
/// option can name a program to run.
fn not_handed_over(user: &str, host: &str) -> Option<String> {
    let unfit = |v: &str| v.starts_with('-') || v.chars().any(char::is_control);
    let shell = |c: char| c.is_whitespace() || "\"'`$;|&<>".contains(c);
    let what = if unfit(host.trim()) || host.trim().contains(shell) {
        "address"
    } else if unfit(user.trim()) {
        "user name"
    } else {
        return None;
    };
    Some(format!("The external terminal was not started: this device's {what} is not one that can be handed to another program."))
}

/// Hands the connection to the terminal the machine already has.
///
/// **The password does not go with it, and it is not an oversight.** PuTTY's
/// `-pw` and every equivalent put the password on a command line, where any
/// other account on the machine can read it straight out of the process list —
/// which is the opposite of there being a vault at all. The username
/// and the address go; the client asks for the rest. Corelens knows nothing
/// about the session after this: no log, no colouring, no keepalive. Those are
/// what the panel is for.
#[tauri::command(async)]
pub fn ssh_external(
    state: State<'_, AppState>,
    address: String,
    username: String,
    port: Option<u16>,
    command: Option<String>,
) -> CmdResult<Vec<String>> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    state.limiter.allow(crate::ratelimit::Job::SshSession)?;
    let address = address.trim();
    if address.is_empty() {
        return Err("That device has no address to connect to.".into());
    }
    let configured = command.unwrap_or_default();
    let template = match configured.trim() {
        "" => default_external_command(),
        t => t,
    };
    let port =
        crate::device_port::for_page(&state, None, address, port, crate::device_port::Over::Ssh);
    if let Some(why) = not_handed_over(&username, address) {
        return Err(why);
    }
    let argv = argv_for(template, username.trim(), address, port)?;
    let (program, args) = argv
        .split_first()
        .expect("argv_for refuses an empty template");

    std::process::Command::new(program)
        .args(args)
        .spawn()
        .map_err(|e| {
            plain("the external terminal program could not be started", format!("Could not start {program}: {e}. Set the external terminal command in Settings if it lives somewhere else."))
        })?;
    Ok(argv.clone())
}

#[cfg(test)]
mod tests {
    use super::civil_from_days;

    use super::{address_and_port, argv_for, split_command};

    #[test]
    fn a_login_test_takes_an_address_with_or_without_its_port() {
        let ok = |t: &str| address_and_port(t).unwrap();
        assert_eq!(ok("192.0.2.10"), ("192.0.2.10".to_string(), None));
        assert_eq!(
            ok(" 192.0.2.10:2223 "),
            ("192.0.2.10".to_string(), Some(2223))
        );
        assert_eq!(
            ok("switch.example.net:2222"),
            ("switch.example.net".to_string(), Some(2222))
        );
        assert_eq!(
            ok("[2001:db8::10]:2222"),
            ("2001:db8::10".to_string(), Some(2222))
        );
        assert_eq!(ok("[2001:db8::10]"), ("2001:db8::10".to_string(), None));
        assert_eq!(ok("2001:db8::10"), ("2001:db8::10".to_string(), None));
        for bad in [
            "192.0.2.10:",
            "192.0.2.10:ssh",
            "192.0.2.10:70000",
            "192.0.2.10:0",
            "[2001:db8::10",
            "[2001:db8::10]x",
        ] {
            let said = address_and_port(bad).unwrap_err();
            assert!(said.starts_with(bad.trim()), "{bad}: {said}");
        }
    }

    #[test]
    fn no_algorithm_in_common_names_what_the_device_offers() {
        use super::{said_open, Over};
        use corelens_discover::ssh::SshError;
        let said = said_open(
            Over::Ssh,
            "192.0.2.7",
            None,
            22,
            &SshError::Protocol {
                host: "192.0.2.7".into(),
                source: russh::Error::NoCommonAlgo {
                    kind: russh::AlgorithmKind::Kex,
                    ours: vec!["curve25519-sha256".into()],
                    theirs: vec![
                        "diffie-hellman-group1-sha1".into(),
                        "kex-strict-s-v00@openssh.com".into(),
                    ],
                },
            },
        );
        assert!(
            said.contains("192.0.2.7")
                && said.contains("key exchange")
                && said.contains("diffie-hellman-group1-sha1"),
            "{said}"
        );
        assert!(
            !said.contains("broke off") && !said.contains("kex-strict"),
            "{said}"
        );
    }

    #[test]
    fn a_hostile_device_name_can_only_ever_be_one_argument() {
        // No shell runs this, so the worst a name can do is be a bad argument.
        let argv = argv_for(
            "putty -ssh {user}@{host} -P {port}",
            "ops",
            "; rm -rf ~",
            22,
        )
        .unwrap();
        assert_eq!(argv, ["putty", "-ssh", "ops@; rm -rf ~", "-P", "22"]);
    }

    #[test]
    fn a_quoted_windows_path_stays_one_piece() {
        assert_eq!(
            split_command("\"C:\\Program Files\\PuTTY\\putty.exe\" -ssh {host}"),
            ["C:\\Program Files\\PuTTY\\putty.exe", "-ssh", "{host}"]
        );
    }

    /// A device that takes the project's login has no user name of its own
    /// to give. The command was filled in with nothing where the name goes,
    /// and `ssh @host` is not a destination OpenSSH takes: the terminal
    /// opened and closed, and the status line said it had opened.
    #[test]
    fn with_no_user_name_the_command_asks_for_the_host_alone() {
        let argv = argv_for(
            "x-terminal-emulator -e ssh -p {port} {user}@{host}",
            "",
            "192.0.2.10",
            22,
        )
        .unwrap();
        assert_eq!(
            argv,
            ["x-terminal-emulator", "-e", "ssh", "-p", "22", "192.0.2.10"]
        );
        assert_eq!(
            argv_for("open ssh://{user}@{host}:{port}", "", "192.0.2.10", 22).unwrap(),
            ["open", "ssh://192.0.2.10:22"]
        );
        assert_eq!(
            argv_for("putty -ssh {user}@{host} -P {port}", "  ", "192.0.2.10", 22).unwrap(),
            ["putty", "-ssh", "192.0.2.10", "-P", "22"]
        );
        // With a name, as it always was.
        assert_eq!(
            argv_for("ssh -p {port} {user}@{host}", "netops", "192.0.2.10", 22).unwrap(),
            ["ssh", "-p", "22", "netops@192.0.2.10"]
        );
    }

    #[test]
    fn an_empty_command_is_refused_rather_than_run() {
        assert!(argv_for("   ", "ops", "192.0.2.10", 22).is_err());
        // An address or a name that the client would read as an option.
        for host in [
            "-oProxyCommand=fake",
            "-oProxyCommand=touch fake",
            "a b",
            "a\nb",
        ] {
            assert!(super::not_handed_over("", host).is_some(), "{host:?}");
        }
        assert!(super::not_handed_over("-oProxyCommand=fake", "192.0.2.10").is_some());
        assert!(super::not_handed_over("EXAMPLE\\ops", "fe80::1%eth0").is_none());
    }

    #[test]
    fn every_placeholder_is_filled_in_including_repeats() {
        let argv = argv_for("t -e ssh {host} {host}:{port}", "", "192.0.2.10", 2222).unwrap();
        assert_eq!(argv, ["t", "-e", "ssh", "192.0.2.10", "192.0.2.10:2222"]);
    }

    #[test]
    fn a_day_number_becomes_the_date_that_names_the_log() {
        // The epoch, a leap day, and a date after one, which is where a
        // hand-rolled calendar goes wrong if it is going to.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(19_783), (2024, 3, 1));
        assert_eq!(civil_from_days(20_715), (2026, 9, 19));
    }
}

// ------------------------------------------------ does this login work

/// What happened when a saved credential was tried against one device.
///
/// Three outcomes and not two, because they are three different problems with
/// three different fixes: the device never answered, it answered and refused
/// the credential, or it let us in. Collapsing the first two into "failed" is
/// what makes a bad password and an unreachable host look the same, which is
/// most of why "is this password right" is hard to answer today.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialTest {
    /// `reached`, `refused` or `unreachable`.
    pub outcome: String,
    /// What to tell the operator, in one sentence.
    pub detail: String,
    /// How long it took, so a slow success reads as slow rather than broken.
    pub millis: u64,
}

/// Tries a saved credential against one device and says what happened.
///
/// It opens a shell and closes it again immediately — nothing is typed, no
/// command is run, and no transcript is written. The point is the handshake
/// and the authentication, which is the part that is in doubt.
#[tauri::command]
pub async fn ssh_test_credential(
    app: AppHandle,
    state: State<'_, AppState>,
    address: String,
    credential_id: String,
    port: Option<u16>,
) -> CmdResult<CredentialTest> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    state.limiter.allow(crate::ratelimit::Job::CredentialTest)?;
    if address.trim().is_empty() {
        return Err("Give an address to test the login against.".into());
    }
    // A port typed with the address is the one tested; one given beside it
    // is used where the address carries none.
    let (address, typed_port) = address_and_port(&address)?;
    let port = typed_port.or(port);
    let credentials = crate::vault_commands::ssh_credentials(&state, &credential_id)?;
    let options = crate::device_port::ssh_options(crate::device_port::for_page(
        &state,
        None,
        &address,
        port,
        crate::device_port::Over::Ssh,
    ));
    let place = crate::device_port::place(&address, options.port);
    crate::device_ledger::device_action(&state, "Credential test", &place, Some(&credential_id))?;
    crate::vault_commands::note_use(&state, None, &credential_id, "Credential test", &place);
    let store = crate::discovery::load_host_keys(&state)?;
    let dialled = options.port;

    let started = std::time::Instant::now();
    let outcome = Shell::open(
        &address,
        &credentials,
        options,
        Arc::clone(&store),
        80,
        24,
        None,
    )
    .await;
    let millis = started.elapsed().as_millis() as u64;
    crate::discovery::persist_host_keys(&app, &store);

    Ok(match outcome {
        Ok(shell) => {
            shell.close().await;
            CredentialTest {
                outcome: "reached".into(),
                detail: format!("{address} accepted this login."),
                millis,
            }
        }
        // The device answered and said no. That is a credential problem.
        Err(e @ SshError::AuthFailed { .. }) | Err(e @ SshError::AuthTimeout { .. }) => {
            CredentialTest {
                outcome: "refused".into(),
                detail: describe_open(Over::Ssh, &address, None, dialled, e),
                millis,
            }
        }
        // Everything else is about getting there at all — the host key, the
        // timeout, the network. The login was never tested.
        Err(e) => CredentialTest {
            outcome: "unreachable".into(),
            detail: format!(
                "{} The login itself was not tested.",
                describe_open(Over::Ssh, &address, None, dialled, e)
            ),
            millis,
        },
    })
}

#[cfg(test)]
mod session_log_tests {
    use std::io::Write;

    /// The line a session stops on has no ending, and the shaper hands a
    /// line over only when it has one: without this the prompt, or a
    /// command typed and not yet entered, never reached the file.
    #[test]
    fn what_a_transcript_was_still_holding_is_written_when_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("20260928-session-EXAMPLE-SW.txt");
        let mut log = Some((path.clone(), super::open_session_log(&path).unwrap()));
        let mut shaper = super::SessionLog::new();
        let said = shaper.feed(b"Example OS\r\nEXAMPLE-SW#show verx");
        log.as_mut().unwrap().1.write_all(&said).unwrap();
        // The correction arrives in a later piece, as it does when typed.
        let said = shaper.feed(b"\x08 \x08sion");
        log.as_mut().unwrap().1.write_all(&said).unwrap();
        super::end_transcript(&mut log, &mut shaper);
        assert!(log.is_none());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "Example OS\nEXAMPLE-SW#show version"
        );
    }

    /// The file is named with the moment the session began. Every session of
    /// a day was filed under `000000`, so two to one device shared a file
    /// and its name gave a time that was none.
    #[test]
    fn a_log_is_named_with_the_moment_its_session_began() {
        let at = 1_798_173_780_000; // 2026-12-25 04:43:00 UTC
        assert_eq!(
            super::log_stamp(Some("20261225-064300"), at),
            "20261225-064300",
            "the window's own time"
        );
        for none in [None, Some(""), Some("../20261225-064300"), Some("today")] {
            assert_eq!(super::log_stamp(none, at), "20261225-044300", "{none:?}");
        }
        assert_ne!(
            super::log_stamp(None, at),
            super::log_stamp(None, at + 7 * 60_000)
        );
    }

    /// Opening the same log twice — as a reconnect does — keeps what
    /// the first session wrote.
    #[test]
    fn a_log_opened_again_appends_rather_than_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("20260928-session-EXAMPLE-SW.txt");
        writeln!(super::open_session_log(&path).unwrap(), "first session").unwrap();
        writeln!(super::open_session_log(&path).unwrap(), "second session").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "first session\nsecond session\n");
    }
}

#[cfg(test)]
mod tail_tests {
    use super::{excerpt_of, session_device, SessionDevice, Tail, EXCERPT_CHARS, TAIL_LINES};
    use crate::mcp::redact::Secrets;

    fn acc1() -> SessionDevice {
        SessionDevice {
            id: "n-acc-1".into(),
            label: "ACC-1".into(),
            names: vec!["ACC-1".into(), "acc-1.campus.example".into()],
            platform: "Cisco · C9200 · IOS-XE".into(),
        }
    }

    /// Reads a shell into the tail, as the session's task does, until what
    /// has arrived since the call satisfies `done`.
    async fn read_until(
        shell: &mut corelens_discover::ssh::Shell,
        tail: &mut Tail,
        done: impl Fn(&str) -> bool,
    ) {
        let mut seen = String::new();
        // The limit only keeps a switch that never answers from hanging the
        // run; a busy machine is slow, not wrong.
        tokio::time::timeout(std::time::Duration::from_secs(120), async {
            while !done(&seen) {
                let chunk = shell.read().await.expect("the session stays open");
                tail.feed(&chunk, super::now_ms());
                seen.push_str(&String::from_utf8_lossy(&chunk));
            }
        })
        .await
        .expect("the switch did not answer within two minutes");
    }

    fn fed(text: &str) -> Tail {
        let mut tail = Tail::new();
        tail.feed(text.as_bytes(), 1_764_752_042_000);
        tail
    }

    /// A shell on a simulated campus access switch, read the way the
    /// session's task reads it, after `show ip interface brief`: the tail
    /// holds the command and its reply as lines, with no terminal sequence,
    /// and the excerpt says whose they are.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_session_to_a_simulated_campus_switch_gives_the_cleaned_lines() {
        use std::sync::{Arc, Mutex};
        let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let net =
            corelens_sim::Network::load(repo.join("crates/corelens-sim/networks/campus")).unwrap();
        let sim = corelens_sim::Simulator::start(&net, None, 0).await.unwrap();
        let credentials = corelens_discover::ssh::Credentials {
            username: "sim".into(),
            password: corelens_discover::ssh::Secret::new("not-a-real-password"),
            enable_password: Some(corelens_discover::ssh::Secret::new("not-a-real-enable")),
        };
        let options = corelens_discover::ssh::SshOptions {
            port: sim.port(),
            ..Default::default()
        };
        let store = Arc::new(Mutex::new(corelens_discover::hostkeys::HostKeyStore::new()));
        let mut shell = corelens_discover::ssh::Shell::open(
            "127.31.1.21",
            &credentials,
            options,
            store,
            120,
            30,
            None,
        )
        .await
        .expect("a shell on ACC-1");

        let mut tail = Tail::new();
        let at_prompt = |seen: &str| {
            let end = seen.trim_end();
            end.ends_with("ACC-1#") || end.ends_with("ACC-1>")
        };
        read_until(&mut shell, &mut tail, at_prompt).await;
        shell.send(b"show ip interface brief\r").await.unwrap();
        read_until(&mut shell, &mut tail, |seen| {
            seen.contains("Interface") && at_prompt(seen)
        })
        .await;
        shell.close().await;
        sim.stop();

        let lines = tail.lines(None, None).unwrap();
        let out = excerpt_of(
            "ssh-1",
            "127.31.1.21",
            Some(&acc1()),
            &lines,
            0,
            u64::MAX,
            &Secrets::default(),
        );
        let text = out.text.clone().expect("not withheld");
        assert!(
            text.lines()
                .any(|l| l.starts_with("ACC-1") && l.ends_with("show ip interface brief")),
            "{text}"
        );
        assert!(
            text.contains("Interface              IP-Address      OK? Method Status"),
            "{text}"
        );
        assert!(
            text.contains("GigabitEthernet1/0/1   unassigned      YES unset  up"),
            "{text}"
        );
        assert!(!text.contains('\u{1b}') && !text.contains('\r'), "{text:?}");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert_eq!(out.device.as_deref(), Some("ACC-1"));
        assert_eq!(out.device_id.as_deref(), Some("n-acc-1"));
        assert_eq!(out.identity, "as opened by the engineer");
        assert_eq!(out.platform_source, Some("the project inventory"));
        assert!(
            out.header.contains("ACC-1")
                && out.header.contains("127.31.1.21")
                && out
                    .header
                    .contains("Cisco · C9200 · IOS-XE, from the project inventory"),
            "{}",
            out.header
        );
        assert!(out.first_at > 0 && out.last_at >= out.first_at);
        assert_eq!(
            (out.from_line, out.to_line),
            (lines[0].number, lines.last().unwrap().number)
        );
    }

    /// A secret typed after a configuration prompt has the prompt in front
    /// of its keyword, which the keyword rules would not see past.
    #[test]
    fn a_secret_typed_after_a_configuration_prompt_is_removed() {
        let tail = fed("SW1#conf t\r\nEnter configuration commands, one per line.  End with CNTL/Z.\r\nSW1(config)#username x secret 0 NotAVaultValue\r\nSW1(config)#end\r\n");
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            None,
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &Secrets::default(),
        );
        let text = out.text.expect("not withheld");
        assert!(!text.contains("NotAVaultValue"), "{text}");
        assert!(
            text.contains("SW1(config)#username x secret 0 <removed-by-corelens>"),
            "{text}"
        );
        assert!(text.contains("SW1(config)#end"), "{text}");
    }

    /// A typed line that only a rule anchored at the start of a line
    /// cleans, behind each kind of prompt: Cisco's, and the bracketed ones
    /// of Huawei and Comware's system view.
    #[test]
    fn a_secret_typed_after_any_prompt_is_removed() {
        for (typed, value, kept) in [
            (
                "SW1(config)#snmp-server community fixture-comm-0001 RO",
                "fixture-comm-0001",
                "SW1(config)#snmp-server community <removed-by-corelens> RO",
            ),
            (
                "[~HUAWEI]snmp-agent community read fixture-ro-0001",
                "fixture-ro-0001",
                "[~HUAWEI]snmp-agent community read <removed-by-corelens>",
            ),
            (
                "[HUAWEI-aaa]snmp-agent community write fixture-rw-0001",
                "fixture-rw-0001",
                "[HUAWEI-aaa]snmp-agent community write <removed-by-corelens>",
            ),
            (
                "[H3C]snmp-agent community read fixture-ro-0002",
                "fixture-ro-0002",
                "[H3C]snmp-agent community read <removed-by-corelens>",
            ),
        ] {
            let tail = fed(&format!("{typed}\r\n"));
            let out = excerpt_of(
                "ssh-1",
                "192.0.2.10",
                None,
                &tail.lines(None, None).unwrap(),
                0,
                u64::MAX,
                &Secrets::default(),
            );
            let text = out.text.expect("not withheld");
            assert!(!text.contains(value), "{text}");
            assert_eq!(text, kept);
        }
    }

    /// A secret known only from a line above the lines asked for: the
    /// heading of FortiOS's community block, and the first line of a
    /// private key.
    #[test]
    fn a_secret_known_from_a_line_before_the_range_is_removed() {
        let tail = fed(concat!(
            "FGT-01 # show system snmp community\r\n",
            "config system snmp community\r\n",
            "    edit 1\r\n",
            "        set name \"fixture-community-0001\"\r\n",
            "    next\r\n",
            "end\r\n",
            "FGT-01 # show vpn certificate local fixture\r\n",
            "config vpn certificate local\r\n",
            "    edit \"fixture\"\r\n",
            "        set private-key \"-----BEGIN ENCRYPTED PRIVATE KEY-----\r\n",
            "FIXTUREFAKEKEYBODYFIXTUREFAKEKEYBODYFIXTUREFAKEKEYBODYFIXTUREAAAA\r\n",
            "FIXTUREFAKEKEYBODYFIXTUREFAKEKEYBODYFIXTUREFAKEKEYBODYFIXTUREBBBB\r\n",
            "-----END ENCRYPTED PRIVATE KEY-----\"\r\n",
            "    next\r\n",
            "end\r\n",
        ));
        let held = tail.lines(None, None).unwrap();
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            None,
            &held,
            3,
            4,
            &Secrets::default(),
        );
        let text = out.text.expect("not withheld");
        assert!(!text.contains("fixture-community-0001"), "{text}");
        assert_eq!(text, "    edit 1\n        set name <removed-by-corelens>");
        assert_eq!((out.from_line, out.to_line), (3, 4));
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            None,
            &held,
            11,
            12,
            &Secrets::default(),
        );
        let text = out.text.unwrap_or_default();
        assert!(!text.contains("FIXTUREFAKEKEYBODY"), "{text}");
    }

    /// Once the heading of a block has gone from the tail, the end of the
    /// block cannot be told clean, and is left out with a reason; the lines
    /// after it are quoted.
    #[test]
    fn the_end_of_a_block_whose_start_has_gone_is_left_out() {
        let mut text = String::from("config system snmp community\r\n    edit 1\r\n");
        for _ in 0..TAIL_LINES - 2 {
            text.push_str("        set events cpu-high\r\n");
        }
        text.push_str("        set name \"fixture-community-0002\"\r\n    next\r\nend\r\nFGT-01 # get system status\r\nVersion: FortiGate-VM64\r\n");
        let tail = fed(&text);
        let held = tail.lines(None, None).unwrap();
        assert!(
            held[0].number > 1
                && !held
                    .iter()
                    .any(|l| l.text.starts_with("config system snmp community"))
        );
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            None,
            &held,
            0,
            u64::MAX,
            &Secrets::default(),
        );
        let text = out.text.expect("the lines after the block are quoted");
        assert!(!text.contains("fixture-community-0002"), "{text}");
        assert_eq!(text, "FGT-01 # get system status\nVersion: FortiGate-VM64");
        assert!(
            out.warnings
                .iter()
                .any(|w| w.contains("left out") && w.contains("no longer holds")),
            "{:?}",
            out.warnings
        );
        // Asked for those lines alone, they are withheld with the reason.
        let set_name = held
            .iter()
            .find(|l| l.text.contains("set name"))
            .unwrap()
            .number;
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            None,
            &held,
            set_name,
            set_name,
            &Secrets::default(),
        );
        assert!(out.text.is_none());
        assert!(
            out.withheld
                .as_deref()
                .is_some_and(|w| w.contains("no longer holds")),
            "{:?}",
            out.withheld
        );

        // A private key's body whose first and last lines are both gone.
        let mut text = String::new();
        for _ in 0..TAIL_LINES + 3 {
            text.push_str("FIXTUREFAKEKEYBODYFIXTUREFAKEKEYBODYFIXTUREFAKEKEYBODYFIXTUREAAAA\r\n");
        }
        let tail = fed(&text);
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            None,
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &Secrets::default(),
        );
        assert!(!out.text.unwrap_or_default().contains("FIXTUREFAKEKEYBODY"));
    }

    /// The device's label, platform and the session's address are handed
    /// out beside the header, and are cleaned as it is.
    #[test]
    fn a_vault_value_in_the_device_label_is_removed_everywhere() {
        let mut d = acc1();
        d.label = "ACC-1 fixture-vault-0002".into();
        d.platform = "Cisco · fixture-vault-0002".into();
        let secrets = Secrets::new(vec!["fixture-vault-0002".into()]);
        let tail = fed("SW9#show clock\r\n");
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10 fixture-vault-0002",
            Some(&d),
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &secrets,
        );
        let all = format!(
            "{:?} {:?} {} {} {:?}",
            out.device, out.platform, out.address, out.header, out.warnings
        );
        assert!(!all.contains("fixture-vault-0002"), "{all}");
        assert!(
            out.device
                .as_deref()
                .is_some_and(|d| d.starts_with("ACC-1")),
            "{:?}",
            out.device
        );
    }

    #[test]
    fn a_vault_value_in_a_banner_is_removed() {
        let tail = fed("\r\n*** Authorised use only. Lab key fixture-vault-0001 ***\r\nACC-1#\r\n");
        let secrets = Secrets::new(vec!["fixture-vault-0001".into()]);
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            Some(&acc1()),
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &secrets,
        );
        let text = out.text.expect("not withheld");
        assert!(
            !text.contains("fixture-vault-0001")
                && text.contains("Authorised use only. Lab key <removed-by-corelens>"),
            "{text}"
        );
    }

    #[test]
    fn a_line_that_still_looks_like_a_secret_withholds_the_excerpt_with_a_reason() {
        // A hash too short for its shape to be known and removed, on a line
        // no keyword announces.
        let tail = fed("ACC-1#show tech | include hash\r\n  stored hash $9$x\r\nACC-1#\r\n");
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            Some(&acc1()),
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &Secrets::default(),
        );
        assert!(out.text.is_none());
        let why = out.withheld.expect("a reason");
        assert!(
            why.contains("withheld") && why.contains("Choose fewer lines"),
            "{why}"
        );
        // Where the lines were from is still said.
        assert!(
            out.header.contains("ACC-1") && (out.from_line, out.to_line) == (1, 3),
            "{}",
            out.header
        );
    }

    #[test]
    fn a_prompt_naming_another_host_warns() {
        let tail = fed("SW1#show clock\r\n*09:14:02.123 UTC Thu Dec 3 2026\r\nSW1#\r\n");
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            Some(&acc1()),
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &Secrets::default(),
        );
        assert_eq!(
            out.warnings.len(),
            1,
            "one warning for the one host: {:?}",
            out.warnings
        );
        assert!(
            out.warnings[0].contains("SW1") && out.warnings[0].contains("ACC-1"),
            "{:?}",
            out.warnings
        );
        // Its own name, in any mode, with its domain or without, does not.
        let tail = fed("ACC-1#conf t\r\nACC-1(config)#end\r\nacc-1.campus.example>exit\r\n");
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            Some(&acc1()),
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &Secrets::default(),
        );
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

    /// IOS XR's prompt starts with the route processor, which is not the
    /// host; Huawei's and a shell's bracketed prompts name it too. A
    /// bracket that is only output, such as `[OK]`, names nobody.
    #[test]
    fn the_host_is_read_from_every_kind_of_prompt() {
        let named = |label: &str| SessionDevice {
            id: "n1".into(),
            label: label.into(),
            names: vec![label.into()],
            platform: String::new(),
        };
        let warned = |d: &SessionDevice, text: &str| {
            let tail = fed(text);
            excerpt_of(
                "ssh-1",
                "192.0.2.10",
                Some(d),
                &tail.lines(None, None).unwrap(),
                0,
                u64::MAX,
                &Secrets::default(),
            )
            .warnings
        };
        let xr = named("XR-1");
        assert!(warned(
            &xr,
            "RP/0/RSP0/CPU0:XR-1#show clock\r\nRP/0/RSP0/CPU0:XR-1(config)#end\r\n"
        )
        .is_empty());
        let w = warned(&xr, "RP/0/RSP0/CPU0:XR-2#show clock\r\n");
        assert!(
            w.len() == 1 && w[0].contains("XR-2") && !w[0].contains("RP/0"),
            "{w:?}"
        );
        let vrp = named("CORE-1");
        assert!(warned(
            &vrp,
            "[~CORE-1]display clock\r\n[~CORE-1-aaa]quit\r\nBuilding configuration\r\n[OK]\r\n"
        )
        .is_empty());
        let w = warned(&vrp, "[~CORE-2]display clock\r\n");
        assert!(w.len() == 1 && w[0].contains("CORE-2"), "{w:?}");
        let w = warned(&named("gw-01"), "[Expert@gw-02:0]# ls\r\n");
        assert!(w.len() == 1 && w[0].contains("gw-02"), "{w:?}");
    }

    #[test]
    fn the_tail_keeps_its_last_lines_and_says_which_it_no_longer_holds() {
        let mut tail = Tail::new();
        for i in 1..=TAIL_LINES + 50 {
            tail.feed(format!("line {i}\r\n").as_bytes(), i as u64);
        }
        assert_eq!(tail.span(), Some((51, (TAIL_LINES + 50) as u64)));
        let got = tail.lines(Some(60), Some(62)).unwrap();
        assert_eq!(
            got.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
            ["line 60", "line 61", "line 62"]
        );
        let gone = tail.lines(Some(1), Some(10)).unwrap_err();
        assert!(
            gone.contains("last 400 lines") && gone.contains("51–450"),
            "{gone}"
        );
        assert!(tail.lines(Some(70), Some(60)).is_err());
        // A line not yet ended is not a line yet.
        tail.feed(b"half a li", 1);
        assert_eq!(tail.span().unwrap().1, (TAIL_LINES + 50) as u64);
    }

    #[test]
    fn an_excerpt_keeps_the_newest_lines_within_its_limit() {
        let mut tail = Tail::new();
        for i in 1..=300 {
            tail.feed(format!("{i:04} {}\r\n", "x".repeat(60)).as_bytes(), i);
        }
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            None,
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &Secrets::default(),
        );
        let text = out.text.unwrap();
        assert!(out.truncated && text.chars().count() <= EXCERPT_CHARS);
        assert!(text.ends_with(&format!("0300 {}", "x".repeat(60))));
        assert_eq!(out.to_line, 300);
        assert_eq!(
            text.lines().next().unwrap()[..4].parse::<u64>().unwrap(),
            out.from_line
        );
        assert!(
            out.header
                .contains("not opened from a device of the project"),
            "{}",
            out.header
        );
    }

    #[test]
    fn the_device_is_read_from_the_project_inventory() {
        let doc = serde_json::json!({ "pages": [{ "name": "Main", "nodes": [
            { "id": "n1", "type": "device", "data": { "label": "ACC-1", "hostname": "acc-1.campus.example", "vendor": "Cisco", "model": "C9200", "osVersion": "IOS-XE" } },
            { "id": "n2", "type": "device", "data": { "label": "BARE" } }
        ], "edges": [] }] });
        let devices = crate::mcp::project::devices(&doc);
        let d = session_device(&devices[0]);
        assert_eq!(
            (d.id.as_str(), d.label.as_str(), d.platform.as_str()),
            ("n1", "ACC-1", "Cisco · C9200 · IOS-XE")
        );
        let bare = session_device(&devices[1]);
        let tail = fed("BARE#\r\n");
        let out = excerpt_of(
            "ssh-1",
            "192.0.2.10",
            Some(&bare),
            &tail.lines(None, None).unwrap(),
            0,
            u64::MAX,
            &Secrets::default(),
        );
        assert_eq!((out.platform, out.platform_source), (None, None));
        assert!(
            out.header.contains("no platform in the project inventory"),
            "{}",
            out.header
        );
    }
}

#[cfg(test)]
mod failure_words_tests {
    use super::{logged, plain_logged, said_end, said_open, strip_os_code, without_os_codes, Over};
    use corelens_discover::ssh::SshError;
    use std::io;
    use std::time::Duration;

    /// A network error as the operating system itself gives it, with its
    /// number in brackets, by the number Linux has for it: Windows has its
    /// own for each, and gives those numbers other meanings.
    fn os(code: i32) -> io::Error {
        io::Error::from_raw_os_error(number(code))
    }

    /// This system's number for one of Linux's.
    fn number(linux: i32) -> i32 {
        if !cfg!(windows) {
            return linux;
        }
        match linux {
            32 => 109,
            104 => 10054,
            110 => 10060,
            111 => 10061,
            113 => 10065,
            other => panic!("no Windows number is given here for {other}"),
        }
    }

    fn connect(source: io::Error) -> SshError {
        SshError::Connect {
            host: "192.0.2.40".into(),
            port: 2262,
            source,
        }
    }

    fn protocol(source: russh::Error) -> SshError {
        SshError::Protocol {
            host: "192.0.2.40".into(),
            source,
        }
    }

    /// Every way a connection fails, as it is said to a person: no error
    /// number, the address, and something to try.
    fn plainly(said: &str) {
        assert!(
            !said.contains("os error"),
            "an error number reaches the person: {said}"
        );
        assert!(!said.to_lowercase().contains("ssh error"), "{said}");
        assert!(
            said.contains("192.0.2.40"),
            "the address is not named: {said}"
        );
    }

    #[test]
    fn nothing_listening_says_so_and_offers_telnet() {
        let said = said_open(Over::Ssh, "192.0.2.40", None, 2262, &connect(os(111)));
        plainly(&said);
        assert!(
            said.contains("port 2262") && said.contains("Telnet only"),
            "{said}"
        );
        let said = said_open(Over::Telnet, "192.0.2.40", None, 23, &connect(os(111)));
        plainly(&said);
        assert!(said.contains("SSH only"), "{said}");
    }

    #[test]
    fn a_device_that_closes_ssh_at_once_may_be_telnet_only() {
        let said = said_open(
            Over::Ssh,
            "192.0.2.40",
            None,
            22,
            &protocol(russh::Error::IO(os(104))),
        );
        plainly(&said);
        assert!(
            said.contains("closed it before the login") && said.contains("Telnet"),
            "{said}"
        );
        let said = said_open(
            Over::Ssh,
            "192.0.2.40",
            None,
            22,
            &protocol(russh::Error::HUP),
        );
        plainly(&said);
        assert!(said.contains("Telnet"), "{said}");
    }

    #[test]
    fn nothing_answering_and_no_route_say_what_to_check() {
        for e in [
            connect(os(110)),
            SshError::ConnectTimeout {
                host: "192.0.2.40".into(),
                timeout: Duration::from_secs(8),
            },
        ] {
            let said = said_open(Over::Ssh, "192.0.2.40", None, 22, &e);
            plainly(&said);
            assert!(
                said.starts_with("Nothing answered") && said.contains("VPN"),
                "{said}"
            );
        }
        let said = said_open(Over::Ssh, "192.0.2.40", None, 22, &connect(os(113)));
        plainly(&said);
        assert!(said.contains("no route"), "{said}");
    }

    #[test]
    fn a_name_not_found_is_said_as_that() {
        let lookup =
            io::Error::other("failed to lookup address information: Name or service not known");
        let said = said_open(
            Over::Ssh,
            "switch9.example.net",
            None,
            22,
            &SshError::Connect {
                host: "switch9.example.net".into(),
                port: 22,
                source: lookup,
            },
        );
        assert!(
            said.contains("switch9.example.net") && said.contains("not known to this computer"),
            "{said}"
        );
        assert!(!said.contains("lookup address"), "{said}");
    }

    #[test]
    fn a_changed_key_and_a_refused_login_say_where_to_go() {
        let said = said_open(
            Over::Ssh,
            "192.0.2.40",
            None,
            22,
            &SshError::HostKeyChanged(
                "The SSH host key for 192.0.2.40:22 is not the one Corelens remembered.".into(),
            ),
        );
        assert!(said.contains("Settings → SSH host keys"), "{said}");
        let said = said_open(
            Over::Ssh,
            "192.0.2.40",
            None,
            22,
            &SshError::AuthFailed {
                host: "192.0.2.40".into(),
            },
        );
        plainly(&said);
        assert!(
            said.contains("refused the login") && said.contains("password"),
            "{said}"
        );
    }

    #[test]
    fn a_session_that_ends_says_so_without_the_number() {
        for (e, words) in [
            (protocol(russh::Error::IO(os(104))), "closed the connection"),
            (protocol(russh::Error::IO(os(32))), "closed the connection"),
            (protocol(russh::Error::IO(os(110))), "stopped answering"),
            (protocol(russh::Error::HUP), "closed the connection"),
            (
                protocol(russh::Error::KeepaliveTimeout),
                "stopped answering",
            ),
        ] {
            let said = said_end("192.0.2.40", &e);
            plainly(&said);
            assert!(said.contains(words), "{said}");
        }
    }

    // A session through a neighbour: the connection and the logins are
    // the neighbour's to take. Its refusal was said of the device the
    // session was for, which sent the engineer to the wrong device.
    #[test]
    fn through_a_neighbour_a_failure_at_the_neighbour_names_the_neighbour() {
        let refused = SshError::AuthFailed {
            host: "192.0.2.40".into(),
        };
        let said = said_open(Over::Ssh, "192.0.2.41", Some("192.0.2.40"), 22, &refused);
        assert!(
            said.contains("192.0.2.40 refused the login")
                && said.contains("goes through 192.0.2.40")
                && !said.contains("192.0.2.41 refused"),
            "{said}"
        );
        let said = said_open(
            Over::Ssh,
            "192.0.2.41",
            Some("192.0.2.40"),
            22,
            &connect(os(111)),
        );
        plainly(&said);
        assert!(
            said.contains("Nothing is listening for SSH at 192.0.2.40")
                && !said.contains("at 192.0.2.41"),
            "{said}"
        );
        let said = said_open(
            Over::Ssh,
            "192.0.2.41",
            Some("192.0.2.40"),
            22,
            &SshError::ConnectTimeout {
                host: "192.0.2.40".into(),
                timeout: Duration::from_secs(8),
            },
        );
        assert!(
            said.contains("Nothing answered at 192.0.2.40") && !said.contains("at 192.0.2.41"),
            "{said}"
        );
        // What the far device itself did is still said of the far device.
        let hop = SshError::Hop {
            host: "192.0.2.41".into(),
            via: "192.0.2.40".into(),
            reason: "no prompt came back through the device before it".into(),
        };
        let said = said_open(Over::Ssh, "192.0.2.41", Some("192.0.2.40"), 22, &hop);
        assert!(
            said.starts_with("could not reach 192.0.2.41 through 192.0.2.40"),
            "{said}"
        );
        // And with no neighbour, as before.
        let said = said_open(Over::Ssh, "192.0.2.40", None, 22, &refused);
        assert!(said.starts_with("192.0.2.40 refused the login"), "{said}");
    }

    // The log said where: the address and port of each failed session, the
    // text of a changed host key with both fingerprints, the folder and
    // file of a session log. It goes into problem reports.
    #[test]
    fn the_log_gets_the_kind_of_failure_and_its_number_and_never_the_device() {
        let named = "switch9.example.net";
        for e in [
            connect(os(111)),
            connect(io::Error::other(format!(
                "failed to lookup address information for {named}: Name or service not known"
            ))),
            protocol(russh::Error::IO(os(104))),
            protocol(russh::Error::HUP),
            SshError::ConnectTimeout {
                host: "192.0.2.40".into(),
                timeout: Duration::from_secs(8),
            },
            SshError::AuthFailed {
                host: "192.0.2.40".into(),
            },
            SshError::HostKeyChanged(
                "The SSH host key for 192.0.2.40:22 is not the one Corelens remembered: SHA256:FIXTUREfixtureOLD, now SHA256:FIXTUREfixtureNEW.".into(),
            ),
            SshError::Hop {
                host: "192.0.2.41".into(),
                via: "192.0.2.40".into(),
                reason: format!("{named} did not answer"),
            },
            SshError::NoPrompt {
                host: named.into(),
            },
        ] {
            let line = logged(&e);
            for told in ["192.0.2.4", named, "SHA256", "FIXTURE", "2262"] {
                assert!(!line.contains(told), "{told} reached the log: {line}");
            }
            assert!(!line.is_empty());
        }
        assert_eq!(
            logged(&connect(os(111))),
            format!(
                "no connection: ConnectionRefused (os error {})",
                number(111)
            )
        );
        assert_eq!(
            logged(&protocol(russh::Error::IO(os(104)))),
            format!(
                "the connection failed: ConnectionReset (os error {})",
                number(104)
            )
        );
        assert!(logged(&connect(io::Error::other(
            "failed to lookup address information: Name or service not known"
        )))
        .contains("name lookup failed"));
    }

    #[test]
    fn the_log_names_the_methods_each_side_offered_as_names_only() {
        let line = logged(&protocol(russh::Error::NoCommonAlgo {
            kind: russh::AlgorithmKind::Kex,
            ours: vec!["curve25519-sha256".into()],
            theirs: vec![
                "diffie-hellman-group14-sha1".into(),
                "not a name\nWARN [vault] 192.0.2.40 forged".into(),
            ],
        }));
        assert!(
            line.contains("offered here: curve25519-sha256")
                && line.contains("diffie-hellman-group14-sha1"),
            "{line}"
        );
        assert!(
            !line.contains('\n') && !line.contains("forged") && !line.contains("192.0.2.40"),
            "{line}"
        );
    }

    #[test]
    fn a_failure_with_a_file_or_a_folder_in_it_is_logged_as_its_kind_and_number_only() {
        let raw = "The session log at /home/someone/backups/SITE-A/LAB-SW-1/2026-01-01.log could not be written: No space left on device (os error 28)";
        let (said, codes) = without_os_codes(raw);
        assert!(said.ends_with("No space left on device"), "{said}");
        assert_eq!(
            plain_logged("a session log could not be written", &codes).as_deref(),
            Some("a session log could not be written: os error 28")
        );
        // No number from the operating system: nothing for the log.
        assert_eq!(
            plain_logged(
                "a console session ended",
                &without_os_codes("The port was unplugged.").1
            ),
            None
        );
    }

    #[test]
    fn an_error_number_is_taken_out_of_any_other_text() {
        assert_eq!(
            strip_os_code("The session log at /tmp/x could not be written: No space left on device (os error 28)"),
            "The session log at /tmp/x could not be written: No space left on device"
        );
        assert_eq!(
            strip_os_code("(os error) is not a number"),
            "(os error) is not a number"
        );
        assert_eq!(strip_os_code("nothing to take out"), "nothing to take out");
    }
}

#[cfg(test)]
mod clipboard_tests {
    use super::clipboard_text;

    #[test]
    fn the_clipboards_text_is_handed_back_unchanged() {
        assert_eq!(
            clipboard_text(|| Ok("show version\r\nshow clock\r\n".into())).unwrap(),
            "show version\r\nshow clock\r\n"
        );
    }

    #[test]
    fn an_empty_clipboard_is_nothing_to_paste_not_a_failure() {
        assert_eq!(
            clipboard_text(|| Err(arboard::Error::ContentNotAvailable)).unwrap(),
            ""
        );
    }

    #[test]
    fn a_clipboard_that_cannot_be_read_is_said_to_be_one() {
        for e in [
            arboard::Error::ClipboardNotSupported,
            arboard::Error::ClipboardOccupied,
            arboard::Error::Unknown {
                description: "no display".into(),
            },
        ] {
            let why = clipboard_text(|| Err(e)).unwrap_err();
            assert!(why.starts_with("The clipboard could not be read"), "{why}");
        }
    }
}

#[cfg(test)]
mod typed_login_tests {
    use super::*;

    const SRC: &str = include_str!("terminal.rs");

    /// The text of `head`'s function, to its first line that closes at the
    /// left margin.
    fn body(head: &str) -> &'static str {
        let at = SRC.find(head).unwrap_or_else(|| panic!("{head} not found"));
        let rest = &SRC[at..];
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        &rest[..end]
    }

    fn typed(username: &str, password: &str) -> Option<TerminalLogin> {
        Some(
            serde_json::from_value(
                serde_json::json!({ "username": username, "password": password }),
            )
            .unwrap(),
        )
    }

    fn saved() -> Option<String> {
        Some("cred-1".to_string())
    }

    /// What was read as a typed login: its user name and its password.
    fn read(offered: CmdResult<Offered>) -> (String, String) {
        match offered {
            Ok(Offered::Typed(c)) => (c.username.clone(), c.secrets().remove(0)),
            Ok(Offered::Saved(id)) => panic!("read as the saved login {id}"),
            Ok(Offered::Ask) => panic!("read as no login"),
            Err(why) => panic!("refused: {why}"),
        }
    }

    fn refused(offered: CmdResult<Offered>) -> String {
        match offered {
            Err(why) => why,
            Ok(_) => panic!("that should have been refused"),
        }
    }

    #[test]
    fn a_saved_login_and_a_typed_one_together_are_refused() {
        for telnet in [false, true] {
            let why = refused(offered(
                saved(),
                typed("typed-user", "not-a-real-password"),
                telnet,
                false,
            ));
            assert!(why.contains("not both"), "{why}");
        }
    }

    #[test]
    fn with_neither_ssh_is_refused_and_telnet_lets_the_device_ask() {
        let why = refused(offered(None, None, false, false));
        assert!(why.contains("Choose a saved login, or type"), "{why}");
        assert!(matches!(offered(None, None, true, false), Ok(Offered::Ask)));
        // An id of nothing but spaces is no id.
        assert!(matches!(
            offered(Some("  ".into()), None, true, false),
            Ok(Offered::Ask)
        ));
        assert!(matches!(
            offered(saved(), None, false, false),
            Ok(Offered::Saved(id)) if id == "cred-1"
        ));
    }

    #[test]
    fn a_typed_login_is_read_with_its_user_name_trimmed_and_its_password_as_typed() {
        for telnet in [false, true] {
            let (user, password) = read(offered(
                None,
                typed("  typed-user ", " not a real password "),
                telnet,
                false,
            ));
            assert_eq!(user, "typed-user");
            assert_eq!(password, " not a real password ");
        }
    }

    #[test]
    fn ssh_needs_both_a_user_name_and_a_password() {
        let why = refused(offered(None, typed("typed-user", ""), false, false));
        assert!(why.contains("Type the password"), "{why}");
        let why = refused(offered(
            None,
            typed("", "not-a-real-password"),
            false,
            false,
        ));
        assert!(why.contains("Type the user name"), "{why}");
        let why = refused(offered(None, typed("", ""), false, false));
        assert!(why.contains("Type the user name"), "{why}");
    }

    #[test]
    fn telnet_takes_a_password_alone_as_a_line_password() {
        let (user, password) = read(offered(None, typed("", "not-a-real-password"), true, false));
        assert_eq!(user, "");
        assert_eq!(password, "not-a-real-password");
        // Nothing typed after all: the device asks.
        assert!(matches!(
            offered(None, typed(" ", ""), true, false),
            Ok(Offered::Ask)
        ));
        let why = refused(offered(None, typed("typed-user", ""), true, false));
        assert!(why.contains("Type the password"), "{why}");
    }

    #[test]
    fn a_user_name_or_a_password_that_would_type_a_second_line_is_refused() {
        for user in [
            "typed\r\nuser",
            "typed\nuser",
            "typed\u{7}user",
            "typed\tuser",
        ] {
            for telnet in [false, true] {
                let why = refused(offered(
                    None,
                    typed(user, "not-a-real-password"),
                    telnet,
                    false,
                ));
                assert!(why.contains("user name"), "{user:?}: {why}");
            }
        }
        for password in [
            "not-a-real\r\npassword",
            "not-a-real\npassword",
            "not\0real",
        ] {
            let why = refused(offered(None, typed("typed-user", password), true, false));
            assert!(why.contains("line end"), "{password:?}: {why}");
            assert!(!why.contains("not-a-real"), "the refusal quotes it: {why}");
        }
    }

    #[test]
    fn a_typed_login_is_not_used_through_a_neighbour() {
        let why = refused(offered(
            None,
            typed("typed-user", "not-a-real-password"),
            false,
            true,
        ));
        assert!(why.contains("through a neighbour"), "{why}");
        assert!(matches!(
            offered(saved(), None, false, true),
            Ok(Offered::Saved(_))
        ));
    }

    #[test]
    fn a_field_filled_with_far_too_much_is_refused() {
        let long = "x".repeat(TYPED_USER_MAX + 1);
        let why = refused(offered(
            None,
            typed(&long, "not-a-real-password"),
            false,
            false,
        ));
        assert!(why.contains("too long"), "{why}");
        let long = "x".repeat(TYPED_PASSWORD_MAX + 1);
        let why = refused(offered(None, typed("typed-user", &long), false, false));
        assert!(why.contains("too long"), "{why}");
    }

    /// What `Drop` does, seen where it can be: after it the value is gone.
    #[test]
    fn what_was_typed_is_overwritten_when_the_login_is_done_with() {
        let mut login = typed("typed-user", "not-a-real-password").unwrap();
        login.wipe();
        assert!(login.username.is_empty());
        assert!(login.password.is_empty());
    }

    #[test]
    fn a_typed_login_with_a_field_more_is_refused_without_quoting_it() {
        let err = serde_json::from_value::<TerminalLogin>(serde_json::json!({
            "username": "typed-user", "password": "not-a-real-password", "enablePassword": "x"
        }))
        .err()
        .expect("an undeclared field is refused")
        .to_string();
        assert!(err.contains("unknown field"), "{err}");
        assert!(!err.contains("not-a-real-password"), "{err}");
    }

    /// The type cannot be printed, copied or sent back: it derives reading
    /// and nothing else.
    #[test]
    fn a_typed_login_can_be_read_and_nothing_else() {
        let at = SRC.find("pub struct TerminalLogin {").unwrap();
        let before = SRC[..at].trim_end();
        assert!(
            before.ends_with(
                "#[derive(serde::Deserialize)]\n#[serde(rename_all = \"camelCase\", deny_unknown_fields)]"
            ),
            "{}",
            &before[before.len().saturating_sub(160)..]
        );
    }

    /// The licence, the policy and the rate limit are asked before the
    /// login is looked at, in both commands.
    #[test]
    fn the_gates_come_before_the_login_is_read() {
        let licence = "crate::licence::permit(&state, crate::licence::Action::Connect)?";
        let limit = "state.limiter.allow(crate::ratelimit::Job::SshSession)?";
        let policy = "crate::policy::permit_telnet()?";
        for (head, gates) in [
            ("pub async fn ssh_open(", &[licence, limit][..]),
            ("pub async fn telnet_open(", &[licence, policy, limit][..]),
        ] {
            let text = body(head);
            let read = text
                .find("offered(credential_id, login,")
                .unwrap_or_else(|| panic!("{head} does not read its login through `offered`"));
            let mut last = 0;
            for gate in gates {
                let at = text
                    .find(gate)
                    .unwrap_or_else(|| panic!("{head} has no {gate}"));
                assert!(at >= last, "{head}: {gate} is out of its order");
                assert!(at < read, "{head}: {gate} comes after the login is read");
                last = at;
            }
        }
    }

    /// A typed login's use is not written down and not remembered: both
    /// are done only for a saved one.
    #[test]
    fn nothing_of_a_typed_login_is_recorded_or_remembered() {
        let text = body("pub async fn ssh_open(");
        let typed = text.find("Offered::Typed(typed) =>").unwrap();
        let saved_only = text.find("if let Some(offer) = &offer {").unwrap();
        for kept in ["note_use(", "offer.accepted(", "offer.refused_all("] {
            let at = text.find(kept).unwrap_or_else(|| panic!("no {kept}"));
            assert!(
                at > saved_only && at > typed,
                "{kept} runs for a typed login"
            );
            assert_eq!(
                text.matches(kept).count(),
                1,
                "{kept} is called in two places"
            );
        }
        let text = body("pub async fn telnet_open(");
        let at = text.find("crate::vault_commands::note_use(").unwrap();
        assert!(
            text[..at]
                .trim_end()
                .ends_with("if let Some(id) = &saved {"),
            "telnet records a use for more than a saved login"
        );
        for text in [
            body("pub async fn ssh_open("),
            body("pub async fn telnet_open("),
        ] {
            assert!(
                !text.contains("remember_secret"),
                "a typed login is kept for the process"
            );
        }
    }
}

#[cfg(test)]
mod registry_tests {
    /// A session is in the registry before its task can take it out: put
    /// in afterwards, one whose line ended at once stayed listed with
    /// nothing behind it.
    #[test]
    fn a_session_is_registered_before_its_task_runs() {
        let src = include_str!("terminal.rs");
        for head in ["fn start_session(", "pub async fn console_open("] {
            let at = src.find(head).unwrap_or_else(|| panic!("{head} not found"));
            let rest = &src[at..];
            let text = &rest[..rest.find("\n}\n").unwrap_or(rest.len())];
            let put = text
                .find("state.sessions.insert(")
                .unwrap_or_else(|| panic!("{head} registers nothing"));
            let run = text
                .find("tauri::async_runtime::spawn(async move {")
                .unwrap_or_else(|| panic!("{head} runs no task"));
            assert!(
                put < run,
                "{head}: the task is started before the session is registered"
            );
            let out = text.find("registry.remove(&session_id)").unwrap();
            assert!(run < out);
        }
    }
}

#[cfg(test)]
mod closing_tests {
    use super::*;
    use tokio::io::AsyncWriteExt as _;

    fn session(state: &Sessions, id: &str) -> mpsc::Receiver<Instruction> {
        let (to_device, instructions) = mpsc::channel(64);
        state
            .insert(
                id.into(),
                Session {
                    to_device,
                    close: watch::channel(false).0,
                    typed: Arc::new(Typed::new(Waiting::default())),
                    address: "192.0.2.10".into(),
                    device: None,
                    tail: Arc::new(Mutex::new(Tail::new())),
                    project: None,
                },
            )
            .unwrap();
        instructions
    }

    /// Closing every session waited for room in each one's queue, which a
    /// session whose device had stopped taking input never made.
    #[tokio::test(start_paused = true)]
    async fn closing_every_session_waits_for_none() {
        let all = Sessions::default();
        // Held and never read: a session whose task is stuck.
        let _stuck = session(&all, "a");
        let _other = session(&all, "b");
        for _ in 0..64 {
            all.send("a", vec![b'x']).await.unwrap();
        }
        let closing = all.0.lock().unwrap()["a"].close.subscribe();
        assert_eq!(all.close_all(), 2);
        assert!(*closing.borrow());
        // An instruction for a stuck session gives up, and says why.
        let before = tokio::time::Instant::now();
        assert_eq!(
            all.tell("a", Instruction::Resize(80, 24))
                .await
                .unwrap_err(),
            NOT_TAKING
        );
        assert_eq!(before.elapsed(), TELL_WAIT);
    }

    /// Every session is told to end and waited for before the
    /// application goes: one that is only dropped stays open on its
    /// device until the device gives it up.
    #[tokio::test(flavor = "multi_thread")]
    async fn ending_every_session_waits_until_each_has_ended() {
        let all = Arc::new(Sessions::default());
        let (to_device, _instructions) = mpsc::channel(64);
        let (close, mut closing) = watch::channel(false);
        all.insert(
            "ssh-1".into(),
            Session {
                to_device,
                close,
                typed: Arc::new(Typed::new(Waiting::default())),
                address: "192.0.2.10".into(),
                device: None,
                tail: Arc::new(Mutex::new(Tail::new())),
                project: None,
            },
        )
        .unwrap();
        // The session's own task: told to close, it takes a moment to
        // tell its device, and only then is it gone from the registry.
        let registry = Arc::clone(&all);
        let ended = Arc::new(AtomicUsize::new(0));
        let said = Arc::clone(&ended);
        tokio::spawn(async move {
            while !*closing.borrow() {
                if closing.changed().await.is_err() {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            said.fetch_add(1, Ordering::SeqCst);
            registry.remove("ssh-1");
        });
        assert_eq!(ended.load(Ordering::SeqCst), 0);
        assert_eq!(all.end_all(Duration::from_secs(20)).await, 0);
        assert_eq!(ended.load(Ordering::SeqCst), 1);
        // With nothing open there is nothing to wait for.
        assert_eq!(all.end_all(Duration::from_secs(20)).await, 0);
        // One that does not end in time is counted, not waited on for ever.
        let (to_device, _instructions) = mpsc::channel(64);
        let (close, _closing) = watch::channel(false);
        all.insert(
            "ssh-2".into(),
            Session {
                to_device,
                close,
                typed: Arc::new(Typed::new(Waiting::default())),
                address: "192.0.2.11".into(),
                device: None,
                tail: Arc::new(Mutex::new(Tail::new())),
                project: None,
            },
        )
        .unwrap();
        assert_eq!(all.end_all(Duration::from_millis(200)).await, 1);
    }

    /// What is typed at a device that takes nothing is refused past the
    /// limit, whole, and the person is told once.
    #[tokio::test]
    async fn what_is_typed_and_not_taken_is_bounded() {
        let all = Sessions::default();
        let mut taken = session(&all, "a");
        // One paste goes whatever its size, while nothing waits.
        all.send("a", vec![b'x'; TYPED_MAX + 1]).await.unwrap();
        let first = all.send("a", vec![b'y']).await.unwrap_err();
        assert!(first.tell && first.why == NOT_TAKING, "{first:?}");
        assert!(!all.send("a", vec![b'y']).await.unwrap_err().tell);
        // Once the device has taken it, typing goes on, and a second stop
        // is said again.
        let Some(Instruction::Send(bytes)) = taken.recv().await else {
            panic!("the paste is what was typed");
        };
        let typed = Arc::clone(&all.0.lock().unwrap()["a"].typed);
        typed.queued.fetch_sub(bytes.len(), Ordering::SeqCst);
        all.send("a", vec![b'z'; TYPED_MAX]).await.unwrap();
        assert!(all.send("a", vec![b'y']).await.unwrap_err().tell);
        assert!(!all.send("gone", vec![b'y']).await.unwrap_err().tell);
    }

    /// A telnet device that takes nothing more of what is typed: the
    /// session is still read, and ends when it is told to, at once.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_whose_device_takes_nothing_is_read_and_closed() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (speak, mut when) = mpsc::channel::<()>(1);
        // Writes when told to and never reads.
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            while when.recv().await.is_some() {
                socket.write_all(b"SW1#").await.unwrap();
            }
        });
        let wait = Duration::from_secs(20);
        let shell = Line::Telnet(
            TelnetShell::open("127.0.0.1", port, ShellLogin::Ask, wait, wait, 80, 24)
                .await
                .unwrap(),
        );
        let held = shell.waiting();
        let (to_device, instructions) = mpsc::channel(64);
        let (close, closing) = watch::channel(false);
        let queued = Arc::new(AtomicUsize::new(0));
        let (heard, mut said) = mpsc::unbounded_channel();
        let running = Running {
            id: "telnet-1".into(),
            instructions,
            closing,
            queued: Arc::clone(&queued),
            tail: Arc::new(Mutex::new(Tail::new())),
            every: None,
            awake: corelens_discover::awake::KeepAwake::new(false),
            over: Over::Telnet,
            ended_at: "192.0.2.10".into(),
        };
        let task = tokio::spawn(run_line(shell, running, move |event| {
            if let SessionEvent::Data { bytes, .. } = event {
                let _ = heard.send(bytes);
            }
        }));
        // Far more than two sockets hold, but on Windows, whose own buffers
        // take whatever is written: there the session is left holding nothing.
        let holds = !cfg!(windows);
        let paste = vec![b'x'; 32 * 1024 * 1024];
        queued.fetch_add(paste.len(), Ordering::SeqCst);
        to_device.send(Instruction::Send(paste)).await.unwrap();
        // The device speaks once the paste is with the session.
        tokio::time::timeout(wait, async {
            while queued.load(Ordering::SeqCst) > 0 || (holds && held.bytes() == 0) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the paste is taken up by the session");
        speak.send(()).await.unwrap();
        tokio::time::timeout(wait, said.recv())
            .await
            .expect("the session is read while the device takes nothing")
            .unwrap();
        assert!(!holds || held.bytes() > 0, "the device has taken all of it");
        close.send(true).unwrap();
        let ended = tokio::time::timeout(wait, task)
            .await
            .expect("the session ends when it is told to")
            .unwrap();
        assert_eq!(ended, CLOSED);
    }
}
