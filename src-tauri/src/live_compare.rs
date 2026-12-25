//! A capture compared with what its device answers now.
//!
//! One capture from a device's backup history is chosen; the device is
//! logged in to the way a backup logs in, asked the command that capture
//! was taken with, and the two are compared by the rules two captures are
//! compared by. It is a job, with a Stop, one at a time.
//!
//! What the device answered is held in memory and nowhere else: it is not
//! written to the backup folder, the database, the log or the ledger, and
//! no assistant is shown it. **Keep this as a backup** writes it as an
//! ordinary capture through the writers a backup uses; a new comparison,
//! closing the comparison or closing the project lets it go.
//!
//! The ledger records that the device was asked, what it was asked and
//! how that ended, and that the answer was kept when it was: never the
//! answer.

use std::sync::{Arc, Mutex};

use corelens_discover::backup::BackupKind;
use corelens_discover::capture::{
    file_reading, read_again, reread_of, BackupEvent, BackupOptions, BackupTarget, LoginRefused,
    NotAgain, Reading, Reread, RereadError, RereadStep, MAX_REREAD_COMMANDS, TRYING_TELNET,
};
use corelens_discover::confdiff::{config_diff, ConfigDiff, CONTEXT};
use corelens_discover::ssh::{Credentials, SshError, SshOptions, SshProgress};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::State;

use crate::commands::AppState;
use crate::discovery::CredentialInput;

type CmdResult<T> = Result<T, String>;

/// What the credential use log calls it.
const PURPOSE: &str = "Compare a backup with the device";

/// The capture to compare, and how its device is reached: what a backup's
/// form holds for one device.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompareLiveInput {
    /// The device's folder and the capture's file, as its history lists
    /// them.
    pub device: String,
    pub filename: String,
    /// Where the device is logged in to: its address in the project's
    /// list of devices, as a backup is given it.
    pub address: String,
    /// The device's site, for a kept capture's name.
    pub site: Option<String>,
    /// The saved login offered first; without one, the login typed.
    pub credential_id: Option<String>,
    /// The device's own SSH port, else the form's.
    pub port: u16,
    /// The device's own telnet port, where it has one.
    #[serde(default)]
    pub telnet_port: Option<u16>,
    /// `ssh` (the default), `telnet`, or `sshThenTelnet`.
    pub transport: Option<String>,
    /// How show commands are paged, as the backup form says it.
    pub paging: Option<String>,
    /// How a kept capture is named. `None` is the default name.
    pub file_pattern: Option<String>,
}

/// A capture against its device now.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveComparison {
    /// Names the answer held in memory, for keeping it or letting it go.
    pub id: String,
    pub device: String,
    /// The capture compared.
    pub filename: String,
    /// What the device calls itself now.
    pub name: String,
    pub address: String,
    /// `running-config`, `startup-config` or `show-commands`.
    pub kind: &'static str,
    /// What the device was sent, in order.
    pub commands: Vec<String>,
    /// The moment it was asked, as a capture's stamp.
    pub stamp: String,
    /// A configuration that stops short of the line its kind closes with.
    pub ends_early: bool,
    /// How the device was reached: `ssh`, or `telnet`, over which the
    /// login and the answer crossed the network in clear text.
    pub over: &'static str,
    /// What the login said of itself on the way, as a backup's notes say
    /// it: that nothing answered on SSH and telnet was tried.
    pub notes: Vec<String>,
    /// The login chosen or typed was refused, and the one used instead.
    pub login_refused: Option<LoginRefused>,
    /// The capture as before, the device now as after.
    pub diff: ConfigDiff,
}

/// A capture written by **Keep this as a backup**.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptCapture {
    /// The folder it is in: what the device calls itself.
    pub device: String,
    pub file: String,
    pub path: String,
    pub bytes: usize,
    /// The same configuration as the device's capture before it.
    pub unchanged: bool,
    pub ends_early: bool,
}

/// One device's answer, waiting to be kept or let go.
struct HeldReading {
    id: String,
    project: String,
    /// The capture it was compared with.
    compared: String,
    stamp: String,
    pattern: Option<String>,
    reading: Reading,
}

/// The answers held in memory: at most one a project, and none of a
/// project that has been closed.
pub(crate) struct Held(Mutex<Vec<HeldReading>>);

impl Held {
    pub(crate) const fn new() -> Held {
        Held(Mutex::new(Vec::new()))
    }

    /// Holds `one` in place of whatever its project held.
    fn put(&self, one: HeldReading) {
        if let Ok(mut all) = self.0.lock() {
            all.retain(|h| h.project != one.project);
            all.push(one);
        }
    }

    fn take(&self, project: &str, id: &str) -> Option<HeldReading> {
        let mut all = self.0.lock().ok()?;
        let at = all
            .iter()
            .position(|h| h.project == project && h.id == id)?;
        Some(all.remove(at))
    }

    fn forget(&self, id: &str) {
        if let Ok(mut all) = self.0.lock() {
            all.retain(|h| h.id != id);
        }
    }

    fn forget_all(&self) {
        if let Ok(mut all) = self.0.lock() {
            all.clear();
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().map(|all| all.len()).unwrap_or(0)
    }
}

/// What this window holds.
static HELD: Held = Held::new();

/// Lets go of every answer held: the project they were of has been closed.
pub(crate) fn forget_all() {
    HELD.forget_all();
}

/// Why a capture is not asked of its device again, in words.
fn not_again(why: NotAgain) -> String {
    match why {
        NotAgain::Session => {
            "This is the log of a terminal session, not the answer to one command: there is nothing to ask the device again.".into()
        }
        NotAgain::Unnamed => {
            "This file's name does not say what kind of capture it is, so there is no command to ask the device again.".into()
        }
        NotAgain::NoCommands => "This capture names no command to ask the device again.".into(),
        NotAgain::TooManyCommands => format!(
            "This capture lists more than the {MAX_REREAD_COMMANDS} commands a device is asked again at once. Nothing was sent."
        ),
    }
}

/// How a device was reached, for the result and the ledger.
const SSH: &str = "ssh";
const TELNET: &str = "telnet";

/// Said with a comparison that failed after telnet was tried: the person
/// is told the login went in clear text whether or not it was accepted.
const TELNET_TRIED: &str =
    "Telnet was tried, over which a login crosses the network in clear text.";

/// What a login says of itself while a device is asked again.
#[derive(Default)]
struct Along {
    /// A backup's notes, in the order they were said, each once.
    notes: Vec<String>,
    /// The run's own login was refused and another taken.
    login_refused: Option<LoginRefused>,
    /// The device was dialled: every refusal comes before this.
    dialled: bool,
}

impl Along {
    fn note(&mut self, text: String) {
        if !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }

    /// Hears one thing said while the device is asked, and gives back what
    /// the job strip shows of it, if anything: a second factor waited for,
    /// and a backup's note, which is also kept for the result. A note is
    /// shown as a backup shows it, by the device's address.
    fn hear(&mut self, event: BackupEvent) -> Option<String> {
        match event {
            BackupEvent::Ssh(SshProgress::AwaitingSecondFactor { host, .. }) => {
                Some(format!("Waiting for a second factor at {host}"))
            }
            BackupEvent::Note { address, text } => {
                let shown = format!("{address}: {text}");
                self.note(text);
                Some(shown)
            }
            BackupEvent::LoginRefused(which) => {
                self.login_refused = Some(which);
                None
            }
            _ => None,
        }
    }

    /// How the device was dialled when the asking failed: telnet where
    /// telnet alone was asked for or was fallen back to, SSH otherwise,
    /// and nothing where it was stopped before any dialling.
    fn dialled_over(&self, asked: corelens_discover::crawl::Transport) -> Option<&'static str> {
        use corelens_discover::crawl::Transport;
        if !self.dialled {
            return None;
        }
        let telnet = asked == Transport::Telnet || self.notes.iter().any(|n| n == TRYING_TELNET);
        Some(if telnet { TELNET } else { SSH })
    }
}

/// An address a device is dialled at: a name or an address and nothing
/// that could be more.
fn plain_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_'))
}

/// A sentence with its full stop, whether or not it came with one.
fn stopped(said: &str) -> String {
    let said = said.trim_end();
    if said.ends_with(['.', '?', '!', ')']) {
        said.to_string()
    } else {
        format!("{said}.")
    }
}

/// How a failed asking is told to the person, and what the ledger calls
/// it. The ledger's word never holds what a device said.
fn told(e: &RereadError, name: &str) -> (String, &'static str) {
    match e {
        RereadError::Cancelled => (
            format!(
                "The comparison with {name} was stopped. The session is closed and nothing was kept."
            ),
            "cancelled",
        ),
        RereadError::NotAllowed(_) => (e.to_string(), "command not allowed"),
        RereadError::TooMany(_) => (e.to_string(), "too many commands"),
        RereadError::Connect { error, said } if matches!(**error, SshError::AuthFailed { .. }) => (
            format!("The device refused the login. {} Nothing was compared.", stopped(said)),
            "login refused",
        ),
        RereadError::Connect { said, .. } => (
            format!("The device was not reached. {} Nothing was compared.", stopped(said)),
            "not reached",
        ),
        RereadError::Device(why) => (
            format!(
                "The device answered an error: {} Nothing was compared.",
                stopped(&corelens_discover::ssh::without_os_codes(why).0)
            ),
            "device answered an error",
        ),
    }
}

/// Compares one capture with what its device answers now.
///
/// Refused while view only, by the policy's telnet switch as a backup is,
/// for a capture of another project, for a path that leaves the backup
/// folder, for a capture whose command is not one that only reads, and
/// for one that lists more commands than a device is asked again at once:
/// each before any login is read or anything is dialled.
#[tauri::command]
pub async fn compare_capture_live(
    state: State<'_, AppState>,
    input: CompareLiveInput,
    credentials: CredentialInput,
    stamp: String,
    project_id: String,
) -> CmdResult<LiveComparison> {
    compare_in(&state, &HELD, input, credentials, stamp, project_id).await
}

/// [`compare_capture_live`], holding the answer in `held`.
pub(crate) async fn compare_in(
    state: &AppState,
    held: &Held,
    input: CompareLiveInput,
    credentials: CredentialInput,
    stamp: String,
    project_id: String,
) -> CmdResult<LiveComparison> {
    crate::licence::permit(state, crate::licence::Action::Connect)?;
    crate::policy::permit_transport(input.transport.as_deref())?;
    let epoch = crate::commands::project_epoch();
    state.limiter.allow(crate::ratelimit::Job::CaptureCompare)?;
    // This project's folder and no other's, and a file inside it.
    let root = crate::discovery::backup_root(state, &project_id)?;
    let path = crate::discovery::capture_path(&root, &input.device, &input.filename)?;
    let filed = std::fs::read_to_string(&path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;

    // What the capture was taken with, from its own record; refused whole
    // where any of it is not a read, as a backup's list is.
    let what = reread_of(&input.filename, &filed).map_err(not_again)?;
    let asked: Vec<String> = match &what {
        Reread::Configuration(kind) => kind.command().map(str::to_string).into_iter().collect(),
        Reread::Show(commands) => commands.clone(),
    };
    let refused = corelens_discover::showcmd::refused(&asked);
    if !refused.is_empty() {
        return Err(RereadError::NotAllowed(refused).to_string());
    }
    let kind = match &what {
        Reread::Configuration(kind) => *kind,
        Reread::Show(_) => BackupKind::ShowCommands,
    };

    let address = input.address.trim().to_string();
    if !plain_host(&address) {
        return Err(
            "That is not an address a device is reached at: give the device an address in the project first."
                .into(),
        );
    }
    if corelens_discover::backup::stamp_in(&stamp) != Some(stamp.as_str()) {
        return Err("That is not a moment a capture is stamped with.".into());
    }
    let paging = match input.paging.as_deref() {
        None => corelens_discover::showcmd::Paging::Auto,
        Some(word) => corelens_discover::showcmd::Paging::parse(word)
            .ok_or_else(|| format!("Unknown paging choice: {word}"))?,
    };
    let file_pattern = input
        .file_pattern
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string);
    if let Some(p) = &file_pattern {
        corelens_discover::backup::check_pattern(p)
            .map_err(|why| format!("Nothing was run: {why}."))?;
    }
    if input.credential_id.is_none() && credentials.username.trim().is_empty() {
        return Err(
            "There is no login to use: choose a saved login on the backup form, or type one there. Nothing was sent."
                .into(),
        );
    }

    let target = BackupTarget {
        ssh_port: None,
        telnet_port: input.telnet_port,
        address: address.clone(),
        name: input.device.clone(),
        commands: Vec::new(),
        site: input.site.clone().unwrap_or_default().trim().to_string(),
    };
    let transport = crate::discovery::backup_transport(input.transport.as_deref());
    let telnet_port = crate::discovery::backup_telnet_port(transport, input.port);
    let shown = format!("{} ({})", target.name, target.address);
    // As the log of logins says it, with the port.
    let logged_in_at = crate::device_port::called_at(
        &target.name,
        &target.address,
        target.login_port(transport, input.port, telnet_port),
    );

    // The logins a backup offers, in a backup's order: the one chosen or
    // typed, then every other SSH login the project keeps.
    let mut saved_logins: Vec<(String, Credentials)> = Vec::new();
    for id in
        &crate::vault_commands::project_login_order(state, &[], input.credential_id.as_deref())
    {
        if !crate::vault_commands::credential_exists(state, id) {
            continue;
        }
        if let Ok(c) = crate::vault_commands::ssh_credentials(state, id) {
            crate::vault_commands::note_use(
                state,
                Some(project_id.as_str()),
                id,
                &format!("{PURPOSE} (fallback login)"),
                &logged_in_at,
            );
            saved_logins.push((id.clone(), c));
        }
    }
    let mut options = BackupOptions {
        root: root.clone(),
        ssh: SshOptions {
            port: input.port,
            // As long as a backup gives a device to print its configuration.
            command_timeout: std::time::Duration::from_secs(300),
            ..SshOptions::default()
        },
        transport,
        telnet_port,
        file_pattern: file_pattern.clone(),
        fallback_credentials: saved_logins.iter().map(|(_, c)| c.clone()).collect(),
        login_labels: crate::discovery::login_labels(
            state,
            &project_id,
            input.credential_id.as_deref(),
            &saved_logins,
        ),
        words: crate::terminal::BACKUP_WORDS,
        ..BackupOptions::default()
    };

    let store = crate::discovery::load_host_keys(state)?;
    // A job: in the job strip with its time and a Stop, and one at a time.
    // The slot empties when this returns, however it ends.
    let ticket = state.jobs.start(crate::jobs::Kind::CompareLive)?;
    let token = ticket.token();
    let progress = ticket.progress();
    progress.set(format!("Logging in to {address}"), 0, None);

    let credentials =
        crate::discovery::resolve_ssh(state, input.credential_id.as_deref(), credentials)?;
    corelens_discover::ssh::say_login_kind(
        "comparison with a backup",
        input.credential_id.is_some(),
        saved_logins.len(),
    );
    if let Some(id) = input.credential_id.as_deref() {
        saved_logins.insert(0, (id.to_string(), credentials.clone()));
    }
    let login_memory = crate::vault_commands::AcceptedLogins::load(state, &project_id);
    let (remembered, mut heard) =
        crate::discovery::remembered_for_crawl(&login_memory, &saved_logins);
    options.remembered_logins = remembered;

    // In the ledger before the device is dialled; a comparison that
    // cannot be recorded does not start.
    let typed: Vec<String> = credentials.secrets();
    crate::device_ledger::started(
        state,
        Some(project_id.as_str()),
        crate::device_ledger::CAPTURE_COMPARE_STARTED,
        json!({
            "device": shown,
            "capture": input.filename,
            "kind": kind.slug(),
            "commands": asked,
            "login": crate::device_ledger::login(state, Some(project_id.as_str()), input.credential_id.as_deref()),
            "otherLogins": options.fallback_credentials.len(),
            "transport": format!("{:?}", options.transport).to_lowercase(),
        }),
        &typed,
    )?;
    if let Some(id) = input.credential_id.as_deref() {
        crate::vault_commands::note_use(
            state,
            Some(project_id.as_str()),
            id,
            PURPOSE,
            &logged_in_at,
        );
    }

    // What the login says of itself as it goes: a second factor waited
    // for and a backup's notes (telnet tried where nothing answered on
    // SSH) are shown on the job strip, and the notes are kept to be told
    // with the result. Heard here and not by a task of its own, so that
    // everything said is heard before the result is told.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<BackupEvent>(64);
    let mut along = Along::default();
    let said = progress.clone();
    let hear = |along: &mut Along, event: BackupEvent| {
        if let Some(phase) = along.hear(event) {
            said.set(phase, 0, None);
        }
    };
    let stepped = progress.clone();
    let asking = input.device.clone();
    let dialled = std::sync::atomic::AtomicBool::new(false);
    let step = |step: RereadStep<'_>| match step {
        RereadStep::Connecting => dialled.store(true, std::sync::atomic::Ordering::Relaxed),
        RereadStep::Asking { done, total, .. } => {
            stepped.set(format!("Asking {asking}"), done as u64, Some(total as u64))
        }
    };
    let outcome = {
        let answer = read_again(
            &target,
            &credentials,
            &options,
            &what,
            paging,
            &stamp,
            Arc::clone(&store),
            &tx,
            &step,
            &token,
        );
        tokio::pin!(answer);
        loop {
            tokio::select! {
                biased;
                Some(event) = rx.recv() => hear(&mut along, event),
                outcome = &mut answer => break outcome,
            }
        }
    };
    drop(tx);
    // A note is in the channel before the asking goes on from it.
    while let Ok(event) = rx.try_recv() {
        hear(&mut along, event);
    }
    along.dialled = dialled.load(std::sync::atomic::Ordering::Relaxed);
    crate::discovery::persist_host_keys_to(state, &store);
    while let Ok(heard) = heard.try_recv() {
        crate::discovery::keep_login_outcome(state, &login_memory, &saved_logins, &heard);
    }

    // `over`: how the device was reached or dialled, `ssh` or `telnet`;
    // nothing where it was stopped before any dialling.
    let ended = |status: &str, reason: Option<&str>, sent: &[String], over: Option<&str>| {
        crate::device_ledger::ended(
            state,
            Some(project_id.as_str()),
            crate::device_ledger::CAPTURE_COMPARE_ENDED,
            json!({
                "status": status,
                "reason": reason,
                "device": shown,
                "capture": input.filename,
                "commands": sent,
                "over": over,
            }),
            &typed,
        );
    };
    let reading = match outcome {
        Ok(reading) => reading,
        Err(e) => {
            let (mut words, class) = told(&e, &input.device);
            let over = along.dialled_over(options.transport);
            match e {
                RereadError::Cancelled => ended("cancelled", None, &[], over),
                _ => ended("failed", Some(class), &[], over),
            }
            // A login sent over telnet went in clear text, accepted or not.
            if over == Some(TELNET) {
                words = format!("{words} {TELNET_TRIED}");
            }
            return Err(words);
        }
    };
    let over = if reading.telnet { TELNET } else { SSH };
    // A project closed while the device answered has nobody to show it to.
    if token.is_cancelled() || crate::commands::project_epoch() != epoch {
        ended("cancelled", None, &reading.commands, Some(over));
        let words = told(&RereadError::Cancelled, &input.device).0;
        return Err(if reading.telnet {
            format!("{words} {TELNET_TRIED}")
        } else {
            words
        });
    }
    ended("finished", None, &reading.commands, Some(over));

    let diff = config_diff(&filed, &reading.text, CONTEXT);
    let comparison = LiveComparison {
        id: uuid::Uuid::new_v4().to_string(),
        device: input.device.clone(),
        filename: input.filename.clone(),
        name: reading.name.clone(),
        address,
        kind: reading.kind.slug(),
        commands: reading.commands.clone(),
        stamp: stamp.clone(),
        ends_early: reading.ends_early,
        over,
        notes: along.notes,
        login_refused: along.login_refused,
        diff,
    };
    held.put(HeldReading {
        id: comparison.id.clone(),
        project: project_id,
        compared: input.filename,
        stamp,
        pattern: file_pattern,
        reading,
    });
    drop(ticket);
    Ok(comparison)
}

/// Writes the answer a comparison holds as an ordinary capture: the name,
/// the folder and the checks are a backup's own.
#[tauri::command(async)]
pub fn keep_live_capture(
    state: State<'_, AppState>,
    id: String,
    project_id: String,
) -> CmdResult<KeptCapture> {
    keep_in(&state, &HELD, &id, &project_id)
}

/// [`keep_live_capture`], from the answers `held` holds.
pub(crate) fn keep_in(
    state: &AppState,
    held: &Held,
    id: &str,
    project_id: &str,
) -> CmdResult<KeptCapture> {
    crate::licence::permit(state, crate::licence::Action::Edit)?;
    let root = crate::discovery::backup_root(state, project_id)?;
    let one = held
        .take(project_id, id)
        .ok_or("That answer is no longer held: compare with the device again, then keep it.")?;
    let saved = match file_reading(&root, one.pattern.as_deref(), &one.stamp, &one.reading) {
        Ok(saved) => saved,
        Err(why) => {
            // Still held: what stopped the writing may be put right.
            held.put(one);
            return Err(format!("The capture was not written: {why}."));
        }
    };
    let path = std::path::Path::new(&saved.path);
    let part = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().to_string());
    let file = part(path.file_name()).unwrap_or_default();
    let device = part(path.parent().and_then(|d| d.file_name())).unwrap_or_default();
    crate::device_ledger::ended(
        state,
        Some(project_id),
        crate::device_ledger::CAPTURE_COMPARE_KEPT,
        json!({
            "device": format!("{} ({})", saved.name, saved.address),
            "capture": one.compared,
            "kept": file,
            "kind": saved.kind.slug(),
            "unchanged": saved.unchanged,
        }),
        &[],
    );
    Ok(KeptCapture {
        device,
        file,
        path: saved.path,
        bytes: saved.bytes,
        unchanged: saved.unchanged,
        ends_early: saved.ends_early,
    })
}

/// Lets go of the answer a comparison holds. Nothing was written, and
/// nothing is.
#[tauri::command(async)]
pub fn discard_live_capture(id: String) {
    HELD.forget(&id);
}

#[cfg(test)]
mod tests;
