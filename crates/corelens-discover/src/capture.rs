//! Taking configuration backups and filing them.
//!
//! A backup is worth having only if you can trust it later, so most of this
//! module is about refusing to write things that would look like backups
//! without being them. An error message saved under a device's name is worse
//! than no file at all: the gap is obvious, the bad file is not.
//!
//! Files land in the folder the user chose, one directory per device, one
//! timestamped file per capture. Nothing else writes there and exporting never
//! touches it — a running configuration carries SNMP communities, hashed local
//! passwords and ACLs, and must not travel inside a diagram someone shares.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::{mpsc, Mutex};
use tokio_util::sync::CancellationToken;

use crate::backup::{backup_path_named, BackupKind, BackupPathError};
use crate::cli::looks_like_config;
use crate::hostkeys::HostKeyStore;
use crate::ssh::{Credentials, SshOptions, SshProgress};

/// A device to back up.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupTarget {
    /// Address to connect to.
    pub address: String,
    /// Name to file it under. The device's own name is used instead once it is
    /// known, because that is stable when an address is not.
    pub name: String,
    /// Show commands for this device only, run after the global list.
    #[serde(default)]
    pub commands: Vec<String>,
    /// The device's site, for a `{site}` in the filename pattern.
    #[serde(default)]
    pub site: String,
    /// The device's own SSH port, where it has one; without, the run's.
    #[serde(default)]
    pub ssh_port: Option<u16>,
    /// The device's own telnet port, where it has one; without, the run's.
    #[serde(default)]
    pub telnet_port: Option<u16>,
}

impl BackupTarget {
    /// The run's options for this device: on its own ports where it has
    /// any, on the run's otherwise.
    fn options(&self, run: &BackupOptions) -> BackupOptions {
        let mut own = run.clone();
        let given = |port: Option<u16>| port.filter(|p| *p != 0);
        if let Some(port) = given(self.ssh_port) {
            own.ssh.port = port;
        }
        if let Some(port) = given(self.telnet_port) {
            own.telnet_port = port;
        }
        own
    }

    /// The port a run over `transport` logs in to it on first, the run's
    /// own ports being `ssh` and `telnet`: telnet's where the run is over
    /// telnet alone, SSH's otherwise.
    pub fn login_port(&self, transport: crate::crawl::Transport, ssh: u16, telnet: u16) -> u16 {
        let (own, run) = match transport {
            crate::crawl::Transport::Telnet => (self.telnet_port, telnet),
            _ => (self.ssh_port, ssh),
        };
        own.filter(|p| *p != 0).unwrap_or(run)
    }

    /// Where it is logged in to, as the run dials it: two boxes can answer
    /// on one address at two ports.
    fn place(&self, run: &BackupOptions) -> (String, Option<u16>, Option<u16>) {
        use crate::crawl::Transport;
        let own = |port: Option<u16>, run: u16| port.filter(|p| *p != 0).unwrap_or(run);
        (
            self.address.trim().to_string(),
            (run.transport != Transport::Telnet).then(|| own(self.ssh_port, run.ssh.port)),
            (run.transport != Transport::Ssh).then(|| own(self.telnet_port, run.telnet_port)),
        )
    }
}

/// Show commands to capture alongside, or instead of, the configurations.
#[derive(Debug, Clone)]
pub struct ShowPlan {
    /// Run on every device, before its own list.
    pub commands: Vec<String>,
    /// What to send first so the output is not paged.
    pub paging: crate::showcmd::Paging,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSaved {
    pub name: String,
    pub address: String,
    /// The port it was logged in to on, where another device of the run
    /// shares its address: what tells the two apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub path: String,
    pub bytes: usize,
    pub kind: BackupKind,
    /// The previous capture was byte-identical, so this one adds nothing.
    /// Still written — a backup that silently skips is a backup you cannot
    /// prove you took — but worth saying.
    pub unchanged: bool,
    /// The configuration is of a kind that closes with one fixed line and
    /// this capture does not reach it (`cli::missing_last_line`): filed,
    /// and said to be possibly cut short.
    pub ends_early: bool,
    /// The show commands the device did not accept, as the capture marks
    /// them. Empty for a configuration.
    pub refused: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFailed {
    pub name: String,
    pub address: String,
    /// As [`BackupSaved::port`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub reason: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum BackupEvent {
    Started {
        devices: usize,
    },
    Ssh(SshProgress),
    /// A line about one device worth showing as the run goes: what was
    /// asked over SNMP, and why a device fell back to SSH.
    Note {
        address: String,
        text: String,
    },
    /// The device refused the run's own login and took another one the
    /// project keeps: whoever is trying an account has to hear of it.
    LoginRefused(LoginRefused),
    Saved(BackupSaved),
    Failed(BackupFailed),
    Finished {
        saved: usize,
        failed: usize,
        cancelled: bool,
    },
}

/// A login as it is called to the person: the name it is saved under, or
/// none for one typed for the run, and the user it logs in as. Never what
/// it is proved with.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginName {
    pub label: Option<String>,
    pub user: String,
}

/// [`BackupEvent::LoginRefused`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRefused {
    pub address: String,
    pub name: String,
    /// The run's own login.
    pub refused: LoginName,
    /// The one the device took instead.
    pub used: LoginName,
}

/// How a failure is put to the person: the application's own words for it,
/// the ones it uses wherever a device cannot be reached. Without any, what
/// the error says of itself.
#[derive(Debug, Clone, Copy)]
pub struct FailureWords {
    /// A device that was not reached or let nobody in: its address, the
    /// port dialled, and whether that was over telnet.
    pub unreached: fn(&str, u16, bool, &crate::ssh::SshError) -> String,
    /// A session that was open and failed while a command ran: the
    /// device's address, and whether it was over telnet.
    pub broken: fn(&str, bool, &crate::ssh::SshError) -> String,
}

impl Default for FailureWords {
    fn default() -> Self {
        Self {
            unreached: |_, _, _, e| e.to_string(),
            broken: |_, _, e| e.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BackupOptions {
    pub root: PathBuf,
    /// Which configurations to take. Both is the usual choice: a running
    /// config that was never saved differs from the startup one, and that
    /// difference is often the thing you wanted to know.
    pub kinds: Vec<BackupKind>,
    pub ssh: SshOptions,
    /// Serialise logins, for estates behind a push factor.
    pub second_factor: bool,
    /// Show commands as well. `None` when none were asked for.
    pub show: Option<ShowPlan>,
    /// File the device's own tables with its backup — interfaces, ARP, MAC
    /// addresses and routes — each asked the way its platform spells it.
    /// See [`table_questions`].
    pub tables: bool,
    /// How captures are named inside each device's folder. `None`
    /// is `backup::DEFAULT_PATTERN`.
    pub file_pattern: Option<String>,
    /// Logins tried, in order, on a device that refuses the run's own.
    pub fallback_credentials: Vec<Credentials>,
    /// The names the run's own login and each of `fallback_credentials`, in
    /// that order, are saved under; none for a login typed for the run.
    pub login_labels: Vec<Option<String>>,
    /// How a device that fails is put to the person.
    pub words: FailureWords,
    /// Ask each device to send its configuration over SNMP first, to the
    /// server named here, and fetch it from there. A device that cannot —
    /// no such table, a read-only credential, no answer — is backed up over
    /// SSH as usual, and the run says why. Show commands always go over a
    /// command line, SSH or telnet as `transport` says.
    pub snmp_copy: Option<SnmpBackup>,
    /// How a device's command line is reached: SSH (the default), telnet
    /// only, or telnet where nothing answers on SSH. Never telnet unless
    /// asked for: everything, the logins among it, crosses in clear text.
    pub transport: crate::crawl::Transport,
    /// The port telnet is tried on.
    pub telnet_port: u16,
    /// Set by the run for a device whose address another device of the run
    /// shares: the port that tells the two apart, for a file name the other
    /// has taken.
    pub filed_port: Option<u16>,
    /// The login each device accepted last time, in any job: offered to it
    /// ahead of the run's other logins, behind the one picked for the run;
    /// and where the run says which login each device accepts now.
    pub remembered_logins: crate::ssh::RememberedLogins,
}

/// A backup over SNMP: Cisco's configuration-copy table, and the SFTP
/// server the device is told to send to. See [`crate::snmp_backup`].
#[derive(Debug, Clone)]
pub struct SnmpBackup {
    pub copy: crate::snmp_backup::SnmpCopy,
    pub server: crate::snmp_backup::SftpServer,
    /// Asked before each device is told to send a configuration: the one
    /// write a backup makes to a device. An error leaves the device untold,
    /// and is why its configuration is read over SSH instead.
    pub before_write: Option<WriteGuard>,
}

/// What is asked before a device is told, over SNMP, to send a
/// configuration: the device as given, the name it is filed under, and
/// the configuration.
pub type WriteCheck = dyn Fn(&BackupTarget, &str, BackupKind) -> Result<(), String> + Send + Sync;

/// [`SnmpBackup::before_write`].
#[derive(Clone)]
pub struct WriteGuard(pub Arc<WriteCheck>);

impl std::fmt::Debug for WriteGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WriteGuard")
    }
}

impl Default for BackupOptions {
    fn default() -> Self {
        Self {
            root: PathBuf::new(),
            kinds: vec![BackupKind::Running],
            ssh: SshOptions::default(),
            second_factor: false,
            show: None,
            tables: false,
            file_pattern: None,
            fallback_credentials: Vec::new(),
            login_labels: Vec::new(),
            words: FailureWords::default(),
            snmp_copy: None,
            transport: crate::crawl::Transport::Ssh,
            telnet_port: 23,
            filed_port: None,
            remembered_logins: Default::default(),
        }
    }
}

#[derive(Debug, Default)]
pub struct BackupRun {
    pub saved: Vec<BackupSaved>,
    pub failed: Vec<BackupFailed>,
    pub cancelled: bool,
}

/// Writes one capture, refusing anything that is not a configuration.
///
/// Returns the path written and whether it matched the previous capture.
pub fn write_capture(
    root: &Path,
    name: &str,
    address: &str,
    stamp: &str,
    kind: BackupKind,
    contents: &str,
) -> Result<(PathBuf, bool), String> {
    write_capture_named(root, name, address, "", None, stamp, kind, contents)
}

/// `write_capture` with a site and filename pattern.
#[allow(clippy::too_many_arguments)]
pub fn write_capture_named(
    root: &Path,
    name: &str,
    address: &str,
    site: &str,
    pattern: Option<&str>,
    stamp: &str,
    kind: BackupKind,
    contents: &str,
) -> Result<(PathBuf, bool), String> {
    write_capture_at(
        root, name, address, None, site, pattern, stamp, kind, contents,
    )
}

/// `write_capture_named` for one of several devices of a run on one
/// address: `port` is the one it was logged in to on.
#[allow(clippy::too_many_arguments)]
fn write_capture_at(
    root: &Path,
    name: &str,
    address: &str,
    port: Option<u16>,
    site: &str,
    pattern: Option<&str>,
    stamp: &str,
    kind: BackupKind,
    contents: &str,
) -> Result<(PathBuf, bool), String> {
    // Checked before the directory is created, so a device that returns
    // rubbish does not leave an empty folder behind suggesting it was backed
    // up at some point.
    looks_like_config(contents)?;

    let _filing = filing();
    let path = kept_apart(
        backup_path_named(root, name, address, site, stamp, kind, pattern).map_err(describe)?,
        address,
        port,
    );
    let dir = path.parent().ok_or("the backup path has no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;

    // Against this device's last capture of the kind: a folder can hold
    // another device's of the same name, and that one's is not the last.
    let unchanged = list_captures(root, name, address)
        .into_iter()
        .filter(|p| {
            p.file_name()
                .is_some_and(|f| f.to_string_lossy().contains(kind.slug()))
        })
        .find(|p| {
            let whose = crate::compare::owner_in(
                &p.file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default(),
            );
            whose.is_empty() || whose == address
        })
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|previous| same_configuration(&previous, contents))
        .unwrap_or(false);

    write_private(&path, contents)
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    restrict_permissions(&path);

    Ok((path, unchanged))
}

/// Writes a show-commands capture.
///
/// Not held to `looks_like_config`, which would refuse every one of them — a
/// route table is not a configuration and is not meant to be. `unchanged` is
/// always false: show output carries clocks, uptimes and counters, so two
/// captures are never byte-identical and claiming otherwise would be noise.
pub fn write_show_capture(
    root: &Path,
    name: &str,
    address: &str,
    site: &str,
    pattern: Option<&str>,
    stamp: &str,
    contents: &str,
) -> Result<BackupSaved, String> {
    write_show_capture_at(root, name, address, None, site, pattern, stamp, contents)
}

/// `write_show_capture` for one of several devices of a run on one address.
#[allow(clippy::too_many_arguments)]
fn write_show_capture_at(
    root: &Path,
    name: &str,
    address: &str,
    port: Option<u16>,
    site: &str,
    pattern: Option<&str>,
    stamp: &str,
    contents: &str,
) -> Result<BackupSaved, String> {
    if contents.trim().is_empty() {
        return Err("there was nothing to write".into());
    }
    let _filing = filing();
    let path = kept_apart(
        backup_path_named(
            root,
            name,
            address,
            site,
            stamp,
            BackupKind::ShowCommands,
            pattern,
        )
        .map_err(describe)?,
        address,
        port,
    );
    let dir = path.parent().ok_or("the backup path has no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    // A FortiGate's tunnel list prints the keys its SAs encrypt with now;
    // they are not a configuration's to keep, and are not written.
    let contents = crate::fortigate_ipsec::mask_sa_keys(contents);
    let contents = contents.as_str();
    write_private(&path, contents)
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    // Show output can carry secrets too — `show running-config` in a list is
    // exactly as sensitive as the backup of it.
    restrict_permissions(&path);
    Ok(BackupSaved {
        name: name.to_string(),
        address: address.to_string(),
        port,
        path: path.to_string_lossy().to_string(),
        bytes: contents.len(),
        kind: BackupKind::ShowCommands,
        unchanged: false,
        ends_early: false,
        refused: crate::showcmd::sections(contents)
            .into_iter()
            .filter(|s| s.rejected)
            .map(|s| s.command)
            .collect(),
    })
}

/// Held from choosing a capture's file name until it is written.
///
/// Devices are backed up side by side, and two that call themselves the
/// same can be filed at the same moment: each looked for a file of the
/// other's, found none, and both wrote the one name. Choosing and writing
/// are short and on the disk, so one at a time costs nothing a person sees.
fn filing() -> std::sync::MutexGuard<'static, ()> {
    static FILING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    FILING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Where a capture goes when the place it was to go is taken.
///
/// A capture never replaces another of its own run. Two devices that call
/// themselves the same share a folder, and under a file-name pattern with no
/// `{address}` in it they share a file name as well: the second was written
/// over the first, and both were reported saved. A file already there whose
/// name does not carry this device's address is taken to be another
/// device's, and this one is filed beside it with the address added.
///
/// Two devices of a run can also share the address, at two ports: `port`
/// is then this one's, and the second is filed with it in the name.
fn kept_apart(path: PathBuf, address: &str, port: Option<u16>) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let Some(tag) = crate::backup::safe_component(address) else {
        return path;
    };
    let file = path
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    let more = match (file.contains(&tag), port) {
        // Its own name says whose it is: this device, captured again.
        (true, None) => return path,
        (true, Some(port)) => format!("port{port}"),
        (false, None) => tag,
        (false, Some(port)) => format!("{tag}-port{port}"),
    };
    let named = match file.rsplit_once('.') {
        Some((stem, extension)) => format!("{stem}-{more}.{extension}"),
        None => format!("{file}-{more}"),
    };
    path.with_file_name(named)
}

/// Writes a file only its owner can read, from before anything is in it.
fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        how.mode(0o600);
    }
    let mut file = how.open(path)?;
    // One that was there keeps the permissions it had.
    restrict_permissions(path);
    file.write_all(contents.as_bytes())
}

/// Configurations contain secrets, so a backup is readable by its owner only.
///
/// Best effort: on Windows the file inherits the folder's ACL, which is the
/// platform's own answer to the same question, and there is nothing sensible to
/// do if the call fails.
///
/// A file this writes whole is made that way ([`write_private`]), never
/// readable first and restricted after.
fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn describe(e: BackupPathError) -> String {
    e.to_string()
}

/// Every capture for one device, newest first.
pub fn list_captures(root: &Path, name: &str, address: &str) -> Vec<PathBuf> {
    let Ok(dir) = crate::backup::device_dir(root, name, address) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().map(|e| e == "txt").unwrap_or(false))
        .collect();
    // Ordered by the stamp inside the name, wherever a filename pattern put it
    // — `{site}_{stamp}` must not sort by site. The name breaks ties
    // and orders anything without a stamp.
    let key = |p: &PathBuf| {
        let f = p
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        (crate::backup::stamp_in(&f).map(str::to_string), f)
    };
    files.sort_by_key(key);
    files.reverse();
    files
}

/// The kind a capture's file name carries, matched anywhere in the name
/// because a filename pattern decides where `{kind}` goes.
fn kind_in(filename: &str) -> Option<BackupKind> {
    [
        BackupKind::Running,
        BackupKind::Startup,
        BackupKind::ShowCommands,
        BackupKind::Session,
    ]
    .into_iter()
    .find(|k| filename.contains(k.slug()))
}

/// One capture in a device's history.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureHistory {
    /// The file name, which is what the other capture commands take.
    pub file: String,
    pub stamp: Option<String>,
    /// `running-config`, `startup-config`, `show-commands` or `session`.
    pub kind: Option<String>,
    pub bytes: u64,
    /// The next older capture of the same kind, if there is one — the thing a
    /// diff of this one is against.
    pub previous: Option<String>,
    /// Whether this capture differs from `previous`. `None` for the first of
    /// its kind, which has nothing to differ from.
    pub changed: Option<bool>,
    /// The newest capture of the same kind and the same device, where that
    /// is another capture than this one: found by the rule `previous` is,
    /// so the two never disagree on whose a capture is.
    pub newest: Option<String>,
    /// Why this capture cannot be asked of its device again; `None` where
    /// it can ([`reread_of`]).
    pub not_again: Option<NotAgain>,
    /// The address the capture's own record names for its device
    /// ([`address_of`]); `None` where it names none.
    pub address: Option<String>,
}

/// What a capture already filed was taken with, for asking its device the
/// same again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reread {
    /// One configuration, by the command its kind is read with.
    Configuration(BackupKind),
    /// The commands a show-commands capture lists, in its order.
    Show(Vec<String>),
}

/// Why a file in a device's folder cannot be asked of the device again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NotAgain {
    /// A terminal session's log: what a person typed, and no one command.
    Session,
    /// Its name says no kind of capture: a file put there by hand.
    Unnamed,
    /// A show-commands file that names no command.
    NoCommands,
    /// A show-commands file that names more commands than one device is
    /// asked again at once ([`MAX_REREAD_COMMANDS`]).
    TooManyCommands,
}

/// What `filename`, holding `text`, was taken with: read from the capture's
/// own record, which is the kind in its name and, for show commands, the
/// command over each of its sections. `text` is read for show commands only.
pub fn reread_of(filename: &str, text: &str) -> Result<Reread, NotAgain> {
    match kind_in(filename) {
        Some(kind @ (BackupKind::Running | BackupKind::Startup)) => Ok(Reread::Configuration(kind)),
        Some(BackupKind::ShowCommands) => {
            let listed: Vec<String> = crate::showcmd::sections(text)
                .into_iter()
                .map(|s| s.command)
                .collect();
            let commands = crate::showcmd::plan_for(&listed, &[]);
            if commands.is_empty() {
                Err(NotAgain::NoCommands)
            } else if commands.len() > MAX_REREAD_COMMANDS {
                Err(NotAgain::TooManyCommands)
            } else {
                Ok(Reread::Show(commands))
            }
        }
        Some(BackupKind::Session) => Err(NotAgain::Session),
        None => Err(NotAgain::Unnamed),
    }
}

/// The address a capture's own record names for its device: the one in its
/// file name, or, for show commands whose name carries none, the one its
/// title line gives. `None` where neither does.
pub fn address_of(filename: &str, text: &str) -> Option<String> {
    let named = crate::compare::owner_in(filename);
    if !named.is_empty() {
        return Some(named);
    }
    (kind_in(filename) == Some(BackupKind::ShowCommands))
        .then(|| crate::showcmd::heading_address(text))
        .flatten()
}

/// Every capture of one device, newest first, each flagged against the one
/// before it of the same kind.
///
/// **By bytes, not by diff.** The line diff is quadratic in the length of a
/// configuration, and a history is asked for fifty captures at a time; a
/// byte comparison answers "did it change", with the lines a device
/// rewrites at every read set aside for a configuration, and the diff is
/// drawn only for the capture somebody opens.
pub fn history(root: &Path, name: &str) -> Vec<CaptureHistory> {
    let files = list_captures(root, name, "");
    let names: Vec<String> = files
        .iter()
        .filter_map(|p| p.file_name().map(|f| f.to_string_lossy().to_string()))
        .collect();
    let kinds: Vec<Option<BackupKind>> = names.iter().map(|n| kind_in(n)).collect();
    // Whose each is: a folder can hold the captures of two devices of one
    // name, and a capture is flagged against the same device's last.
    let owners: Vec<String> = names.iter().map(|n| crate::compare::owner_in(n)).collect();
    // The same kind of capture of the same device. A name that carries no
    // address is any device's of that name: a filename pattern without
    // `{address}` writes such names, and a folder may hold both.
    let alike = |i: usize, j: usize| {
        kinds[j].is_some()
            && kinds[j] == kinds[i]
            && (owners[j] == owners[i] || owners[j].is_empty() || owners[i].is_empty())
    };
    let mut out = Vec::with_capacity(files.len());
    for (i, path) in files.iter().enumerate() {
        let previous = (i + 1..files.len()).find(|&j| alike(i, j));
        let newest = (0..i).find(|&j| alike(i, j));
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let changed = previous.map(|j| {
            let (this, that) = (std::fs::read(path).ok(), std::fs::read(&files[j]).ok());
            if this == that {
                return false;
            }
            // Different bytes. In a configuration they may differ only in
            // what the device writes anew at every read, which is not a
            // change to it; anything else filed here is compared as it is.
            match (
                kinds[i],
                this.as_deref().map(String::from_utf8_lossy),
                that.as_deref().map(String::from_utf8_lossy),
            ) {
                (Some(BackupKind::Running | BackupKind::Startup), Some(a), Some(b)) => {
                    !same_configuration(&a, &b)
                }
                _ => true,
            }
        });
        // A show-commands capture says in its own text what it was taken
        // with and from where; every other kind says it in its name.
        let text = if kinds[i] == Some(BackupKind::ShowCommands) {
            std::fs::read_to_string(path).unwrap_or_default()
        } else {
            String::new()
        };
        out.push(CaptureHistory {
            file: names[i].clone(),
            stamp: crate::backup::stamp_in(&names[i]).map(str::to_string),
            kind: kinds[i].map(|k| k.slug().to_string()),
            bytes,
            previous: previous.map(|j| names[j].clone()),
            changed,
            newest: newest.map(|j| names[j].clone()),
            not_again: reread_of(&names[i], &text).err(),
            address: address_of(&names[i], &text),
        });
    }
    out
}

/// A line of a configuration that the device writes anew by itself: the
/// time it was asked for its configuration (`!Time:` on NX-OS, `! Time:`
/// on EOS), and the clock correction an older IOS keeps rewriting.
///
/// The NX-OS line is as a Nexus prints it. The EOS form and the IOS one are
/// from the vendors' documentation and have not been met in a capture; both
/// of the time lines are comments to the device, so setting one aside
/// cannot hide a setting.
///
/// None of them is anybody's change. Compared as configuration, the first
/// made every backup of a Nexus differ from the one before it, so every
/// Nexus was "changed at last backup" and listed as changed between any
/// two runs. Kept to these: a line that says when the configuration was
/// last *changed* moves only when it was, and is compared.
pub fn rewritten_on_read(line: &str) -> bool {
    let t = line.trim_end();
    t.starts_with("!Time:") || t.starts_with("! Time:") || t.starts_with("ntp clock-period ")
}

/// A configuration without those lines, for comparing. What is filed stays
/// as the device printed it.
pub fn settled(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines().filter(|l| !rewritten_on_read(l)) {
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Whether two readings of a configuration are the same configuration.
pub fn same_configuration(a: &str, b: &str) -> bool {
    a == b
        || a.lines()
            .filter(|l| !rewritten_on_read(l))
            .eq(b.lines().filter(|l| !rewritten_on_read(l)))
}

/// Whether a device's newest configuration differs from the one before it
/// of the same kind — the "changed since last backup" badge. `None` where
/// there is nothing to compare.
///
/// The running configuration, or the startup one for a device with no
/// running configuration filed. Never the show output or a session log
/// filed beside them: each of those differs from the last by its own
/// heading, and the newest file in the folder is usually one of them.
pub fn changed_at_latest(root: &Path, name: &str) -> Option<bool> {
    let rows = history(root, name);
    [BackupKind::Running, BackupKind::Startup]
        .iter()
        .find_map(|kind| rows.iter().find(|h| h.kind.as_deref() == Some(kind.slug())))
        .and_then(|h| h.changed)
}

/// The most recent capture of one kind, if there is one.
///
/// Matched on the kind anywhere in the name rather than at its end, because a
/// filename pattern decides where `{kind}` goes.
pub fn latest_capture(root: &Path, name: &str, address: &str, kind: BackupKind) -> Option<PathBuf> {
    let slug = kind.slug();
    list_captures(root, name, address).into_iter().find(|p| {
        p.file_name()
            .map(|f| f.to_string_lossy().contains(slug))
            .unwrap_or(false)
    })
}

/// How many devices a backup works on at once, as a crawl does: enough to
/// shorten a long run several times, few enough not to load an
/// authentication server with logins.
pub const BACKUPS_AT_ONCE: usize = 4;

/// Backs up a list of devices.
///
/// Never returns an error. A device that fails is recorded and the run
/// continues, for the same reason the crawl works that way: one unreachable
/// switch must not abandon the other ninety-nine.
pub async fn run_backups(
    targets: Vec<BackupTarget>,
    credentials: Credentials,
    options: BackupOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    stamp: String,
    events: mpsc::Sender<BackupEvent>,
    cancel: CancellationToken,
) -> BackupRun {
    // One address and port is one device, logged in to once and filed once,
    // however many times it was listed — a device drawn on two pages is
    // listed twice. The first listing is kept, with the commands of the
    // others added. Two ports of one address are two devices behind a port
    // forward, and each is backed up.
    let targets = {
        let mut once: Vec<BackupTarget> = Vec::new();
        for t in targets {
            match once
                .iter_mut()
                .find(|k| k.place(&options) == t.place(&options))
            {
                Some(kept) => {
                    for c in t.commands {
                        if !kept.commands.contains(&c) {
                            kept.commands.push(c);
                        }
                    }
                }
                None => once.push(t),
            }
        }
        once
    };
    // The port that tells a device from another of the run at its address.
    let told_apart: Vec<Option<u16>> = targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let own = t.options(&options);
            targets
                .iter()
                .enumerate()
                .any(|(j, o)| i != j && o.address.trim() == t.address.trim())
                .then_some(match own.transport {
                    crate::crawl::Transport::Telnet => own.telnet_port,
                    _ => own.ssh.port,
                })
        })
        .collect();
    let _ = events
        .send(BackupEvent::Started {
            devices: targets.len(),
        })
        .await;

    let mut run = BackupRun::default();
    let auth_gate = Arc::new(Mutex::new(()));
    let serialise = Arc::new(std::sync::atomic::AtomicBool::new(options.second_factor));

    // Devices run side by side, as a crawl's do: a backup of a hundred
    // switches mostly waits on the network, and one slow login no longer
    // holds up the rest. One at a time under the second-factor tick, where
    // somebody approves each login by hand. Each device's own timeouts still
    // bound it, and Stop starts no other while those under way finish.
    let at_once = if options.second_factor {
        1
    } else {
        BACKUPS_AT_ONCE
    };
    let credentials = Arc::new(credentials);
    let options = Arc::new(options);
    let stamp: Arc<str> = Arc::from(stamp);
    let mut outcomes: Vec<Option<(Vec<BackupSaved>, Option<BackupFailed>)>> =
        (0..targets.len()).map(|_| None).collect();
    let mut running: tokio::task::JoinSet<Result<Taken, String>> = tokio::task::JoinSet::new();
    let mut index_of: std::collections::HashMap<tokio::task::Id, usize> =
        std::collections::HashMap::new();
    let mut next = 0usize;

    loop {
        while running.len() < at_once && next < targets.len() && !cancel.is_cancelled() {
            let target = targets[next].clone();
            let credentials = Arc::clone(&credentials);
            let mut own = target.options(&options);
            own.filed_port = told_apart[next];
            let options = own;
            let store = Arc::clone(&store);
            let stamp = Arc::clone(&stamp);
            let events = events.clone();
            let auth_gate = Arc::clone(&auth_gate);
            let serialise = Arc::clone(&serialise);
            // Boxed, as a crawl's visit is: every awaited call of a device's
            // backup inlined into one state machine is a large one.
            let task = running.spawn(async move {
                Box::pin(back_up_one(
                    &target,
                    &credentials,
                    &options,
                    store,
                    &stamp,
                    &events,
                    auth_gate,
                    serialise,
                ))
                .await
            });
            index_of.insert(task.id(), next);
            next += 1;
        }
        let Some(joined) = running.join_next_with_id().await else {
            break;
        };
        let (index, outcome) = match joined {
            Ok((id, outcome)) => (index_of[&id], outcome),
            Err(e) => (
                index_of[&e.id()],
                Err(format!(
                    "the backup of this device stopped unexpectedly: {e}"
                )),
            ),
        };
        let target = &targets[index];
        // The operating system's number for an error (`os error 13`) is
        // nothing to act on; what it is a number for is said in words.
        let plain = |reason: String| crate::ssh::without_os_codes(&reason).0;
        let (saved, failure) = match outcome {
            // What was asked of the device and not taken is a failure of
            // its own, whatever else was filed: a device whose show output
            // was saved and whose configuration was not read used to count
            // as saved, with nothing said.
            Ok(taken) => {
                let failure = (!taken.missing.is_empty()).then(|| BackupFailed {
                    name: target.name.clone(),
                    address: target.address.clone(),
                    port: told_apart[index],
                    reason: plain(format!("not taken: {}", taken.missing.join("; "))),
                });
                (taken.saved, failure)
            }
            Err(reason) => (
                Vec::new(),
                Some(BackupFailed {
                    name: target.name.clone(),
                    address: target.address.clone(),
                    port: told_apart[index],
                    reason: plain(reason),
                }),
            ),
        };
        // Said as each device ends; kept in the order the devices were
        // listed, so one run reads the same as the next.
        for s in &saved {
            let _ = events.send(BackupEvent::Saved(s.clone())).await;
        }
        if let Some(f) = &failure {
            let _ = events.send(BackupEvent::Failed(f.clone())).await;
        }
        outcomes[index] = Some((saved, failure));
    }
    for (saved, failure) in outcomes.into_iter().flatten() {
        run.saved.extend(saved);
        run.failed.extend(failure);
    }
    // Stop is looked at before each device is started, and pressed during
    // the last ones there is no next to look before: the run was stopped
    // all the same, and whoever starts what comes after it has to know.
    if cancel.is_cancelled() {
        run.cancelled = true;
    }
    let _ = events
        .send(BackupEvent::Finished {
            saved: run.saved.len(),
            failed: run.failed.len(),
            cancelled: run.cancelled,
        })
        .await;
    run
}

/// What one device gave: the files, and what was asked of it that it did
/// not give, each with the reason.
#[derive(Debug, Default)]
struct Taken {
    saved: Vec<BackupSaved>,
    missing: Vec<String>,
}

/// One device: over SNMP first when the run asked for that, then over SSH
/// for whatever is left — the configurations a device could not send, and
/// the show commands, which only a shell can run.
#[allow(clippy::too_many_arguments)]
async fn back_up_one(
    target: &BackupTarget,
    credentials: &Credentials,
    options: &BackupOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    stamp: &str,
    events: &mpsc::Sender<BackupEvent>,
    auth_gate: Arc<Mutex<()>>,
    serialise: Arc<std::sync::atomic::AtomicBool>,
) -> Result<Taken, String> {
    if options.root.as_os_str().is_empty() {
        return Err("no backup folder has been chosen yet".into());
    }

    let mut kinds: Vec<BackupKind> = options.kinds.clone();
    let mut saved = Vec::new();
    let mut snmp_problem: Option<String> = None;
    if let Some(snmp) = &options.snmp_copy {
        match back_up_over_snmp(target, snmp, options, Arc::clone(&store), stamp, events).await {
            Ok(mut got) => {
                saved.append(&mut got);
                // Whatever it sent is filed; the rest of the configurations
                // are not asked for again over a shell.
                kinds.clear();
            }
            Err(why) => {
                let _ = events
                    .send(BackupEvent::Note {
                        address: target.address.clone(),
                        text: crate::ssh::without_os_codes(&format!(
                            "SNMP: {why} — trying SSH instead"
                        ))
                        .0,
                    })
                    .await;
                snmp_problem = Some(why);
            }
        }
    }

    // Is a shell still needed? For the configurations SNMP did not send,
    // and for show commands, which have no SNMP equivalent.
    // The commands somebody listed for this device. The device's own
    // tables are read over a shell too, but are an extra: a run that could
    // not read them has still taken everything it was asked for.
    let commands_wanted = options
        .show
        .as_ref()
        .map(|plan| !crate::showcmd::plan_for(&plan.commands, &target.commands).is_empty())
        .unwrap_or(false);
    let show_wanted = commands_wanted || options.tables;
    if kinds.is_empty() && !show_wanted {
        return Ok(Taken {
            saved,
            missing: Vec::new(),
        });
    }
    // The configurations are filed and the shell could not be had: said
    // when commands were listed for it, noted when only the tables were.
    let without_a_shell = |saved: Vec<BackupSaved>, why: String| async move {
        if commands_wanted {
            return Taken {
                saved,
                missing: vec![format!("show-commands: {why}")],
            };
        }
        let _ = events
            .send(BackupEvent::Note {
                address: target.address.clone(),
                text: crate::ssh::without_os_codes(&format!(
                    "the device's tables were not read: {why}"
                ))
                .0,
            })
            .await;
        Taken {
            saved,
            missing: Vec::new(),
        }
    };
    if credentials.username.is_empty() && options.fallback_credentials.is_empty() {
        let why = match &snmp_problem {
            Some(p) => format!("SNMP: {p}; no SSH login was given to fall back to"),
            None => "no SSH login was given".to_string(),
        };
        return if saved.is_empty() {
            Err(why)
        } else {
            Ok(without_a_shell(saved, why).await)
        };
    }
    match back_up_over_ssh(
        target,
        credentials,
        options,
        &kinds,
        store,
        stamp,
        events,
        auth_gate,
        serialise,
    )
    .await
    {
        Ok(mut got) => {
            saved.append(&mut got.saved);
            Ok(Taken {
                saved,
                missing: got.missing,
            })
        }
        Err(ssh_problem) if saved.is_empty() => Err(match snmp_problem {
            Some(p) => format!("SNMP: {p}; SSH: {ssh_problem}"),
            None => ssh_problem,
        }),
        Err(ssh_problem) => Ok(without_a_shell(saved, format!("SSH: {ssh_problem}")).await),
    }
}

/// The device sends each configuration to the server; each is fetched back
/// and filed. A refusal of the first request is the device's answer for
/// every kind, so the rest are not asked for.
async fn back_up_over_snmp(
    target: &BackupTarget,
    snmp: &SnmpBackup,
    options: &BackupOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    stamp: &str,
    events: &mpsc::Sender<BackupEvent>,
) -> Result<Vec<BackupSaved>, String> {
    use crate::snmp_backup::{file_name, request_copy, system_name, CopyError};

    // The device's own name, as the SSH path uses the prompt's.
    let name = system_name(&target.address, &snmp.copy)
        .await
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| target.name.clone());

    let mut saved = Vec::new();
    let mut problems = Vec::new();
    for kind in options
        .kinds
        .iter()
        .filter(|k| matches!(k, BackupKind::Running | BackupKind::Startup))
    {
        let file = file_name(&name, &target.address, *kind, stamp);
        if let Some(guard) = &snmp.before_write {
            if let Err(why) = (guard.0)(target, &name, *kind) {
                problems.push(why);
                break;
            }
        }
        let _ = events
            .send(BackupEvent::Note {
                address: target.address.clone(),
                text: format!(
                    "asked over SNMP to send its {} to {}",
                    kind.slug(),
                    snmp.server.host
                ),
            })
            .await;
        let remote = match request_copy(&target.address, &snmp.copy, &snmp.server, *kind, &file)
            .await
        {
            Ok(remote) => remote,
            Err(
                e
                @ (CopyError::NoSuchTable { .. } | CopyError::Refused { .. } | CopyError::Snmp(_)),
            ) => {
                problems.push(e.to_string());
                break;
            }
            Err(e) => {
                problems.push(format!("{}: {e}", kind.slug()));
                continue;
            }
        };
        let bytes = match crate::sftp::fetch(
            &snmp.server,
            &remote,
            Arc::clone(&store),
            options.ssh.connect_timeout,
            options.ssh.auth_timeout,
            options.ssh.command_timeout,
        )
        .await
        {
            Ok(b) => b,
            Err(e) => {
                problems.push(format!("{}: {e}", kind.slug()));
                continue;
            }
        };
        let text = String::from_utf8_lossy(&bytes).to_string();
        match write_capture_at(
            &options.root,
            &name,
            &target.address,
            options.filed_port,
            &target.site,
            options.file_pattern.as_deref(),
            stamp,
            *kind,
            &text,
        ) {
            Err(why) => problems.push(format!("{}: {why}", kind.slug())),
            Ok((path, unchanged)) => saved.push(BackupSaved {
                name: name.clone(),
                address: target.address.clone(),
                port: options.filed_port,
                path: path.to_string_lossy().to_string(),
                bytes: text.len(),
                kind: *kind,
                unchanged,
                ends_early: ends_early(&name, *kind, &text),
                refused: Vec::new(),
            }),
        }
    }
    if saved.is_empty() {
        return Err(if problems.is_empty() {
            "nothing to send over SNMP".to_string()
        } else {
            problems.join("; ")
        });
    }
    for p in problems {
        let _ = events
            .send(BackupEvent::Note {
                address: target.address.clone(),
                text: p,
            })
            .await;
    }
    Ok(saved)
}

/// Why [`reach`] did not reach a device, and how it was dialled last.
struct Unreached {
    error: Box<crate::ssh::SshError>,
    telnet: bool,
    port: u16,
}

impl Unreached {
    /// The failure in the words the run uses; where a login was refused,
    /// that the project's others were as well.
    fn said(&self, address: &str, options: &BackupOptions) -> String {
        let said = (options.words.unreached)(address, self.port, self.telnet, &self.error);
        if matches!(*self.error, crate::ssh::SshError::AuthFailed { .. })
            && !options.fallback_credentials.is_empty()
        {
            format!("{said} The project's other saved logins were offered too, and refused.")
        } else {
            said
        }
    }
}

/// Reaches a device's command line the way a backup does, and says which
/// login it accepted: the run's own first, then every other saved one,
/// over SSH, telnet, or telnet where nothing answers on SSH, as
/// `options.transport` says. The host key is checked before any login is
/// sent, and what the device accepts is noted for the next job.
#[allow(clippy::too_many_arguments)]
async fn reach(
    target: &BackupTarget,
    credentials: &Credentials,
    options: &BackupOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    events: &mpsc::Sender<BackupEvent>,
    auth_gate: Arc<Mutex<()>>,
    serialise: Arc<std::sync::atomic::AtomicBool>,
) -> Result<(Cli, Credentials), Unreached> {
    let (tx, mut rx) = mpsc::channel::<SshProgress>(32);
    let forward = events.clone();
    let flag = Arc::clone(&serialise);
    tokio::spawn(async move {
        while let Some(p) = rx.recv().await {
            if matches!(p, SshProgress::AwaitingSecondFactor { .. }) {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let _ = forward.send(BackupEvent::Ssh(p)).await;
        }
    });

    let _lock = if serialise.load(std::sync::atomic::Ordering::Relaxed) {
        Some(auth_gate.lock().await)
    } else {
        None
    };
    // The run's login first, then every other saved one, until the
    // device accepts one. Of the others, the one this device accepted
    // last time goes ahead of the rest, so the ones it refused are
    // not sent to it again on every run.
    let all: Vec<Credentials> = std::iter::once(credentials.clone())
        .chain(options.fallback_credentials.iter().cloned())
        .collect();
    let mut order: Vec<&Credentials> = all.iter().collect();
    let ports = match options.transport {
        crate::crawl::Transport::Telnet => vec![options.telnet_port],
        crate::crawl::Transport::Ssh => vec![options.ssh.port],
        crate::crawl::Transport::SshThenTelnet => vec![options.ssh.port, options.telnet_port],
    };
    let offer = options.remembered_logins.offer(
        (&target.address, &ports),
        Some(target.name.as_str()),
        &mut order,
        1,
    );
    if offer.remembered_first() {
        crate::say!(
            crate::debuglog::Area::Ssh,
            "{}: the login it accepted last time is offered ahead of the run's other logins",
            target.address
        );
    }
    // Where each login offered stands among them all, for its name.
    let places: Vec<usize> = order
        .iter()
        .map(|l| all.iter().position(|a| std::ptr::eq(a, *l)).unwrap_or(0))
        .collect();
    let logins: Vec<Credentials> = order.into_iter().cloned().collect();
    use crate::crawl::Transport;
    let mut telnet = options.transport == Transport::Telnet;
    let reached = match options.transport {
        Transport::Telnet => telnet_first_accepted(&target.address, &logins, options).await,
        Transport::Ssh | Transport::SshThenTelnet => {
            use crate::ssh::SshError;
            // Each login in turn, the next only after the one before was
            // refused, as `connect_first_accepted` does; telnet only
            // where nothing answered for SSH before any login was
            // refused. A device that has refused one has an SSH server,
            // and sending that login or the next one again in clear
            // text would be worse than failing.
            let mut refused = None;
            let mut reached = None;
            for (i, login) in logins.iter().enumerate() {
                crate::ssh::say_login_offered(&target.address, i + 1, logins.len());
                match crate::ssh::Device::connect(
                    &target.address,
                    login,
                    options.ssh.clone(),
                    Arc::clone(&store),
                    Some(tx.clone()),
                )
                .await
                {
                    Ok(d) => {
                        reached = Some(Ok((Cli::Ssh(Box::new(d)), i)));
                        break;
                    }
                    Err(e @ SshError::AuthFailed { .. }) => refused = Some(e),
                    Err(SshError::Connect { .. } | SshError::ConnectTimeout { .. })
                        if options.transport == Transport::SshThenTelnet && refused.is_none() =>
                    {
                        let _ = events
                            .send(BackupEvent::Note {
                                address: target.address.clone(),
                                text: TRYING_TELNET.into(),
                            })
                            .await;
                        telnet = true;
                        reached =
                            Some(telnet_first_accepted(&target.address, &logins, options).await);
                        break;
                    }
                    Err(e) => {
                        reached = Some(Err(e));
                        break;
                    }
                }
            }
            reached.unwrap_or_else(|| {
                Err(refused.unwrap_or(SshError::AuthFailed {
                    host: target.address.clone(),
                }))
            })
        }
    };
    // What the device accepted is the first the next job offers it; a
    // device that refused every login is no longer remembered as
    // accepting one. One that did not answer changes nothing.
    match &reached {
        Ok((device, taken)) => {
            let port = match device {
                Cli::Ssh(_) => options.ssh.port,
                Cli::Telnet(_) => options.telnet_port,
            };
            offer.accepted(device.hostname(), port, &logins[*taken])
        }
        Err(crate::ssh::SshError::AuthFailed { .. }) => offer.refused(),
        Err(_) => {}
    }
    let (device, taken) = reached.map_err(|error| Unreached {
        error: Box::new(error),
        telnet,
        port: if telnet {
            options.telnet_port
        } else {
            options.ssh.port
        },
    })?;
    // Another login than the run's own was taken: only after the device had
    // refused that one, which is offered first.
    if taken > 0 && !credentials.username.is_empty() {
        let named = |at: usize| LoginName {
            label: options.login_labels.get(at).cloned().flatten(),
            user: all[at].username.clone(),
        };
        let _ = events
            .send(BackupEvent::LoginRefused(LoginRefused {
                address: target.address.clone(),
                name: match device.hostname() {
                    "" => target.name.clone(),
                    own => own.to_string(),
                },
                refused: named(places[0]),
                used: named(places[taken]),
            }))
            .await;
    }
    crate::say!(
        crate::debuglog::Area::Ssh,
        "{}: backing up over {}",
        target.address,
        over(&device)
    );
    Ok((device, logins[taken].clone()))
}

/// The command one kind of configuration is read with on the platform at
/// the other end: `None` for a kind that is no configuration, and the
/// reason where the platform keeps no such configuration.
fn configuration_command(
    kind: BackupKind,
    fortios: bool,
    ftd: bool,
) -> Option<Result<&'static str, &'static str>> {
    match (fortios, kind) {
        // FortiOS has no running-config, and only the one
        // configuration; Read whole, defaults included.
        (true, BackupKind::Running) => Some(Ok("show full-configuration")),
        (true, BackupKind::Startup) => Some(Err(
            "FortiOS keeps one configuration; the running one is the backup",
        )),
        (false, BackupKind::Startup) if ftd => Some(Err(
            "an FTD has no startup configuration of its own; the running one is the backup",
        )),
        _ => kind.command().map(Ok),
    }
}

/// Why a configuration is not read from a device that stayed in user mode.
const USER_MODE: &str =
    "the device stayed in user mode; a configuration cannot be read without enable";

#[allow(clippy::too_many_arguments)]
async fn back_up_over_ssh(
    target: &BackupTarget,
    credentials: &Credentials,
    options: &BackupOptions,
    kinds: &[BackupKind],
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    stamp: &str,
    events: &mpsc::Sender<BackupEvent>,
    auth_gate: Arc<Mutex<()>>,
    serialise: Arc<std::sync::atomic::AtomicBool>,
) -> Result<Taken, String> {
    let (device, accepted) = reach(
        target,
        credentials,
        options,
        store,
        events,
        auth_gate,
        serialise,
    )
    .await
    .map_err(|e| e.said(&target.address, options))?;
    let (mut device, credentials) = (device, &accepted);
    let telnet = matches!(device, Cli::Telnet(_));

    // A configuration cannot be read from user mode. Escalating first turns a
    // file full of "% Invalid input" into an honest failure. FortiOS has no
    // `enable`: its `$` is a read-only profile, which may read what it is
    // allowed to see, and what comes back is judged like any capture.
    let fortios = crate::cli::is_fortios_prompt(device.prompt());
    // An FTD's `>` has no `enable` either, and reads its configuration as
    // it is.
    let ftd = crate::cli::is_ftd_prompt(device.prompt());
    let enabled = fortios
        || ftd
        || device
            .enable(credentials.enable_password.as_ref())
            .await
            .unwrap_or(false);

    // The commands this device gets, if any were asked for.
    // The device's tables count as something asked for, with or without a list.
    let show = {
        let commands = options
            .show
            .as_ref()
            .map(|plan| crate::showcmd::plan_for(&plan.commands, &target.commands))
            .unwrap_or_default();
        let paging = options
            .show
            .as_ref()
            .map(|plan| plan.paging)
            .unwrap_or(crate::showcmd::Paging::Auto);
        (!commands.is_empty() || options.tables).then_some((commands, paging))
    };

    // User mode is only fatal when there is nothing else to do. Most show
    // commands run without enable, so a run that asked for them still has
    // work here even when the configurations do not.
    if !enabled && show.is_none() {
        device.close().await;
        return Err(USER_MODE.into());
    }

    // The device's own name beats whatever the caller passed: it is what the
    // device calls itself, and it stays the same when an address does not.
    let name = {
        let h = device.hostname();
        if h.is_empty() {
            target.name.clone()
        } else {
            h.to_string()
        }
    };

    let mut saved = Vec::new();
    // What was asked for and could not be taken, apart from what the
    // platform does not have: the first is a failure, the second a remark.
    let mut problems = Vec::new();
    let mut remarks = Vec::new();
    for kind in kinds {
        let command = match configuration_command(*kind, fortios, ftd) {
            None => continue,
            Some(Err(why)) => {
                remarks.push(format!("{}: {why}", kind.slug()));
                continue;
            }
            Some(Ok(c)) => c,
        };
        if !enabled {
            problems.push(format!("{}: {USER_MODE}", kind.slug()));
            continue;
        }
        match device.run(command).await {
            Err(e) => problems.push(format!(
                "{}: {}",
                kind.slug(),
                (options.words.broken)(&target.address, telnet, &e)
            )),
            Ok(text) => match write_capture_at(
                &options.root,
                &name,
                &target.address,
                options.filed_port,
                &target.site,
                options.file_pattern.as_deref(),
                stamp,
                *kind,
                &text,
            ) {
                Err(why) => problems.push(format!("{}: {why}", kind.slug())),
                Ok((path, unchanged)) => saved.push(BackupSaved {
                    name: name.clone(),
                    address: target.address.clone(),
                    port: options.filed_port,
                    path: path.to_string_lossy().to_string(),
                    bytes: text.len(),
                    kind: *kind,
                    unchanged,
                    ends_early: ends_early(&name, *kind, &text),
                    refused: Vec::new(),
                }),
            },
        }
    }
    if let Some((commands, paging)) = show {
        match capture_show(
            &mut device,
            options,
            &name,
            target,
            stamp,
            &commands,
            paging,
            enabled,
        )
        .await
        {
            Ok(one) => saved.push(one),
            // The tables alone are an extra, and a platform with none of
            // them is not a device that failed.
            Err(why) if commands.is_empty() => remarks.push(format!("tables: {why}")),
            Err(why) => problems.push(format!("show-commands: {why}")),
        }
    }
    device.close().await;

    if saved.is_empty() {
        problems.append(&mut remarks);
        return Err(problems.join("; "));
    }
    for text in remarks {
        let _ = events
            .send(BackupEvent::Note {
                address: target.address.clone(),
                text,
            })
            .await;
    }
    Ok(Taken {
        saved,
        missing: problems,
    })
}

/// What a run says of a device that did not answer on SSH and is tried over
/// telnet because the run allows it ([`BackupEvent::Note`]): said before
/// telnet is dialled, so whoever hears it knows a login went in clear text
/// even where the device then refused it.
pub const TRYING_TELNET: &str = "nothing answered on SSH; trying telnet, in clear text";

/// A device's command line, reached over SSH or over telnet. What is asked
/// of it and how the answer is judged are the same either way.
enum Cli {
    Ssh(Box<crate::ssh::Device>),
    Telnet(Box<crate::telnet::TelnetDevice>),
}

impl Cli {
    async fn run(&mut self, command: &str) -> Result<String, crate::ssh::SshError> {
        match self {
            Cli::Ssh(d) => d.run(command).await,
            Cli::Telnet(d) => d.run(command).await,
        }
    }

    async fn enable(
        &mut self,
        password: Option<&crate::ssh::Secret>,
    ) -> Result<bool, crate::ssh::SshError> {
        match self {
            Cli::Ssh(d) => d.enable(password).await,
            Cli::Telnet(d) => d.enable(password).await,
        }
    }

    fn prompt(&self) -> &crate::cli::Prompt {
        match self {
            Cli::Ssh(d) => &d.prompt,
            Cli::Telnet(d) => &d.prompt,
        }
    }

    fn hostname(&self) -> &str {
        match self {
            Cli::Ssh(d) => d.hostname(),
            Cli::Telnet(d) => d.hostname(),
        }
    }

    async fn close(self) {
        match self {
            Cli::Ssh(d) => d.close().await,
            Cli::Telnet(d) => d.close().await,
        }
    }
}

/// Logs in over telnet with each login in turn, the next only after the
/// one before was refused: a device that does not answer is not asked
/// again with another password in the clear.
async fn telnet_first_accepted(
    address: &str,
    logins: &[Credentials],
    options: &BackupOptions,
) -> Result<(Cli, usize), crate::ssh::SshError> {
    let mut refused = None;
    for (i, login) in logins.iter().enumerate() {
        match crate::telnet::TelnetDevice::connect(
            address,
            options.telnet_port,
            login,
            options.ssh.connect_timeout,
            options.ssh.command_timeout,
        )
        .await
        {
            Ok(d) => return Ok((Cli::Telnet(Box::new(d)), i)),
            Err(e @ crate::ssh::SshError::AuthFailed { .. }) => refused = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(refused.unwrap_or(crate::ssh::SshError::AuthFailed {
        host: address.to_string(),
    }))
}

/// Whether a backup failed because of how it connected or what happened
/// after: the first names telnet where telnet was used.
fn over(cli: &Cli) -> &'static str {
    match cli {
        Cli::Ssh(_) => "SSH",
        Cli::Telnet(_) => "telnet",
    }
}

/// Whether a configuration just filed stops short of the line its kind
/// closes with; noted in the log by name, never by content.
fn ends_early(name: &str, kind: BackupKind, text: &str) -> bool {
    match crate::cli::missing_last_line(text) {
        Some(line) => {
            crate::say!(
                crate::debuglog::Area::Ssh,
                "{name}: the {} configuration does not close with `{line}`; filed, and marked as possibly cut short",
                kind.slug(),
            );
            true
        }
        None => false,
    }
}

/// One of a device's own tables, as a backup asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableQuestion {
    pub what: &'static str,
    /// The command, each way a platform of this family may spell it.
    pub spellings: Vec<String>,
    /// Ask every spelling (IPv4 and IPv6 routes are two tables), or stop at
    /// the first the device answers.
    pub every: bool,
}

/// The tables a backup files beside a configuration, for the platform a
/// version text names: interfaces, ARP, MAC addresses, routes. The commands
/// are the platform's own, the ones the dialects already hold — vendor fact,
/// nobody's list — and only those that read: one that `check_read_only`
/// would refuse is left out.
pub fn table_questions(version: &str) -> Vec<TableQuestion> {
    let reads = |commands: Vec<String>| -> Vec<String> {
        let mut kept: Vec<String> = Vec::new();
        for c in commands {
            if crate::showcmd::check_read_only(&c).is_ok() && !kept.contains(&c) {
                kept.push(c);
            }
        }
        kept
    };
    let own = |c: &[&str]| c.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    let tables = if crate::fortios::rejected_command(version) {
        vec![
            TableQuestion {
                what: "interfaces",
                spellings: own(&["get system interface"]),
                every: false,
            },
            TableQuestion {
                what: "arp",
                spellings: own(&["get system arp"]),
                every: false,
            },
            TableQuestion {
                what: "routes",
                spellings: own(&["get router info routing-table all"]),
                every: false,
            },
        ]
    } else {
        let d = crate::dialect::dialect_for(version);
        let family = d.family();
        // NX-OS answers its interface and route commands for the default
        // VRF alone, and a leaf keeps its SVIs, its management port and
        // every tenant's routes in others. Every VRF is asked for first;
        // the plain spelling stays behind it for a release that refuses.
        let nxos = family == crate::dialect::Family::CiscoNxOs;
        let mut interfaces: Vec<String> = d
            .interface_readings()
            .iter()
            .map(|r| r.command.to_string())
            .collect();
        if nxos {
            interfaces.insert(0, "show ip interface brief vrf all".to_string());
        }
        if crate::arubasw::is_arubaos_switch(version) {
            interfaces.push("show ip".to_string());
        }
        let mut tables = vec![
            TableQuestion {
                what: "interfaces",
                spellings: interfaces,
                every: false,
            },
            TableQuestion {
                what: "arp",
                spellings: own(d.arp_commands()),
                every: false,
            },
            TableQuestion {
                what: "mac addresses",
                spellings: d
                    .mac_table_readings()
                    .iter()
                    .map(|r| r.command.to_string())
                    .collect(),
                every: false,
            },
        ];
        if nxos {
            // IPv4 and IPv6 are two tables, each asked once: all VRFs, or
            // the default alone where that is all the device will give.
            for plain in d.route_commands() {
                let what = if plain.contains("ipv6") {
                    "ipv6 routes"
                } else {
                    "routes"
                };
                tables.push(TableQuestion {
                    what,
                    spellings: vec![format!("{plain} vrf all"), plain.to_string()],
                    every: false,
                });
            }
        } else {
            let mut routes = own(d.route_commands());
            // IOS prints its global table for `show ip route` and its VRFs'
            // only when asked; one more table, after the global ones.
            if family == crate::dialect::Family::CiscoIos {
                if let Some(all) = d.vrf().all_command() {
                    routes.push(all.to_string());
                }
            }
            tables.push(TableQuestion {
                what: "routes",
                spellings: routes,
                every: true,
            });
        }
        tables
    };
    tables
        .into_iter()
        .map(|t| TableQuestion {
            spellings: reads(t.spellings),
            ..t
        })
        .filter(|t| !t.spellings.is_empty())
        .collect()
}

/// Runs a device's show commands and files them as one capture.
///
/// The read-only check is repeated here as well as at the interface boundary:
/// `run_backups` is a public function, and the promise that nothing in a list
/// changes a device has to hold whoever calls it.
#[allow(clippy::too_many_arguments)]
async fn capture_show(
    device: &mut Cli,
    options: &BackupOptions,
    name: &str,
    target: &BackupTarget,
    stamp: &str,
    commands: &[String],
    paging: crate::showcmd::Paging,
    enabled: bool,
) -> Result<BackupSaved, String> {
    use crate::showcmd::Section;

    set_paging(device, paging).await;

    let mut sections = Vec::with_capacity(commands.len());
    // The device's own tables first, each the way its platform spells it.
    // A spelling the device refuses is not filed: the next one is tried, and
    // a table it has no command for is simply not there.
    if options.tables {
        let mut probe = crate::dialect::VersionProbe::new();
        while let Some(command) = probe.next_command() {
            probe.answered(device.run(command).await.unwrap_or_default());
        }
        let version = probe.into_banner();
        for table in table_questions(&version) {
            for command in &table.spellings {
                // One the list below asks anyway is asked once, there.
                if commands
                    .iter()
                    .any(|c| c.trim().eq_ignore_ascii_case(command))
                {
                    break;
                }
                let Ok(text) = device.run(command).await else {
                    continue;
                };
                if text.trim().is_empty()
                    || crate::stacking::command_rejected(&text)
                    || crate::fortios::rejected_command(&text)
                {
                    continue;
                }
                sections.push(Section {
                    command: command.clone(),
                    output: text,
                    rejected: false,
                });
                if !table.every {
                    break;
                }
            }
        }
    }
    ask_listed(device, commands, &mut sections, &|_, _| {}).await;
    let text = show_text(name, &target.address, stamp, &sections, enabled)?;
    write_show_capture_at(
        &options.root,
        name,
        &target.address,
        options.filed_port,
        &target.site,
        options.file_pattern.as_deref(),
        stamp,
        &text,
    )
}

/// Sets the session's pager the way `paging` says, before a list is asked.
async fn set_paging(device: &mut Cli, paging: crate::showcmd::Paging) {
    for setup in paging.setup_commands() {
        // A platform that does not know its own pager command is not a reason
        // to stop: `--More--` is still answered as it arrives.
        let _ = device.run(setup).await;
    }
}

/// Asks a device each listed command in turn and adds what came back to
/// `sections`, a command that is not a read being noted and never sent.
/// `before` hears each command's place in the list as it is about to go.
async fn ask_listed(
    device: &mut Cli,
    commands: &[String],
    sections: &mut Vec<crate::showcmd::Section>,
    before: &(dyn Fn(usize, &str) + Send + Sync),
) {
    use crate::showcmd::{check_read_only, Section};
    for (i, command) in commands.iter().enumerate() {
        let shell = crate::showcmd::is_a_shell_prompt(&device.prompt().text)
            .then(|| crate::showcmd::acts_in_a_shell(command))
            .flatten();
        if let Err(why) = check_read_only(command).and_then(|()| shell.map_or(Ok(()), Err)) {
            sections.push(Section {
                command: command.clone(),
                output: format!("(not sent: {why})"),
                rejected: true,
            });
            continue;
        }
        before(i, command);
        match device.run(command).await {
            Ok(text) => sections.push(Section {
                rejected: crate::stacking::command_rejected(&text),
                command: command.clone(),
                output: text,
            }),
            Err(e) => sections.push(Section {
                command: command.clone(),
                output: format!("(did not complete: {e})"),
                rejected: true,
            }),
        }
    }
}

/// The text of a show-commands capture: every section under its heading,
/// and a first line that says so where the device stayed in user mode. An
/// error where the device accepted none of them.
fn show_text(
    name: &str,
    address: &str,
    stamp: &str,
    sections: &[crate::showcmd::Section],
    enabled: bool,
) -> Result<String, String> {
    if sections.iter().all(|s| s.rejected) {
        return Err("the device accepted none of the show commands".into());
    }
    let text = crate::showcmd::render(name, address, stamp, sections);
    Ok(if enabled {
        text
    } else {
        format!(
            "# Ran in user mode — the device refused enable, so commands that need privilege may be refused\n{text}"
        )
    })
}

/// What a device answered when it was asked again for what a capture
/// holds: the text a backup would have filed, held by whoever asked and
/// written nowhere until [`file_reading`] is called with it.
///
/// No `Debug`: the text is a device's configuration or its tables, and is
/// not for a log line.
#[derive(Clone)]
pub struct Reading {
    /// What the device calls itself, or the name it was asked under where
    /// it says none: the folder a backup files it in.
    pub name: String,
    pub address: String,
    pub site: String,
    pub kind: BackupKind,
    /// What was sent, in order.
    pub commands: Vec<String>,
    pub text: String,
    /// A configuration that stops short of the line its kind closes with.
    pub ends_early: bool,
    /// The device was reached over telnet: the login and everything it
    /// answered crossed the network in clear text.
    pub telnet: bool,
}

/// Why a device could not be asked again.
#[derive(Debug)]
pub enum RereadError {
    /// Stopped by the person; the session is closed.
    Cancelled,
    /// A command the capture names is not one that only reads. Nothing was
    /// sent, and no connection was opened.
    NotAllowed(Vec<(String, String)>),
    /// The list holds this many commands, more than one device is asked
    /// again at once. Nothing was sent, and no connection was opened.
    TooMany(usize),
    /// The device was not reached, refused the login, or its host key is
    /// not the one known.
    Connect {
        error: Box<crate::ssh::SshError>,
        /// The failure in the words the run uses.
        said: String,
    },
    /// The device was reached and what it answered is no such capture.
    Device(String),
}

impl std::fmt::Display for RereadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RereadError::Cancelled => write!(f, "stopped before the device had answered"),
            RereadError::NotAllowed(refused) => {
                let list = refused
                    .iter()
                    .map(|(c, why)| format!("`{c}` — {why}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                write!(
                    f,
                    "Nothing was run. Only commands that read are allowed: {list}"
                )
            }
            RereadError::TooMany(listed) => write!(
                f,
                "Nothing was run. The capture lists {listed} commands, more than the {MAX_REREAD_COMMANDS} a device is asked again at once."
            ),
            RereadError::Connect { said, .. } => write!(f, "{said}"),
            RereadError::Device(why) => write!(f, "{why}"),
        }
    }
}

/// A step of [`read_again`], for whoever shows how far it has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RereadStep<'a> {
    Connecting,
    /// `command` is about to be sent: the `done`-th of `total`, from 0.
    Asking {
        command: &'a str,
        done: usize,
        total: usize,
    },
}

/// The most commands one capture is asked again for: more than any list a
/// person writes, and a bound on what a file put in the folder by hand
/// can have sent. A capture that lists more is not asked again at all
/// ([`NotAgain::TooManyCommands`]), and says so in its history.
pub const MAX_REREAD_COMMANDS: usize = 200;

/// Asks one device again for what a capture holds, and returns what it
/// answered without writing it anywhere.
///
/// The device is reached exactly as a backup reaches it ([`reach`]): the
/// same logins in the same order, the same transport, the host key checked
/// first. A configuration is read with the command a backup reads that
/// kind with on that platform and judged as a backup judges it; listed
/// commands are sent one by one, each only if it is a read, and the whole
/// list is refused before any connection where one of them is not. The
/// text is what a backup would have filed, to the byte.
///
/// The session is closed when this returns, however it returns: finished,
/// failed, or cancelled through `cancel` at any point.
#[allow(clippy::too_many_arguments)]
pub async fn read_again(
    target: &BackupTarget,
    credentials: &Credentials,
    options: &BackupOptions,
    what: &Reread,
    paging: crate::showcmd::Paging,
    stamp: &str,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    events: &mpsc::Sender<BackupEvent>,
    step: &(dyn Fn(RereadStep<'_>) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<Reading, RereadError> {
    if let Reread::Show(commands) = what {
        let refused = crate::showcmd::refused(commands);
        if !refused.is_empty() {
            return Err(RereadError::NotAllowed(refused));
        }
        if commands.len() > MAX_REREAD_COMMANDS {
            return Err(RereadError::TooMany(commands.len()));
        }
    }
    if cancel.is_cancelled() {
        return Err(RereadError::Cancelled);
    }
    // On the device's own port, as a backup of it is.
    let options = &target.options(options);
    step(RereadStep::Connecting);
    let reached = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(RereadError::Cancelled),
        r = reach(
            target,
            credentials,
            options,
            store,
            events,
            Arc::new(Mutex::new(())),
            Arc::new(std::sync::atomic::AtomicBool::new(options.second_factor)),
        ) => r,
    };
    let (mut device, accepted) = reached.map_err(|e| RereadError::Connect {
        said: e.said(&target.address, options),
        error: e.error,
    })?;
    let outcome = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(RereadError::Cancelled),
        r = ask_again(&mut device, &accepted, target, what, paging, stamp, &options.words, step) => r,
    };
    device.close().await;
    outcome
}

/// The asking in [`read_again`], on a session already open.
#[allow(clippy::too_many_arguments)]
async fn ask_again(
    device: &mut Cli,
    credentials: &Credentials,
    target: &BackupTarget,
    what: &Reread,
    paging: crate::showcmd::Paging,
    stamp: &str,
    words: &FailureWords,
    step: &(dyn Fn(RereadStep<'_>) + Send + Sync),
) -> Result<Reading, RereadError> {
    // As a backup does: see `back_up_over_ssh`.
    let fortios = crate::cli::is_fortios_prompt(device.prompt());
    let ftd = crate::cli::is_ftd_prompt(device.prompt());
    let enabled = fortios
        || ftd
        || device
            .enable(credentials.enable_password.as_ref())
            .await
            .unwrap_or(false);
    let name = {
        let h = device.hostname();
        if h.is_empty() {
            target.name.clone()
        } else {
            h.to_string()
        }
    };
    let telnet = matches!(device, Cli::Telnet(_));
    let reading = |kind, commands, text, ends_early| Reading {
        name: name.clone(),
        address: target.address.clone(),
        site: target.site.clone(),
        kind,
        commands,
        text,
        ends_early,
        telnet,
    };
    match what {
        Reread::Configuration(kind) => {
            let command = match configuration_command(*kind, fortios, ftd) {
                None => {
                    return Err(RereadError::Device(format!(
                        "{} is not a configuration a device is asked for",
                        kind.slug()
                    )))
                }
                Some(Err(why)) => return Err(RereadError::Device(why.to_string())),
                Some(Ok(c)) => c,
            };
            crate::showcmd::check_read_only(command)
                .map_err(|why| RereadError::NotAllowed(vec![(command.to_string(), why)]))?;
            if !enabled {
                return Err(RereadError::Device(USER_MODE.into()));
            }
            step(RereadStep::Asking {
                command,
                done: 0,
                total: 1,
            });
            let text = device
                .run(command)
                .await
                .map_err(|e| RereadError::Device((words.broken)(&target.address, telnet, &e)))?;
            crate::cli::looks_like_config(&text).map_err(RereadError::Device)?;
            let ends_early = ends_early(&name, *kind, &text);
            Ok(reading(*kind, vec![command.to_string()], text, ends_early))
        }
        Reread::Show(commands) => {
            set_paging(device, paging).await;
            let mut sections = Vec::with_capacity(commands.len());
            let total = commands.len();
            ask_listed(device, commands, &mut sections, &|done, command| {
                step(RereadStep::Asking {
                    command,
                    done,
                    total,
                })
            })
            .await;
            let text = show_text(&name, &target.address, stamp, &sections, enabled)
                .map_err(RereadError::Device)?;
            // What a backup leaves out of the file is left out here too.
            let text = crate::fortigate_ipsec::mask_sa_keys(&text);
            Ok(reading(
                BackupKind::ShowCommands,
                commands.clone(),
                text,
                false,
            ))
        }
    }
}

/// Files what [`read_again`] returned as an ordinary capture: through the
/// writers a backup uses, so the name, the folder, the checks and the
/// *unchanged* note are a backup's own.
///
/// It is one more capture of its device and not a backup run: its stamp is
/// the moment the device was asked, shared with no other device, and as a
/// run of its own it became the run before every later backup in *Before
/// and after*. So it is noted in its folder as kept from a comparison
/// ([`kept_from_comparison`]), and what reads runs leaves it out.
pub fn file_reading(
    root: &Path,
    pattern: Option<&str>,
    stamp: &str,
    reading: &Reading,
) -> Result<BackupSaved, String> {
    let saved = write_reading(root, pattern, stamp, reading)?;
    let path = Path::new(&saved.path);
    if let Err(why) = mark_kept(path) {
        // Unmarked, it would be taken for a run: not left behind.
        let _ = std::fs::remove_file(path);
        return Err(why);
    }
    Ok(saved)
}

/// The file in a device's folder that names the captures kept from a
/// comparison with the device, one file name a line. Not a `.txt`, so
/// nothing that lists captures takes it for one.
pub const KEPT_FROM_COMPARISON: &str = ".kept-from-comparison";

/// Notes `capture` as kept from a comparison, in its own folder.
fn mark_kept(capture: &Path) -> Result<(), String> {
    use std::io::Write;
    let (Some(dir), Some(name)) = (capture.parent(), capture.file_name()) else {
        return Err("the capture has no folder".into());
    };
    let list = dir.join(KEPT_FROM_COMPARISON);
    let _filing = filing();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&list)
        .map_err(|e| format!("could not note it in {}: {e}", list.display()))?;
    writeln!(f, "{}", name.to_string_lossy())
        .map_err(|e| format!("could not note it in {}: {e}", list.display()))?;
    restrict_permissions(&list);
    Ok(())
}

/// The file names in `dir` that were kept from a comparison with the
/// device rather than taken by a backup run.
pub fn kept_from_comparison(dir: &Path) -> std::collections::HashSet<String> {
    std::fs::read_to_string(dir.join(KEPT_FROM_COMPARISON))
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn write_reading(
    root: &Path,
    pattern: Option<&str>,
    stamp: &str,
    reading: &Reading,
) -> Result<BackupSaved, String> {
    match reading.kind {
        BackupKind::ShowCommands => write_show_capture(
            root,
            &reading.name,
            &reading.address,
            &reading.site,
            pattern,
            stamp,
            &reading.text,
        ),
        kind => {
            let (path, unchanged) = write_capture_named(
                root,
                &reading.name,
                &reading.address,
                &reading.site,
                pattern,
                stamp,
                kind,
                &reading.text,
            )?;
            Ok(BackupSaved {
                name: reading.name.clone(),
                address: reading.address.clone(),
                port: None,
                path: path.to_string_lossy().to_string(),
                bytes: reading.text.len(),
                kind,
                unchanged,
                ends_early: reading.ends_early,
                refused: Vec::new(),
            })
        }
    }
}

/// A line-level comparison of two captures.
///
/// Enough to answer "what changed between these two", which is the question a
/// pair of timestamped configurations exists to answer. Two captures of one
/// device differ in a handful of lines, so what they share at each end is
/// set aside first and only what is left is lined up: by a
/// longest-common-subsequence table while that is small, and past that by
/// the lines each side has exactly once, with the table for what lies
/// between them. A table of every pair of lines of two whole captures was
/// gigabytes for a firewall's configuration or a routing table.
/// Serialised adjacently — `{"kind": "same", "value": "..."}` — because an
/// internally tagged enum (`tag = "kind"` alone) cannot represent a newtype
/// variant holding a string. serde accepts that attribute at compile time and
/// fails at *runtime*, so `diff_captures` returned an error for every
/// comparison ever made. `content` is what the interface already expects.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum DiffLine {
    Same(String),
    Added(String),
    Removed(String),
}

/// The most pairs of lines a table is built for: four bytes each.
const MAX_TABLE_CELLS: usize = 4_000_000;

/// Compares two configurations line by line.
pub fn diff(before: &str, after: &str) -> Vec<DiffLine> {
    diff_judged(before, after).0
}

/// The comparison, and whether all of it was lined up. `false` when a
/// stretch was too long and shared too little to be: it is given as taken
/// out and put in whole, which is true of it and is not the least that
/// could be said.
pub fn diff_judged(before: &str, after: &str) -> (Vec<DiffLine>, bool) {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let mut out = Vec::new();
    let mut exact = true;
    line_up(&a, &b, &mut out, &mut exact);
    (out, exact)
}

fn line_up(a: &[&str], b: &[&str], out: &mut Vec<DiffLine>, exact: &mut bool) {
    // What the two share at each end is the same, and is most of both.
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    out.extend(a[..head].iter().map(|l| DiffLine::Same(l.to_string())));
    let (am, bm) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    if am.is_empty() || bm.is_empty() {
        out.extend(am.iter().map(|l| DiffLine::Removed(l.to_string())));
        out.extend(bm.iter().map(|l| DiffLine::Added(l.to_string())));
    } else if am.len().saturating_mul(bm.len()) <= MAX_TABLE_CELLS {
        by_table(am, bm, out);
    } else {
        by_anchors(am, bm, out, exact);
    }
    out.extend(
        a[a.len() - tail..]
            .iter()
            .map(|l| DiffLine::Same(l.to_string())),
    );
}

/// The longest common subsequence, by its table.
fn by_table(a: &[&str], b: &[&str], out: &mut Vec<DiffLine>) {
    let width = b.len() + 1;
    let mut lcs = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i * width + j] = if a[i] == b[j] {
                lcs[(i + 1) * width + j + 1] + 1
            } else {
                lcs[(i + 1) * width + j].max(lcs[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push(DiffLine::Same(a[i].to_string()));
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * width + j] >= lcs[i * width + j + 1] {
            out.push(DiffLine::Removed(a[i].to_string()));
            i += 1;
        } else {
            out.push(DiffLine::Added(b[j].to_string()));
            j += 1;
        }
    }
    out.extend(a[i..].iter().map(|l| DiffLine::Removed(l.to_string())));
    out.extend(b[j..].iter().map(|l| DiffLine::Added(l.to_string())));
}

/// Two stretches too long for a table: lined up on the lines each has
/// exactly once, kept in the order both have them, and what lies between
/// two such lines lined up in its turn. With no such line there is nothing
/// to line them up by.
fn by_anchors(a: &[&str], b: &[&str], out: &mut Vec<DiffLine>, exact: &mut bool) {
    use std::collections::HashMap;
    // For each line: how often each side has it, and where it was last seen.
    let mut seen: HashMap<&str, (usize, usize, usize, usize)> = HashMap::new();
    for (i, l) in a.iter().enumerate() {
        let e = seen.entry(l).or_default();
        e.0 += 1;
        e.1 = i;
    }
    for (j, l) in b.iter().enumerate() {
        let e = seen.entry(l).or_default();
        e.2 += 1;
        e.3 = j;
    }
    // Where each line that both have once is in `b`, in the order of `a`.
    let pairs: Vec<(usize, usize)> = a
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            seen.get(l)
                .filter(|e| e.0 == 1 && e.2 == 1)
                .map(|e| (i, e.3))
        })
        .collect();
    // The longest run of them that is in order in `b` as well.
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; pairs.len()];
    for (k, (_, j)) in pairs.iter().enumerate() {
        let at = tails.partition_point(|t| pairs[*t].1 < *j);
        before[k] = if at == 0 { None } else { Some(tails[at - 1]) };
        if at == tails.len() {
            tails.push(k);
        } else {
            tails[at] = k;
        }
    }
    let mut anchors: Vec<(usize, usize)> = Vec::new();
    let mut k = tails.last().copied();
    while let Some(at) = k {
        anchors.push(pairs[at]);
        k = before[at];
    }
    anchors.reverse();
    if anchors.is_empty() {
        *exact = false;
        out.extend(a.iter().map(|l| DiffLine::Removed(l.to_string())));
        out.extend(b.iter().map(|l| DiffLine::Added(l.to_string())));
        return;
    }
    let (mut i, mut j) = (0, 0);
    for (ai, bj) in anchors {
        line_up(&a[i..ai], &b[j..bj], out, exact);
        out.push(DiffLine::Same(a[ai].to_string()));
        i = ai + 1;
        j = bj + 1;
    }
    line_up(&a[i..], &b[j..], out, exact);
}

/// How many lines differ, for a one-line summary.
pub fn count_changes(lines: &[DiffLine]) -> (usize, usize) {
    let added = lines
        .iter()
        .filter(|l| matches!(l, DiffLine::Added(_)))
        .count();
    let removed = lines
        .iter()
        .filter(|l| matches!(l, DiffLine::Removed(_)))
        .count();
    (added, removed)
}

#[cfg(test)]
mod tests {

    /// The diff is only useful if it survives the trip to the interface.
    ///
    /// `#[serde(tag = "kind")]` on a newtype variant holding a String compiles
    /// and then fails at runtime, so every comparison came back as
    /// "cannot serialize tagged newtype variant DiffLine::Same containing a
    /// string". Testing the values alone did not notice, because the values
    /// were right.
    #[test]
    fn a_backups_tables_are_the_platforms_own_and_only_ever_read() {
        let ios = table_questions("Cisco IOS Software, Version 15.2");
        assert_eq!(
            ios.iter().map(|t| t.what).collect::<Vec<_>>(),
            vec!["interfaces", "arp", "mac addresses", "routes"]
        );
        for version in [
            "Cisco IOS Software",
            "Arista vEOS",
            "JUNOS 21.4R1",
            "Command fail. Return code -61",
            "Dell EMC Networking OS10",
            "",
        ] {
            for table in table_questions(version) {
                for c in &table.spellings {
                    assert!(
                        crate::showcmd::check_read_only(c).is_ok(),
                        "{version:?}: `{c}`"
                    );
                }
            }
        }
    }

    /// On NX-OS the interface and route commands answer for the default
    /// VRF alone, and a leaf keeps nearly everything in others: its SVIs,
    /// its management port, every tenant's routes. A backup's tables ask
    /// for all of them, and fall back to the plain spelling where a
    /// platform refuses.
    #[test]
    fn a_nexus_is_asked_for_every_vrfs_tables_and_ios_for_its_vrf_routes_too() {
        let nxos = table_questions(
            "Cisco Nexus Operating System (NX-OS) Software\n  NXOS: version 10.3(1)",
        );
        let of = |tables: &[TableQuestion], what: &str| {
            let t = tables.iter().find(|t| t.what == what).unwrap_or_else(|| {
                panic!(
                    "no `{what}` among {:?}",
                    tables.iter().map(|t| t.what).collect::<Vec<_>>()
                )
            });
            (t.spellings.clone(), t.every)
        };
        let (interfaces, _) = of(&nxos, "interfaces");
        assert_eq!(
            interfaces[..2],
            ["show ip interface brief vrf all", "show ip interface brief"]
        );
        assert_eq!(
            of(&nxos, "routes"),
            (
                vec![
                    "show ip route vrf all".to_string(),
                    "show ip route".to_string()
                ],
                false
            )
        );
        assert_eq!(
            of(&nxos, "ipv6 routes"),
            (
                vec![
                    "show ipv6 route vrf all".to_string(),
                    "show ipv6 route".to_string()
                ],
                false
            )
        );
        assert_eq!(of(&nxos, "arp").0[0], "show ip arp vrf all");

        // IOS lists every interface whatever its VRF; its VRF routes are
        // one more table, after the global ones.
        let ios = table_questions("Cisco IOS Software, Version 15.2");
        assert_eq!(
            of(&ios, "routes"),
            (
                vec![
                    "show ip route".to_string(),
                    "show ipv6 route".to_string(),
                    "show ip route vrf *".to_string()
                ],
                true
            )
        );
        assert_eq!(of(&ios, "interfaces").0, ["show ip interface brief"]);
    }

    #[test]
    fn diff_lines_serialise_the_way_the_interface_reads_them() {
        let lines = diff("a\nb\n", "a\nc\n");
        let json = serde_json::to_string(&lines).expect("a diff must be serialisable");
        assert_eq!(
            json,
            r#"[{"kind":"same","value":"a"},{"kind":"removed","value":"b"},{"kind":"added","value":"c"}]"#
        );
    }

    #[test]
    fn a_diff_of_identical_input_is_all_same() {
        let lines = diff("hostname sw1\n!\n", "hostname sw1\n!\n");
        assert!(lines.iter().all(|l| matches!(l, DiffLine::Same(_))));
        assert_eq!(count_changes(&lines), (0, 0));
    }
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("corelens-backup-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const CONFIG: &str = "version 15.2\n!\nhostname SW1\n!\ninterface Gi0/1\n!\nend";

    /// Each capture is flagged against the one before it *of its
    /// kind*, the first of a kind has nothing to differ from, and the badge
    /// reads off the newest.
    #[test]
    fn a_devices_history_flags_what_changed_against_the_previous_of_its_kind() {
        let root = temp_root("history");
        let dev = "CORE-SW-01";
        write_capture(
            &root,
            dev,
            "",
            "20260901-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        write_capture(
            &root,
            dev,
            "",
            "20260902-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        write_capture(
            &root,
            dev,
            "",
            "20260902-090100",
            BackupKind::Startup,
            CONFIG,
        )
        .unwrap();
        let edited = CONFIG.replace("Gi0/1", "Gi0/2");
        write_capture(
            &root,
            dev,
            "",
            "20260903-090000",
            BackupKind::Running,
            &edited,
        )
        .unwrap();
        // Same length, different bytes: the size shortcut must not say "same".
        let swapped = CONFIG.replace("SW1", "SW2");
        write_capture(
            &root,
            dev,
            "",
            "20260904-090000",
            BackupKind::Startup,
            &swapped,
        )
        .unwrap();

        let rows = history(&root, dev);
        let seen: Vec<(Option<&str>, Option<&str>, Option<bool>)> = rows
            .iter()
            .map(|r| (r.stamp.as_deref(), r.kind.as_deref(), r.changed))
            .collect();
        assert_eq!(
            seen,
            vec![
                (Some("20260904-090000"), Some("startup-config"), Some(true)),
                (Some("20260903-090000"), Some("running-config"), Some(true)),
                (Some("20260902-090100"), Some("startup-config"), None),
                (Some("20260902-090000"), Some("running-config"), Some(false)),
                (Some("20260901-090000"), Some("running-config"), None),
            ]
        );
        assert!(rows[1].previous.as_deref().unwrap().contains("20260902-090000"), "the running diff is against the previous running capture, not the startup one between them");
        assert_eq!(changed_at_latest(&root, dev), Some(true));
        assert_eq!(changed_at_latest(&root, "nobody"), None);
        std::fs::remove_dir_all(&root).ok();
    }

    /// A FortiGate's tunnel list in a show-command capture: each SA's live
    /// keys are not written, the rest of the list is.
    #[test]
    fn a_show_capture_never_holds_an_ipsec_sa_s_keys() {
        let root = temp_root("sa-keys");
        let list = include_str!("../fixtures/fortigate_site/diagnose_vpn_tunnel_list.txt");
        let section = crate::showcmd::Section {
            command: "diagnose vpn tunnel list".into(),
            output: list.into(),
            rejected: false,
        };
        let text = crate::showcmd::render("FGT", "192.0.2.1", "20260901-090000", &[section]);
        let saved = write_show_capture(
            &root,
            "FGT",
            "192.0.2.1",
            "",
            None,
            "20260901-090000",
            &text,
        )
        .unwrap();
        let written = std::fs::read_to_string(&saved.path).unwrap();
        for key in [
            "0f1e2d3c4b5a69788796a5b4c3d2e1f0",
            "00112233445566778899aabbccddeeff00112233",
            "fedcba98765432100123456789abcdef",
            "ffeeddccbbaa99887766554433221100",
        ] {
            assert!(!written.contains(key), "{key} survived:\n{written}");
        }
        assert!(written.contains("ah=sha1 key=20"), "{written}");
        assert!(written.contains("proxyid=LAB-TUN1"), "{written}");
    }

    /// The badge is about the configuration. A backup files the show output
    /// beside it by default, under the same stamp and sorting after it, and
    /// that file's own heading differs in every run: read from the newest
    /// capture of any kind, every device was "changed" after every backup.
    #[test]
    fn the_changed_badge_is_about_the_configuration_not_the_show_output_beside_it() {
        let root = temp_root("badge");
        let dev = "CORE-SW-01";
        for stamp in ["20260901-090000", "20260902-090000"] {
            write_capture(&root, dev, "", stamp, BackupKind::Running, CONFIG).unwrap();
            let section = crate::showcmd::Section {
                command: "show version".into(),
                output: "Version 1".into(),
                rejected: false,
            };
            let text = crate::showcmd::render(dev, "192.0.2.10", stamp, &[section]);
            write_show_capture(&root, dev, "192.0.2.10", "", None, stamp, &text).unwrap();
        }
        // The show output is the newest file, and did change: its heading has the stamp.
        assert_eq!(
            history(&root, dev)[0].kind.as_deref(),
            Some("show-commands")
        );
        assert_eq!(history(&root, dev)[0].changed, Some(true));
        assert_eq!(changed_at_latest(&root, dev), Some(false));
        // A device with only its startup configuration filed is judged by that.
        let other = "EDGE-RTR-01";
        write_capture(
            &root,
            other,
            "",
            "20260901-090000",
            BackupKind::Startup,
            CONFIG,
        )
        .unwrap();
        write_capture(
            &root,
            other,
            "",
            "20260902-090000",
            BackupKind::Startup,
            &CONFIG.replace("SW1", "SW2"),
        )
        .unwrap();
        assert_eq!(changed_at_latest(&root, other), Some(true));
        std::fs::remove_dir_all(&root).ok();
    }

    /// A Nexus writes the time it was asked as the third line of its
    /// configuration. Compared as configuration, that line made every
    /// backup of every Nexus "changed", so the one that had changed could
    /// not be told from the rest.
    #[test]
    fn the_time_a_configuration_was_read_is_not_a_change_to_it() {
        let root = temp_root("read-time");
        let dev = "EXAMPLE-NX";
        let read_at = |time: &str| {
            format!("!Command: show running-config\n!Running configuration last done at: Sun Oct 25 09:01:12 2026\n!Time: {time}\n\nversion 10.2(5) Bios:version 05.47\nhostname EXAMPLE-NX\ninterface Ethernet1/1\n  description uplink\n")
        };
        let (_, first) = write_capture(
            &root,
            dev,
            "",
            "20261025-101530",
            BackupKind::Running,
            &read_at("Sun Oct 25 10:15:30 2026"),
        )
        .unwrap();
        let (_, second) = write_capture(
            &root,
            dev,
            "",
            "20261026-101612",
            BackupKind::Running,
            &read_at("Mon Oct 26 10:16:12 2026"),
        )
        .unwrap();
        assert!(!first, "there was nothing before the first");
        assert!(second, "the second is the first, read a day later");
        assert_eq!(history(&root, dev)[0].changed, Some(false));
        assert_eq!(changed_at_latest(&root, dev), Some(false));
        // The file is kept as the device printed it.
        let kept = std::fs::read_to_string(&list_captures(&root, dev, "")[0]).unwrap();
        assert!(kept.contains("!Time: Mon Oct 26 10:16:12 2026"), "{kept}");
        // And a change to the configuration is still one.
        let changed = read_at("Tue Oct 27 10:15:30 2026")
            .replace("description uplink", "description downlink");
        let (_, third) = write_capture(
            &root,
            dev,
            "",
            "20261027-101530",
            BackupKind::Running,
            &changed,
        )
        .unwrap();
        assert!(!third);
        assert_eq!(changed_at_latest(&root, dev), Some(true));
        // So is the line that says when the configuration itself was last changed.
        let touched = read_at("Wed Oct 28 10:15:30 2026")
            .replace(
                "last done at: Sun Oct 25 09:01:12",
                "last done at: Wed Oct 28 08:00:00",
            )
            .replace("description uplink", "description downlink");
        write_capture(
            &root,
            dev,
            "",
            "20261028-101530",
            BackupKind::Running,
            &touched,
        )
        .unwrap();
        assert_eq!(changed_at_latest(&root, dev), Some(true));
        std::fs::remove_dir_all(&root).ok();
    }

    /// Devices are backed up side by side, so two of one name can be filed
    /// at the same moment. Each looked for the other's file, neither found
    /// it, and both wrote the one name: the later replaced the earlier.
    #[test]
    fn two_devices_of_one_name_filed_at_the_same_moment_both_keep_their_capture() {
        let root = temp_root("same-name-race");
        let pattern = Some("{stamp}-{kind}-{device}");
        for round in 0..50 {
            let stamp = format!("20260901-{round:06}");
            let barrier = std::sync::Barrier::new(2);
            let filed: Vec<(PathBuf, String)> = std::thread::scope(|s| {
                let writers: Vec<_> = ["192.0.2.1", "192.0.2.2"]
                    .into_iter()
                    .map(|address| {
                        let (root, stamp, barrier) = (&root, &stamp, &barrier);
                        s.spawn(move || {
                            let text = CONFIG.replace("Gi0/1", &format!("Gi0/1 {address}"));
                            barrier.wait();
                            let (path, _) = write_capture_named(
                                root,
                                "Switch",
                                address,
                                "",
                                pattern,
                                stamp,
                                BackupKind::Running,
                                &text,
                            )
                            .unwrap();
                            (path, text)
                        })
                    })
                    .collect();
                writers.into_iter().map(|w| w.join().unwrap()).collect()
            });
            assert_ne!(
                filed[0].0, filed[1].0,
                "round {round}: one file for two devices"
            );
            for (path, text) in &filed {
                assert_eq!(
                    &std::fs::read_to_string(path).unwrap(),
                    text,
                    "round {round}: {path:?} holds the other device's configuration"
                );
            }
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// Two devices that call themselves the same share a folder, and under
    /// a file name with no address in it they shared a file: the second
    /// capture replaced the first, and both were reported saved.
    #[test]
    fn a_second_device_of_the_same_name_does_not_replace_the_firsts_capture() {
        let root = temp_root("same-name");
        let pattern = Some("{stamp}-{kind}-{device}");
        let stamp = "20260901-090000";
        let other = CONFIG.replace("Gi0/1", "Gi0/9");
        let (first, _) = write_capture_named(
            &root,
            "Switch",
            "192.0.2.1",
            "",
            pattern,
            stamp,
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        let (second, _) = write_capture_named(
            &root,
            "Switch",
            "192.0.2.2",
            "",
            pattern,
            stamp,
            BackupKind::Running,
            &other,
        )
        .unwrap();
        assert_ne!(first, second, "each has a file of its own");
        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            CONFIG,
            "the first device's backup is still its own"
        );
        assert_eq!(std::fs::read_to_string(&second).unwrap(), other);
        assert!(
            second
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("192.0.2.2"),
            "{second:?}"
        );
        // The second device again, in the same run, replaces its own and no other.
        let (again, _) = write_capture_named(
            &root,
            "Switch",
            "192.0.2.2",
            "",
            pattern,
            stamp,
            BackupKind::Running,
            &other,
        )
        .unwrap();
        assert_eq!(again, second);
        // The show output beside them is kept apart the same way.
        let a =
            write_show_capture(&root, "Switch", "192.0.2.1", "", pattern, stamp, "one").unwrap();
        let b =
            write_show_capture(&root, "Switch", "192.0.2.2", "", pattern, stamp, "two").unwrap();
        assert_ne!(a.path, b.path);
        assert_eq!(std::fs::read_to_string(&a.path).unwrap(), "one");
        // Each is flagged against its own last capture, under the default name.
        let root2 = temp_root("same-name-history");
        for (stamp, text) in [("20260901-090000", CONFIG), ("20260902-090000", CONFIG)] {
            write_capture_named(
                &root2,
                "Switch",
                "192.0.2.1",
                "",
                None,
                stamp,
                BackupKind::Running,
                text,
            )
            .unwrap();
            write_capture_named(
                &root2,
                "Switch",
                "192.0.2.2",
                "",
                None,
                stamp,
                BackupKind::Running,
                &other,
            )
            .unwrap();
        }
        let rows = history(&root2, "Switch");
        assert_eq!(
            rows.iter().filter(|r| r.changed == Some(false)).count(),
            2,
            "neither changed: {rows:?}"
        );
        assert_eq!(
            rows.iter().filter(|r| r.changed == Some(true)).count(),
            0,
            "{rows:?}"
        );
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&root2).ok();
    }

    /// What a capture was taken with is read from its own record: the kind
    /// in its name, and for show commands the heading over each section.
    #[test]
    fn a_capture_says_what_it_was_taken_with() {
        let running = "20260901-090000-running-config-SW1-192.0.2.1-2026-09-01.txt";
        assert_eq!(
            reread_of(running, CONFIG),
            Ok(Reread::Configuration(BackupKind::Running))
        );
        assert_eq!(
            reread_of(
                "20260901-090000-startup-config-SW1-192.0.2.1-2026-09-01.txt",
                ""
            ),
            Ok(Reread::Configuration(BackupKind::Startup))
        );
        let section = |command: &str, rejected| crate::showcmd::Section {
            command: command.into(),
            output: "an answer".into(),
            rejected,
        };
        let shown = crate::showcmd::render(
            "SW1",
            "192.0.2.1",
            "20260901-090000",
            &[
                section("show version", false),
                section("show bogus", true),
                section("show version", false),
            ],
        );
        let show = "20260901-090000-show-commands-SW1-192.0.2.1-2026-09-01.txt";
        // In the file's order, a refused one included, each asked once.
        assert_eq!(
            reread_of(show, &shown),
            Ok(Reread::Show(vec![
                "show version".into(),
                "show bogus".into()
            ]))
        );
        // A show-commands file that names no command, a session's log, and
        // a file whose name says no kind of capture.
        assert_eq!(
            reread_of(show, "pasted by hand\n"),
            Err(NotAgain::NoCommands)
        );
        assert_eq!(
            reread_of(
                "20260901-090000-session-SW1-192.0.2.1-2026-09-01.txt",
                &shown
            ),
            Err(NotAgain::Session)
        );
        assert_eq!(reread_of("notes.txt", CONFIG), Err(NotAgain::Unnamed));
        assert_eq!(
            serde_json::to_value(NotAgain::NoCommands).unwrap(),
            serde_json::json!("noCommands")
        );
        // As many commands as a device is asked again at once, and one
        // more: the second is not asked again at all, and says so.
        let listing = |count: usize| {
            let sections: Vec<crate::showcmd::Section> = (0..count)
                .map(|i| section(&format!("show vlan id {}", i + 1), false))
                .collect();
            crate::showcmd::render("SW1", "192.0.2.1", "20260901-090000", &sections)
        };
        match reread_of(show, &listing(MAX_REREAD_COMMANDS)) {
            Ok(Reread::Show(commands)) => assert_eq!(commands.len(), MAX_REREAD_COMMANDS),
            other => panic!("the most a device is asked again: {other:?}"),
        }
        assert_eq!(
            reread_of(show, &listing(MAX_REREAD_COMMANDS + 1)),
            Err(NotAgain::TooManyCommands)
        );
        assert_eq!(
            serde_json::to_value(NotAgain::TooManyCommands).unwrap(),
            serde_json::json!("tooManyCommands")
        );
    }

    /// The address is the one in the capture's name, and for show commands
    /// named without one, the one its title line gives.
    #[test]
    fn a_capture_says_which_address_it_was_taken_from() {
        assert_eq!(
            address_of(
                "20260901-090000-running-config-SW1-192.0.2.1-2026-09-01.txt",
                CONFIG
            )
            .as_deref(),
            Some("192.0.2.1")
        );
        let shown = crate::showcmd::render(
            "SW1",
            "sw1.example.test",
            "20260901-090000",
            &[crate::showcmd::Section {
                command: "show clock".into(),
                output: "12:00".into(),
                rejected: false,
            }],
        );
        assert_eq!(
            address_of("SW1_20260901-090000_show-commands.txt", &shown).as_deref(),
            Some("sw1.example.test")
        );
        // A configuration's text is never read for one: a line of it that
        // looks like a title is the device's, not the capture's.
        assert_eq!(
            address_of("SW1_20260901-090000_running-config.txt", &shown),
            None
        );
        assert_eq!(address_of("notes.txt", CONFIG), None);
    }

    /// The history carries both for each row, so the page can say which
    /// captures can be asked of the device again without opening them.
    #[test]
    fn a_devices_history_says_which_captures_can_be_asked_again() {
        let root = temp_root("history-again");
        let dev = "SW1";
        write_capture_named(
            &root,
            dev,
            "192.0.2.1",
            "",
            None,
            "20260901-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        let shown = crate::showcmd::render(
            dev,
            "192.0.2.1",
            "20260901-090100",
            &[crate::showcmd::Section {
                command: "show clock".into(),
                output: "12:00".into(),
                rejected: false,
            }],
        );
        write_show_capture(
            &root,
            dev,
            "192.0.2.1",
            "",
            Some("{device}_{stamp}_{kind}"),
            "20260901-090100",
            &shown,
        )
        .unwrap();
        let dir = crate::backup::device_dir(&root, dev, "192.0.2.1").unwrap();
        std::fs::write(
            dir.join("20260901-090200-session-SW1-192.0.2.1-2026-09-01.txt"),
            "SW1#show clock\n",
        )
        .unwrap();
        std::fs::write(dir.join("notes.txt"), "by hand\n").unwrap();

        let rows = history(&root, dev);
        let of = |part: &str| {
            rows.iter()
                .find(|r| r.file.contains(part))
                .unwrap_or_else(|| panic!("no {part} among {rows:?}"))
        };
        assert_eq!(
            (
                of("running-config").not_again,
                of("running-config").address.as_deref()
            ),
            (None, Some("192.0.2.1"))
        );
        // Named without its address, and still knows it from its title.
        assert_eq!(
            (
                of("show-commands").not_again,
                of("show-commands").address.as_deref()
            ),
            (None, Some("192.0.2.1"))
        );
        assert_eq!(of("session").not_again, Some(NotAgain::Session));
        assert_eq!(
            (of("notes").not_again, of("notes").address.as_deref()),
            (Some(NotAgain::Unnamed), None)
        );

        // A capture that lists more commands than a device is asked again
        // at once says so on its row, as a backup's own list can be longer.
        let sections: Vec<crate::showcmd::Section> = (0..=MAX_REREAD_COMMANDS)
            .map(|i| crate::showcmd::Section {
                command: format!("show vlan id {}", i + 1),
                output: "an answer".into(),
                rejected: false,
            })
            .collect();
        write_show_capture(
            &root,
            dev,
            "192.0.2.1",
            "",
            None,
            "20260901-090300",
            &crate::showcmd::render(dev, "192.0.2.1", "20260901-090300", &sections),
        )
        .unwrap();
        let rows = history(&root, dev);
        let long = rows
            .iter()
            .find(|r| r.file.contains("20260901-090300"))
            .expect("the long capture is listed");
        assert_eq!(long.not_again, Some(NotAgain::TooManyCommands));
        std::fs::remove_dir_all(&root).ok();
    }

    /// The newest of a kind is found by the rule the previous is: a name
    /// that carries no address is the same device's, so a folder that
    /// holds names of both shapes (the file name pattern was changed
    /// between backups) has one newest for all of them; and another
    /// device's capture in the same folder is never it.
    #[test]
    fn a_devices_history_names_the_newest_of_a_kind_by_the_rule_it_names_the_previous() {
        let root = temp_root("history-newest");
        let dev = "SW1";
        let file = |row: &CaptureHistory| row.file.clone();
        for stamp in ["20260901-090000", "20260902-090000"] {
            write_capture(&root, dev, "192.0.2.1", stamp, BackupKind::Running, CONFIG).unwrap();
        }
        write_capture(
            &root,
            dev,
            "192.0.2.1",
            "20260902-090100",
            BackupKind::Startup,
            CONFIG,
        )
        .unwrap();
        // The pattern changed: this name carries no address.
        write_capture_named(
            &root,
            dev,
            "192.0.2.1",
            "",
            Some("{device}_{stamp}_{kind}"),
            "20260903-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();

        let rows = history(&root, dev);
        let running: Vec<&CaptureHistory> = rows
            .iter()
            .filter(|r| r.kind.as_deref() == Some("running-config"))
            .collect();
        assert_eq!(running.len(), 3, "{rows:?}");
        let (b3, b2, b1) = (running[0], running[1], running[2]);
        assert_eq!(
            (b3.address.as_deref(), b2.address.as_deref()),
            (None, Some("192.0.2.1"))
        );
        // The newest for both older ones is the one named without an
        // address, which is also the one whose previous is the middle one.
        assert_eq!(b1.newest, Some(file(b3)));
        assert_eq!(b2.newest, Some(file(b3)));
        assert_eq!(b3.newest, None, "the newest is not compared with itself");
        assert_eq!(b3.previous, Some(file(b2)));
        assert_eq!(b2.previous, Some(file(b1)));
        // The only one of its kind has no newest but itself.
        let startup = rows
            .iter()
            .find(|r| r.kind.as_deref() == Some("startup-config"))
            .unwrap();
        assert_eq!(startup.newest, None);

        // The other way round: the pattern cleared again, so the newest
        // carries the address and the one before it does not.
        write_capture(
            &root,
            dev,
            "192.0.2.1",
            "20260904-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        let rows = history(&root, dev);
        let running: Vec<&CaptureHistory> = rows
            .iter()
            .filter(|r| r.kind.as_deref() == Some("running-config"))
            .collect();
        assert_eq!(running.len(), 4);
        for older in &running[1..] {
            assert_eq!(older.newest, Some(file(running[0])), "{older:?}");
        }
        assert_eq!(running[0].newest, None);
        std::fs::remove_dir_all(&root).ok();

        // Two devices of one name share a folder: each one's newest is its
        // own, never the other's, though the other's is newer.
        let root = temp_root("history-newest-two");
        for (address, stamp) in [
            ("192.0.2.1", "20260901-090000"),
            ("192.0.2.2", "20260901-100000"),
            ("192.0.2.1", "20260902-090000"),
            ("192.0.2.2", "20260902-100000"),
        ] {
            write_capture(&root, "Switch", address, stamp, BackupKind::Running, CONFIG).unwrap();
        }
        let rows = history(&root, "Switch");
        assert_eq!(rows.len(), 4, "{rows:?}");
        let of = |stamp: &str| {
            rows.iter()
                .find(|r| r.stamp.as_deref() == Some(stamp))
                .unwrap()
        };
        assert_eq!(
            of("20260901-090000").newest,
            Some(file(of("20260902-090000")))
        );
        assert_eq!(
            of("20260901-100000").newest,
            Some(file(of("20260902-100000")))
        );
        assert_eq!(of("20260902-090000").newest, None);
        assert_eq!(of("20260902-100000").newest, None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_capture_lands_in_a_folder_named_after_the_device() {
        let root = temp_root("basic");
        let (path, unchanged) = write_capture(
            &root,
            "CORE-SW-01",
            "10.1.1.1",
            "20260828-101530",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();

        // The folder names the device and now so does the file, for
        // when a capture is copied out of the folder.
        assert!(
            path.ends_with(
                "CORE-SW-01/20260828-101530-running-config-CORE-SW-01-10.1.1.1-2026-08-28.txt"
            ),
            "got {path:?}",
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), CONFIG);
        assert!(!unchanged, "there was nothing to compare against");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_error_message_is_never_filed_as_a_backup() {
        // The failure this whole module is shaped around: a file that looks
        // like a backup, under the right name, containing an error.
        let root = temp_root("rejects");
        let err = write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-101530",
            BackupKind::Running,
            "% Invalid input detected at '^' marker.",
        )
        .unwrap_err();
        assert!(err.contains("rejected"), "got: {err}");

        // And it left no folder behind suggesting the device was ever backed up.
        assert!(
            !root.join("SW1").exists(),
            "an empty device folder was created"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_empty_capture_is_refused() {
        let root = temp_root("empty");
        assert!(write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-101530",
            BackupKind::Running,
            ""
        )
        .is_err());
        assert!(write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-101530",
            BackupKind::Running,
            "   \n "
        )
        .is_err());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_second_identical_capture_is_flagged_as_unchanged_but_still_written() {
        // Still written, because a backup that silently skips is one you
        // cannot prove you took.
        let root = temp_root("unchanged");
        write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-100000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        let (path, unchanged) = write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-110000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();

        assert!(unchanged, "an identical capture should be recognised");
        assert!(path.exists(), "it should still have been written");
        assert_eq!(list_captures(&root, "SW1", "10.1.1.1").len(), 2);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_changed_capture_is_not_flagged_as_unchanged() {
        let root = temp_root("changed");
        write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-100000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        let changed = CONFIG.replace("hostname SW1", "hostname SW1-RENAMED");
        let (_, unchanged) = write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-110000",
            BackupKind::Running,
            &changed,
        )
        .unwrap();
        assert!(!unchanged);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn captures_are_listed_newest_first() {
        let root = temp_root("listing");
        for stamp in ["20260826-090000", "20260828-090000", "20260827-090000"] {
            write_capture(&root, "SW1", "10.1.1.1", stamp, BackupKind::Running, CONFIG).unwrap();
        }
        let listed = list_captures(&root, "SW1", "10.1.1.1");
        let names: Vec<String> = listed
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            names,
            vec![
                // Newest first still, which is what this test is
                // about — `stamp_in` finds the stamp wherever the pattern put
                // it, so a longer name does not change the ordering.
                "20260828-090000-running-config-SW1-10.1.1.1-2026-08-28.txt",
                "20260827-090000-running-config-SW1-10.1.1.1-2026-08-27.txt",
                "20260826-090000-running-config-SW1-10.1.1.1-2026-08-26.txt",
            ]
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn running_and_startup_are_kept_apart() {
        let root = temp_root("kinds");
        write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-090000",
            BackupKind::Startup,
            CONFIG,
        )
        .unwrap();

        let running = latest_capture(&root, "SW1", "10.1.1.1", BackupKind::Running).unwrap();
        let startup = latest_capture(&root, "SW1", "10.1.1.1", BackupKind::Startup).unwrap();
        assert!(running.to_string_lossy().contains("running-config"));
        assert!(startup.to_string_lossy().contains("startup-config"));
        assert_ne!(running, startup);
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_backup_is_readable_by_its_owner_only() {
        // Configurations carry SNMP communities and hashed passwords.
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("perms");
        let (path, _) = write_capture(
            &root,
            "SW1",
            "10.1.1.1",
            "20260828-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "got {mode:o}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_hostile_device_name_cannot_write_outside_the_backup_folder() {
        // Device names come off the network. The path rules are tested in
        // backup.rs; this proves the writer actually uses them.
        let root = temp_root("hostile");
        let (path, _) = write_capture(
            &root,
            "../../../etc/cron.d/x",
            "10.1.1.1",
            "20260828-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        assert!(
            crate::backup::is_inside(&root, &path),
            "escaped to {path:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn no_backup_folder_chosen_is_reported_clearly() {
        let err = write_capture(
            Path::new(""),
            "SW1",
            "10.1.1.1",
            "20260828-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap_err();
        assert!(err.contains("folder"), "got: {err}");
    }

    /// A table of every pair of lines of two whole captures was asked for:
    /// 28 GB for these two, and the application went down with it.
    #[test]
    fn two_large_captures_are_compared_without_a_table_of_every_pair() {
        let before: String = (0..60_000).map(|i| format!("line {i}\n")).collect();
        let after = before.replace("line 31000\n", "line changed\n");
        let (lines, exact) = diff_judged(&before, &after);
        assert!(exact);
        assert_eq!(count_changes(&lines), (1, 1));
        assert_eq!(lines.len(), 60_001);
    }

    /// Changes far apart leave a long middle: it is lined up on the lines
    /// each side has once, and the result is still the least that changed.
    #[test]
    fn changes_far_apart_in_long_captures_are_still_found_exactly() {
        let before: String = (0..9000)
            .map(|i| format!("interface Vlan{i}\n shutdown\n"))
            .collect();
        let after = before
            .replace(
                "interface Vlan5\n shutdown\n",
                "interface Vlan5\n no shutdown\n",
            )
            .replace(
                "interface Vlan8990\n",
                "interface Vlan8990\n description uplink\n",
            )
            .replace(
                "interface Vlan4000\n shutdown\ninterface Vlan4001\n",
                "interface Vlan4001\n",
            );
        let (lines, exact) = diff_judged(&before, &after);
        assert!(exact);
        let changed: Vec<&DiffLine> = lines
            .iter()
            .filter(|l| !matches!(l, DiffLine::Same(_)))
            .collect();
        assert_eq!(count_changes(&lines), (2, 3), "{changed:?}");
        // Put back together, the lines are the two texts.
        let rebuilt = |keep: fn(&DiffLine) -> Option<&String>| {
            lines
                .iter()
                .filter_map(keep)
                .map(|l| format!("{l}\n"))
                .collect::<String>()
        };
        assert_eq!(
            rebuilt(|l| match l {
                DiffLine::Same(t) | DiffLine::Removed(t) => Some(t),
                DiffLine::Added(_) => None,
            }),
            before
        );
        assert_eq!(
            rebuilt(|l| match l {
                DiffLine::Same(t) | DiffLine::Added(t) => Some(t),
                DiffLine::Removed(_) => None,
            }),
            after
        );
    }

    /// Two long texts with no line in common once cannot be lined up, and
    /// say so: all of one taken out, all of the other put in.
    #[test]
    fn long_texts_with_nothing_to_line_up_by_are_given_whole_and_marked() {
        let before = "a\nb\n".repeat(2000);
        let after = "c\nd\nc\n".repeat(1500);
        let (lines, exact) = diff_judged(&before, &after);
        assert!(!exact);
        assert_eq!(count_changes(&lines), (4500, 4000));
    }

    #[test]
    fn a_diff_finds_a_changed_line() {
        let before = "hostname SW1\ninterface Gi0/1\n description uplink\n!";
        let after = "hostname SW1\ninterface Gi0/1\n description downlink\n!";
        let d = diff(before, after);
        assert_eq!(count_changes(&d), (1, 1));
        assert!(d.contains(&DiffLine::Removed(" description uplink".into())));
        assert!(d.contains(&DiffLine::Added(" description downlink".into())));
        // And it kept the unchanged lines as context.
        assert!(d.contains(&DiffLine::Same("hostname SW1".into())));
    }

    #[test]
    fn identical_configurations_show_no_changes() {
        let d = diff(CONFIG, CONFIG);
        assert_eq!(count_changes(&d), (0, 0));
        assert!(d.iter().all(|l| matches!(l, DiffLine::Same(_))));
    }

    #[test]
    fn a_diff_reports_pure_additions_and_pure_removals() {
        let before = "line a\nline b";
        let after = "line a\nline b\nline c\nline d";
        assert_eq!(count_changes(&diff(before, after)), (2, 0));
        assert_eq!(count_changes(&diff(after, before)), (0, 2));
    }

    #[test]
    fn a_diff_does_not_mangle_a_block_inserted_in_the_middle() {
        // The case a naive line-by-line comparison gets wrong: everything
        // after an insertion shifts by one and reads as changed.
        let before = "a\nb\nc";
        let after = "a\nNEW\nb\nc";
        let d = diff(before, after);
        assert_eq!(count_changes(&d), (1, 0), "got {d:?}");
        assert!(d.contains(&DiffLine::Added("NEW".into())));
    }

    /// A pattern that starts with the site must not sort by site, and the
    /// unchanged check must still find the previous capture of the same kind.
    #[test]
    fn captures_named_by_a_pattern_list_newest_first_and_still_spot_an_unchanged_one() {
        let root = temp_root("pattern");
        let pat = Some("{site}_{device}_{stamp}_{kind}");
        // Older capture under a site that sorts last by name.
        write_capture_named(
            &root,
            "SW1",
            "192.0.2.1",
            "ZZ",
            pat,
            "20260828-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        write_capture_named(
            &root,
            "SW1",
            "192.0.2.1",
            "ZZ",
            pat,
            "20260829-090000",
            BackupKind::Startup,
            CONFIG,
        )
        .unwrap();
        let (newest, unchanged) = write_capture_named(
            &root,
            "SW1",
            "192.0.2.1",
            "AA",
            pat,
            "20260830-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        assert!(
            unchanged,
            "the previous running-config was found under the other name"
        );
        assert_eq!(
            newest.file_name().unwrap().to_string_lossy(),
            "AA_SW1_20260830-090000_running-config.txt"
        );

        let listed: Vec<String> = list_captures(&root, "SW1", "192.0.2.1")
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            listed,
            [
                "AA_SW1_20260830-090000_running-config.txt",
                "ZZ_SW1_20260829-090000_startup-config.txt",
                "ZZ_SW1_20260828-090000_running-config.txt",
            ]
        );
        assert!(
            latest_capture(&root, "SW1", "192.0.2.1", BackupKind::Startup)
                .unwrap()
                .to_string_lossy()
                .contains("20260829")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_bad_pattern_writes_nothing() {
        let root = temp_root("badpattern");
        let err = write_capture_named(
            &root,
            "SW1",
            "",
            "",
            Some("{device}"),
            "20260828-090000",
            BackupKind::Running,
            CONFIG,
        )
        .unwrap_err();
        assert!(err.contains("{stamp}"), "{err}");
        assert!(list_captures(&root, "SW1", "").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
