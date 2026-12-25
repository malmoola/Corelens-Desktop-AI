//! Projects shared through a folder every engineer's machine can see — a
//! SharePoint library synced by OneDrive, a mapped drive, a Git checkout.
//!
//! Each kept project is its folder export, `project.corelens` with a
//! readable `project.yaml` beside it, written there after every local save
//! and read back before every open; the local database stays each machine's
//! working copy, because a database on a share has no safe locking. A
//! `project.lock` beside the files names who has the project open. It
//! informs rather than forbids: a second engineer is told who is in, leaves
//! a file of their own beside it so that the first is told too, and a lock
//! nobody has refreshed for a few minutes is treated as left behind by a
//! session that is gone.
//!
//! What keeps two engineers' work apart is not the lock but the stamp: a
//! save replaces the shared copy this machine last read or wrote and no
//! other. Over any other it is refused, with whose it is, and the page asks
//! which to use. A copy that was replaced by such a choice is named in the
//! copy that replaced it, so the machine it came from asks as well.
//!
//! The page never names the folder a save goes to. It is read here from the
//! project's own stored setting, so a message from the page can write into
//! the one folder somebody chose for that project, and nowhere else.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use crate::commands::AppState;
use crate::db;

pub const PROJECT_FILE: &str = "project.corelens";
pub const YAML_FILE: &str = "project.yaml";
pub const LOCK_FILE: &str = "project.lock";
/// What the files of engineers who have the project open beside the lock's
/// holder start with; one each, so no two machines write the same file.
const ALSO_OPEN: &str = "project.open-";
/// The shared copy's own word on who saved it, and on the stamps of the
/// copies that were set aside for it, beside its `meta`.
const SAVED_BY_KEY: &str = "savedBy";
const SET_ASIDE_KEY: &str = "setAside";
/// As many of those as are worth remembering.
const SET_ASIDE_MOST: usize = 50;
/// A lock of one's own is written again only once it is this old. It is
/// looked at more often than that, to see who else has come.
const LOCK_REFRESH_MS: i64 = 45 * 1000;
/// A file left by a session that ended this long ago is removed.
const ALSO_OPEN_GONE_MS: i64 = 24 * 60 * 60 * 1000;
/// The same for what an unfinished write left: this computer's own, and
/// anybody's.
const OWN_PART_GONE: std::time::Duration = std::time::Duration::from_secs(10 * 60);
const PART_GONE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
/// A lock not refreshed for this long belongs to a session that is gone.
pub const LOCK_STALE_MS: i64 = 3 * 60 * 1000;
/// The setting naming the company folder; this computer's.
pub const SHARED_ROOT_KEY: &str = "sharedProjectsFolder";
/// The setting naming where one project is kept; the project's.
pub const PROJECT_FOLDER_KEY: &str = "projectFolder";
/// The stamp of the shared copy this machine last read or wrote, kept
/// with the project. Written here only, never by the page.
pub const PROJECT_SEEN_KEY: &str = "projectFolderSeenAt";
const MAX_FILE: u64 = 64 * 1024 * 1024;

// The shared folder may be on a file server that has stopped answering,
// and a read of it then waits for as long as the system lets it. Whatever
// is held meanwhile is held from everybody else, so the folder is touched
// with nothing held. In a test, this is run each time the folder is about
// to be read or written, on the thread that does it, so the test can look
// at what is held at that moment.
#[cfg(test)]
thread_local! {
    static AT_THE_FOLDER: std::cell::RefCell<Option<Box<dyn Fn()>>> =
        const { std::cell::RefCell::new(None) };
}

/// The folder is about to be read or written. Nothing outside a test.
#[inline]
fn at_the_folder() {
    #[cfg(test)]
    AT_THE_FOLDER.with(|looking| {
        if let Some(look) = looking.borrow().as_ref() {
            look();
        }
    });
}

/// Who this is, for the lock file: the operating system's user and
/// the machine's name. Not a secret, and not an identity anyone logs in
/// with — a label for the colleague reading the lock.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    pub engineer: String,
    pub machine: String,
    /// What tells this computer from another of the same name with the same
    /// account on it: see [`known_as`].
    pub computer: Option<String>,
}

/// The setting that holds this computer's random id for the lock files.
const COMPUTER_ID_KEY: &str = "sharedComputerId";
static COMPUTER_ID: OnceLock<String> = OnceLock::new();

/// The id this computer's lock files carry, made up once and kept with the
/// settings. Two computers may have one name and one account name between
/// them (a company's Macs that all have the account "admin"), and one of
/// them must not take the other's lock for its own.
fn computer_id(conn: &rusqlite::Connection) -> Result<String, String> {
    if let Some(id) = db::all_settings(conn)
        .map_err(db_err)?
        .remove(COMPUTER_ID_KEY)
        .filter(|id| !id.trim().is_empty())
    {
        return Ok(id);
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    db::set_setting(conn, COMPUTER_ID_KEY, Some(&id)).map_err(db_err)?;
    Ok(id)
}

/// Read once, at start. Where it cannot be kept the locks go by the names
/// alone: an id made up anew at each start would make a stranger of this
/// computer's own lock.
pub fn known_as(conn: &rusqlite::Connection) {
    match computer_id(conn) {
        Ok(id) => {
            let _ = COMPUTER_ID.set(id);
        }
        Err(why) => crate::applog::warn(
            "shared",
            &format!("this computer's id for the shared folder could not be kept: {why}"),
        ),
    }
}

/// The computer's name out of what the system's sources say, in turn. A Mac
/// adds `.local` to its own, and is `localhost` while it has none.
fn machine_named(said: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    said.into_iter()
        .flatten()
        .map(|name| name.trim().trim_end_matches(".local").to_string())
        .find(|name| !name.is_empty() && !name.eq_ignore_ascii_case("localhost"))
}

impl Identity {
    pub fn here() -> Self {
        let engineer = ["USER", "USERNAME", "LOGNAME"]
            .iter()
            .find_map(|k| std::env::var(k).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "someone".into());
        // Once: a network can rename a Mac while a project is open, and its
        // own lock would then be somebody else's.
        static MACHINE: OnceLock<String> = OnceLock::new();
        let machine = MACHINE
            .get_or_init(|| {
                machine_named([
                    std::env::var("COMPUTERNAME").ok(),
                    std::env::var("HOSTNAME").ok(),
                    crate::ai::machine_name(),
                    std::fs::read_to_string("/etc/hostname").ok(),
                ])
                .unwrap_or_else(|| "another computer".into())
            })
            .clone();
        Self {
            engineer,
            machine,
            computer: COMPUTER_ID.get().cloned(),
        }
    }
}

/// `project.lock` as it is written.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Lock {
    pub engineer: String,
    pub machine: String,
    /// [`Identity::computer`]; none in a lock from before it was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
    pub since_ms: i64,
    pub seen_ms: i64,
}

/// Somebody, on some machine.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub engineer: String,
    pub machine: String,
}

/// Somebody who has the project open beside the lock's holder.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AlsoOpen {
    pub engineer: String,
    pub machine: String,
    pub since_ms: i64,
}

/// A lock as the page sees it: whose it is, and whether it still counts.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LockView {
    pub engineer: String,
    pub machine: String,
    pub since_ms: i64,
    pub seen_ms: i64,
    pub mine: bool,
    pub stale: bool,
    /// Who else has it open, this machine left out.
    pub others: Vec<AlsoOpen>,
}

/// Whether two are one computer and one account: the names are the same,
/// and so are the computers' ids where both have one.
fn same_seat(a: (&str, &str, Option<&str>), b: (&str, &str, Option<&str>)) -> bool {
    a.0 == b.0 && a.1 == b.1 && a.2.zip(b.2).is_none_or(|(a, b)| a == b)
}

impl Identity {
    fn seat(&self) -> (&str, &str, Option<&str>) {
        (&self.engineer, &self.machine, self.computer.as_deref())
    }
}

impl Lock {
    fn seat(&self) -> (&str, &str, Option<&str>) {
        (&self.engineer, &self.machine, self.computer.as_deref())
    }

    fn view(&self, me: &Identity, now_ms: i64) -> LockView {
        LockView {
            engineer: self.engineer.clone(),
            machine: self.machine.clone(),
            since_ms: self.since_ms,
            seen_ms: self.seen_ms,
            mine: same_seat(self.seat(), me.seat()),
            stale: now_ms - self.seen_ms > LOCK_STALE_MS,
            others: Vec::new(),
        }
    }
}

/// One project found in the shared folder.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SharedEntry {
    pub folder: String,
    pub id: String,
    pub name: String,
    pub customer: String,
    pub site: String,
    pub ticket: String,
    pub engineer: String,
    pub updated_at: i64,
    pub lock: Option<LockView>,
    /// What the copy says of the workspace it was kept from; none for a
    /// copy written before workspaces.
    pub workspace: Option<crate::workspace_transfer::WorkspaceStamp>,
}

/// The shared copy of one kept project, as it stands.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeptStatus {
    pub folder: String,
    pub exists: bool,
    pub updated_at: Option<i64>,
    /// Why there is no copy to speak of: the folder is not there, or what
    /// is in it cannot be read. None where the folder simply holds none.
    pub problem: Option<String>,
    /// The project's name in that copy, and who saved it, where it says.
    pub name: Option<String>,
    pub saved_by: Option<Person>,
    /// The stamps of the copies that were set aside for this one: work that
    /// is not in it.
    pub set_aside: Vec<i64>,
    /// The stamp of the shared copy this machine last read or wrote, when
    /// it has: which copy opens is judged against this, not the clock.
    pub seen_at: Option<i64>,
    pub lock: Option<LockView>,
}

/// What a write did.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub folder: String,
    /// The `updatedAt` of the shared copy that is there, when it is not the
    /// one this machine last saw. Nothing was written then.
    pub refused: Option<i64>,
    /// Who saved that copy, where it says.
    pub refused_by: Option<Person>,
    /// The file a copy that could not be read as a project was kept in
    /// before this one was written.
    pub unreadable_kept: Option<String>,
    pub lock: Option<LockView>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_lock(dir: &Path) -> Option<Lock> {
    let text = std::fs::read_to_string(dir.join(LOCK_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_lock(dir: &Path, lock: &Lock) -> Result<(), String> {
    let body = serde_json::to_string_pretty(lock).map_err(|e| e.to_string())?;
    write_whole(dir, LOCK_FILE, &body)
}

/// Written beside its place, for `put` to rename into it, so a sync client
/// or a crash never sees half a file. Under a name of this machine's and
/// this process's own: two machines saving together wrote into one file.
fn write_part(dir: &Path, file: &str, body: &str) -> Result<PathBuf, String> {
    let part = dir.join(format!(
        ".{file}.{}-{}.part",
        file_safe(&Identity::here().machine),
        std::process::id()
    ));
    std::fs::write(&part, body).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("Could not write {}: {e}", dir.join(file).display())
    })?;
    Ok(part)
}

/// Puts what `write_part` wrote in its place.
fn put(dir: &Path, file: &str, part: &Path) -> Result<(), String> {
    let target = dir.join(file);
    std::fs::rename(part, &target).map_err(|e| {
        let _ = std::fs::remove_file(part);
        format!("Could not write {}: {e}", target.display())
    })
}

fn write_whole(dir: &Path, file: &str, body: &str) -> Result<(), String> {
    let part = write_part(dir, file, body)?;
    put(dir, file, &part)
}

/// A name as part of a file's.
fn file_safe(name: &str) -> String {
    name.chars()
        .take(60)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// The file that says this engineer has the project open too.
fn also_open_file(me: &Identity) -> String {
    let id: String = me
        .computer
        .iter()
        .flat_map(|id| id.chars())
        .take(8)
        .collect();
    format!(
        "{ALSO_OPEN}{}-{}{}{}.lock",
        file_safe(&me.engineer),
        file_safe(&me.machine),
        if id.is_empty() { "" } else { "-" },
        file_safe(&id)
    )
}

/// Whether a file is one [`write_part`] left behind: the application ended,
/// or was cut off, in the middle of a write. Each process names its own, so
/// no later write goes over it, and a folder a sync client watches would
/// carry it to everybody for good. This computer's own goes after a few
/// minutes, a time no write takes, since a second copy of the application
/// may be at work here; anybody else's after a day.
fn part_left_behind(name: &str, age: Option<std::time::Duration>) -> bool {
    let Some(of) = name
        .strip_prefix(".project.")
        .and_then(|n| n.strip_suffix(".part"))
    else {
        return false;
    };
    let by_this_computer = of.rsplit_once('-').is_some_and(|(who, _)| {
        who.ends_with(&format!(".{}", file_safe(&Identity::here().machine)))
    });
    let after = if by_this_computer {
        OWN_PART_GONE
    } else {
        PART_GONE
    };
    age.is_some_and(|age| age > after)
}

/// Removes them.
fn clear_parts(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".part") {
            continue;
        }
        let age = entry
            .metadata()
            .ok()
            .and_then(|about| about.modified().ok())
            .and_then(|at| at.elapsed().ok());
        if part_left_behind(&name, age) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Everybody who has the project open beside the lock's holder, as their
/// files say, without the holder and without this machine.
fn also_open(dir: &Path, me: &Identity, holder: &Lock, now_ms: i64) -> Vec<AlsoOpen> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<AlsoOpen> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(ALSO_OPEN) || !name.ends_with(".lock") {
            continue;
        }
        let Some(lock) = std::fs::read_to_string(entry.path())
            .ok()
            .and_then(|t| serde_json::from_str::<Lock>(&t).ok())
        else {
            continue;
        };
        if now_ms - lock.seen_ms > ALSO_OPEN_GONE_MS {
            let _ = std::fs::remove_file(entry.path());
        }
        let view = lock.view(me, now_ms);
        let the_holder = same_seat(lock.seat(), holder.seat());
        if view.mine || view.stale || the_holder {
            continue;
        }
        out.push(AlsoOpen {
            engineer: lock.engineer,
            machine: lock.machine,
            since_ms: lock.since_ms,
        });
    }
    out.sort_by(|a, b| {
        (a.since_ms, &a.engineer, &a.machine).cmp(&(b.since_ms, &b.engineer, &b.machine))
    });
    out
}

/// Takes the lock when it is free, stale, or already this machine's, and
/// refreshes it; otherwise leaves the holder's in place, says whose it is,
/// and leaves a file of this machine's own beside it, so that the holder is
/// told as well. Either way with everybody else who has the project open.
pub fn take_lock(dir: &Path, me: &Identity, now_ms: i64) -> Result<LockView, String> {
    at_the_folder();
    clear_parts(dir);
    // Written again only when it has aged: the folder may be one a sync
    // client watches, and it is looked at more often than it is refreshed.
    let fresh = |lock: &Lock| (0..LOCK_REFRESH_MS).contains(&(now_ms - lock.seen_ms));
    let refreshed = |had: Option<Lock>| Lock {
        engineer: me.engineer.clone(),
        machine: me.machine.clone(),
        computer: me.computer.clone(),
        since_ms: had.map_or(now_ms, |had| had.since_ms),
        seen_ms: now_ms,
    };
    let mine = |lock: &Lock| lock.view(me, now_ms).mine;
    let own_file = also_open_file(me);
    let theirs = read_lock(dir);
    if let Some(theirs) = &theirs {
        if !mine(theirs) && !theirs.view(me, now_ms).stale {
            let own = std::fs::read_to_string(dir.join(&own_file))
                .ok()
                .and_then(|t| serde_json::from_str::<Lock>(&t).ok())
                .filter(|own| mine(own));
            if !own.as_ref().is_some_and(fresh) {
                // One left by a session long gone is a new start.
                let own = own.filter(|own| !own.view(me, now_ms).stale);
                if let Ok(body) = serde_json::to_string_pretty(&refreshed(own)) {
                    // A folder that cannot be written still says who holds it.
                    let _ = write_whole(dir, &own_file, &body);
                }
            }
            return Ok(LockView {
                others: also_open(dir, me, theirs, now_ms),
                ..theirs.view(me, now_ms)
            });
        }
    }
    let had = theirs.filter(|lock| mine(lock));
    let lock = match had {
        Some(lock) if fresh(&lock) => lock,
        had => {
            let lock = refreshed(had);
            write_lock(dir, &lock)?;
            lock
        }
    };
    // The holder's own file, from when somebody else held it.
    let _ = std::fs::remove_file(dir.join(&own_file));
    Ok(LockView {
        others: also_open(dir, me, &lock, now_ms),
        ..lock.view(me, now_ms)
    })
}

/// Removes the lock when it is this machine's, and the file that says it
/// has the project open; somebody else's are left.
pub fn release_lock(dir: &Path, me: &Identity) -> Result<(), String> {
    at_the_folder();
    let _ = std::fs::remove_file(dir.join(also_open_file(me)));
    if let Some(lock) = read_lock(dir) {
        if lock.view(me, 0).mine {
            std::fs::remove_file(dir.join(LOCK_FILE))
                .map_err(|e| format!("Could not remove the lock: {e}"))?;
        }
    }
    Ok(())
}

fn meta_field(value: &serde_json::Value, key: &str) -> String {
    value
        .get("meta")
        .and_then(|m| m.get(key))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn meta_updated_at(value: &serde_json::Value) -> i64 {
    value
        .get("meta")
        .and_then(|m| m.get("updatedAt").or_else(|| m.get("updated_at")))
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
}

fn read_capped(path: &Path) -> Result<String, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?
        .len();
    if size > MAX_FILE {
        return Err(format!(
            "{} is {} MB, which is larger than any Corelens project.",
            path.display(),
            size / (1024 * 1024)
        ));
    }
    std::fs::read_to_string(path).map_err(|e| format!("Could not read {}: {e}", path.display()))
}

/// Every `*/project.corelens` directly under the shared folder, by name.
/// A folder that holds no project, or one that does not parse, is passed
/// over rather than failing the list — a company folder holds other things.
pub fn list_shared(root: &Path, me: &Identity, now_ms: i64) -> Result<Vec<SharedEntry>, String> {
    at_the_folder();
    if !root.is_absolute() || !root.is_dir() {
        return Err(format!("{} is not a folder that exists.", root.display()));
    }
    let mut out = Vec::new();
    let entries =
        std::fs::read_dir(root).map_err(|e| format!("Could not read {}: {e}", root.display()))?;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let file = dir.join(PROJECT_FILE);
        if !file.is_file() {
            continue;
        }
        let Ok(text) = read_capped(&file) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let id = meta_field(&value, "id");
        if id.is_empty() {
            continue;
        }
        out.push(SharedEntry {
            folder: dir.display().to_string(),
            id,
            name: meta_field(&value, "name"),
            customer: meta_field(&value, "customer"),
            site: meta_field(&value, "site"),
            ticket: meta_field(&value, "ticket"),
            engineer: meta_field(&value, "engineer"),
            updated_at: meta_updated_at(&value),
            lock: read_lock(&dir).map(|l| l.view(me, now_ms)),
            workspace: crate::workspace_transfer::read_stamp(&value),
        });
    }
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    Ok(out)
}

/// What a folder's `project.corelens` is.
enum Copy {
    /// The folder is there and holds none.
    None,
    /// The folder is not there: moved, or on a share that is away.
    NoFolder,
    /// A file that is a project.
    Project(serde_json::Value),
    /// A file that was read and is not one: cut short, or something else.
    NotOne,
    /// A file that could not be read just now.
    Unread(String),
}

fn copy_in(dir: &Path) -> Copy {
    if !dir.is_dir() {
        return Copy::NoFolder;
    }
    let file = dir.join(PROJECT_FILE);
    match file.try_exists() {
        Ok(false) => return Copy::None,
        Ok(true) => {}
        Err(e) => return Copy::Unread(format!("Could not read {}: {e}", file.display())),
    }
    match read_capped(&file) {
        Err(e) => Copy::Unread(e),
        Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) if value.get("meta").is_some_and(|m| m.is_object()) => Copy::Project(value),
            _ => Copy::NotOne,
        },
    }
}

fn no_folder(dir: &Path) -> String {
    format!(
        "{} is not there: the shared folder has moved, or is not connected",
        dir.display()
    )
}

/// Who a shared copy says saved it; none for a copy from before it was said.
fn saved_by(value: &serde_json::Value) -> Option<Person> {
    serde_json::from_value(value.get(SAVED_BY_KEY)?.clone()).ok()
}

/// The stamps of the copies set aside for this one.
fn set_aside(value: &serde_json::Value) -> Vec<i64> {
    value
        .get(SET_ASIDE_KEY)
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_i64()).collect())
        .unwrap_or_default()
}

/// Where a kept project's folder stands.
pub fn kept_status(dir: &Path, me: &Identity, now_ms: i64) -> KeptStatus {
    at_the_folder();
    let (value, problem) = match copy_in(dir) {
        Copy::Project(value) => (Some(value), None),
        Copy::None => (None, None),
        Copy::NoFolder => (None, Some(no_folder(dir))),
        Copy::NotOne => (
            None,
            Some(format!(
                "{} is not a Corelens project",
                dir.join(PROJECT_FILE).display()
            )),
        ),
        Copy::Unread(why) => (None, Some(why)),
    };
    KeptStatus {
        folder: dir.display().to_string(),
        exists: value.is_some(),
        updated_at: value.as_ref().map(meta_updated_at),
        problem,
        name: value
            .as_ref()
            .map(|v| meta_field(v, "name"))
            .filter(|n| !n.is_empty()),
        saved_by: value.as_ref().and_then(saved_by),
        set_aside: value.as_ref().map(set_aside).unwrap_or_default(),
        seen_at: None,
        lock: read_lock(dir).map(|l| l.view(me, now_ms)),
    }
}

/// The shared copy's `project.corelens`, as text for the page to open.
pub fn read_kept(dir: &Path) -> Result<String, String> {
    at_the_folder();
    read_capped(&dir.join(PROJECT_FILE))
}

/// What a write goes over: the shared copy this machine last read or
/// wrote, by its stamp.
#[derive(Clone, Copy, Debug, Default)]
pub struct Over {
    pub known: Option<i64>,
    /// The person chose this project's copy over that one, which has been
    /// kept aside: what is written says so, for the machine it came from.
    pub chosen: bool,
}

/// Writes the shared copy and takes or refreshes the lock.
///
/// Only over the copy this machine last read or wrote (`over`). Any other
/// is somebody else's save since, which nobody here has seen: nothing is
/// written then, and whose it is and its stamp come back. Other, not later:
/// a colleague's clock may be behind this one. A folder that is not there
/// is not made again: it is one that moved, or a share that is away, and
/// what would be written there is not the folder everybody else opens.
pub fn write_kept(
    dir: &Path,
    mut project: serde_json::Value,
    yaml: &str,
    me: &Identity,
    now_ms: i64,
    over: Over,
) -> Result<Written, String> {
    at_the_folder();
    if !dir.is_absolute() {
        return Err(format!("{} is not a folder that exists.", dir.display()));
    }
    let object = project
        .as_object_mut()
        .ok_or("That is not a Corelens project.")?;
    object.insert(
        SAVED_BY_KEY.into(),
        serde_json::json!(Person {
            engineer: me.engineer.clone(),
            machine: me.machine.clone(),
        }),
    );
    object.remove(SET_ASIDE_KEY);
    let own_aside = |project: &mut serde_json::Value, stamps: Vec<i64>| {
        if !stamps.is_empty() {
            project[SET_ASIDE_KEY] = serde_json::json!(stamps);
        }
    };
    // The copy is looked at, the new one is written beside it, and it goes
    // into its place only if the copy is still the one looked at.
    const TRIES: usize = 5;
    for _ in 0..TRIES {
        let before = file_mark(&dir.join(PROJECT_FILE));
        let mut unreadable = false;
        let mut body = project.clone();
        match copy_in(dir) {
            Copy::NoFolder => return Err(no_folder(dir)),
            Copy::Unread(why) => return Err(why),
            Copy::None => {}
            Copy::NotOne => unreadable = true,
            Copy::Project(there) => {
                let theirs = meta_updated_at(&there);
                if over.known != Some(theirs) {
                    return Ok(Written {
                        folder: dir.display().to_string(),
                        refused: Some(theirs),
                        refused_by: saved_by(&there),
                        unreadable_kept: None,
                        lock: take_lock(dir, me, now_ms).ok(),
                    });
                }
                let mut stamps = set_aside(&there);
                if over.chosen {
                    stamps.push(theirs);
                }
                let from = stamps.len().saturating_sub(SET_ASIDE_MOST);
                own_aside(&mut body, stamps.split_off(from));
            }
        }
        let text = serde_json::to_string_pretty(&body).map_err(|e| e.to_string())?;
        let part = write_part(dir, PROJECT_FILE, &text)?;
        let readable = match write_part(dir, YAML_FILE, yaml) {
            Ok(readable) => readable,
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
        };
        let let_go = || {
            let _ = std::fs::remove_file(&part);
            let _ = std::fs::remove_file(&readable);
        };
        if file_mark(&dir.join(PROJECT_FILE)) != before {
            // Somebody saved meanwhile: looked at again.
            let_go();
            continue;
        }
        let mut unreadable_kept = None;
        if unreadable {
            // Whatever it is, it was somebody's.
            let name = format!("project (could not be read, {now_ms}).corelens");
            if let Err(e) = std::fs::rename(dir.join(PROJECT_FILE), dir.join(&name)) {
                let_go();
                return Err(format!(
                    "{} cannot be read and could not be kept aside: {e}",
                    dir.join(PROJECT_FILE).display()
                ));
            }
            unreadable_kept = Some(name);
        }
        // The readable copy first: once the project is in its place this
        // machine has written it, and nothing after that may fail.
        if let Err(e) = put(dir, YAML_FILE, &readable) {
            let_go();
            return Err(e);
        }
        put(dir, PROJECT_FILE, &part)?;
        return Ok(Written {
            folder: dir.display().to_string(),
            refused: None,
            refused_by: None,
            unreadable_kept,
            lock: take_lock(dir, me, now_ms).ok(),
        });
    }
    Err(format!(
        "{} is being written by somebody else at this moment.",
        dir.display()
    ))
}

/// What tells one state of a file from another without reading it.
fn file_mark(file: &Path) -> Option<(Option<std::time::SystemTime>, u64)> {
    let about = std::fs::metadata(file).ok()?;
    Some((about.modified().ok(), about.len()))
}

/// What a folder under the shared folder holds.
enum Holds {
    Nothing,
    Project(String),
    /// A project file that cannot be read as one: somebody's, not nobody's.
    Unreadable,
}

fn holds(dir: &Path) -> Holds {
    let file = dir.join(PROJECT_FILE);
    if !file.exists() {
        return Holds::Nothing;
    }
    match read_capped(&file)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .map(|v| meta_field(&v, "id"))
    {
        Some(id) if !id.is_empty() => Holds::Project(id),
        _ => Holds::Unreadable,
    }
}

/// Makes the folder a project is kept in: `root/name`, or `root/name-2`
/// and so on when that one holds a different project. Two projects of
/// one name were given one folder, and each save of either replaced the
/// other. A project comes back to the folder that holds it. The name
/// becomes one folder, so anything that would climb out of the shared
/// folder is refused.
pub fn link_folder(root: &Path, name: &str, project_id: &str) -> Result<PathBuf, String> {
    at_the_folder();
    if !root.is_absolute() || !root.is_dir() {
        return Err(format!("{} is not a folder that exists.", root.display()));
    }
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err("The project folder needs a plain name.".into());
    }
    // Its own folder first, whatever that is called by now: a project
    // renamed since it was last kept is still the one in that folder.
    let own = std::fs::read_dir(root)
        .map_err(|e| format!("Could not read {}: {e}", root.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .find(|path| matches!(holds(path), Holds::Project(id) if id == project_id));
    const MOST: u32 = 200;
    let dir = match own {
        Some(dir) => dir,
        None => (1..=MOST)
            .map(|n| {
                root.join(if n == 1 {
                    name.to_string()
                } else {
                    format!("{name}-{n}")
                })
            })
            .find(|dir| matches!(holds(dir), Holds::Nothing))
            .ok_or_else(|| {
                format!(
                    "{} already holds {MOST} projects named {name}.",
                    root.display()
                )
            })?,
    };
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Refuses a folder that has come to hold a different project. Each
/// save of either would replace the other; this one is given a folder of
/// its own by keeping it again.
pub fn not_anothers(dir: &Path, project_id: &str) -> Result<(), String> {
    at_the_folder();
    match holds(dir) {
        Holds::Project(id) if id != project_id => Err(format!(
            "{} holds a different project. Stop keeping this one in the shared folder and keep it again: it will be given a folder of its own.",
            dir.display()
        )),
        _ => Ok(()),
    }
}

/// The stamp of the shared copy this machine last read or wrote.
pub fn seen_at(conn: &rusqlite::Connection, project_id: &str) -> Result<Option<i64>, String> {
    Ok(db::project_settings(conn, project_id)
        .map_err(db_err)?
        .get(PROJECT_SEEN_KEY)
        .and_then(|s| s.trim().parse::<i64>().ok()))
}

/// Remembers it, or forgets it with `None`.
pub fn note_seen(
    conn: &rusqlite::Connection,
    project_id: &str,
    stamp: Option<i64>,
) -> Result<(), String> {
    db::set_project_setting(
        conn,
        project_id,
        PROJECT_SEEN_KEY,
        stamp.map(|s| s.to_string()).as_deref(),
    )
    .map_err(db_err)
}

/// A folder the page names must be a direct child of the shared folder
/// that holds a project — the list this page was shown came from there.
pub fn child_of(root: &Path, folder: &str) -> Result<PathBuf, String> {
    at_the_folder();
    let dir = PathBuf::from(folder);
    let parent_ok = dir.parent().map(|p| p == root).unwrap_or(false);
    if !dir.is_absolute() || !parent_ok || !dir.join(PROJECT_FILE).is_file() {
        return Err(format!(
            "{folder} is not a project folder inside {}.",
            root.display()
        ));
    }
    Ok(dir)
}

// ---------------------------------------------------------------- commands

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

fn shared_root(conn: &rusqlite::Connection) -> Result<Option<PathBuf>, String> {
    // Turned off by an administrator's policy: no folder is used.
    if crate::policy::permit_shared().is_err() {
        return Ok(None);
    }
    Ok(db::all_settings(conn)
        .map_err(db_err)?
        .get(SHARED_ROOT_KEY)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from))
}

fn project_folder(
    conn: &rusqlite::Connection,
    project_id: &str,
) -> Result<Option<PathBuf>, String> {
    // Turned off by an administrator's policy: a project linked before is
    // treated as kept nowhere, so the folder is neither read nor locked.
    if project_id.trim().is_empty() || crate::policy::permit_shared().is_err() {
        return Ok(None);
    }
    Ok(db::project_settings(conn, project_id)
        .map_err(db_err)?
        .get(PROJECT_FOLDER_KEY)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from))
}

/// Runs what a command does in the shared folder on a thread kept for
/// waiting. A share that has stopped answering holds a file call for as
/// long as the system lets it. On one of the few threads every other
/// command runs on, a handful of such calls would stop all of them, a save
/// to this computer included.
async fn waiting<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| format!("The shared folder could not be used: {e}"))?
}

/// Every project in the shared folder; none when no folder is chosen.
#[tauri::command]
pub async fn list_shared_projects(app: tauri::AppHandle) -> Result<Vec<SharedEntry>, String> {
    waiting(move || {
        let state = app.state::<AppState>();
        let root = {
            let conn = state.db.lock().map_err(db_err)?;
            shared_root(&conn)?
        };
        match root {
            Some(root) => list_shared(&root, &Identity::here(), now_ms()),
            None => Ok(Vec::new()),
        }
    })
    .await
}

/// Keeps a project in `<shared>/<name>` from now on: the folder is made
/// and remembered as the project's. The page writes the files with
/// `keep_project` next.
#[tauri::command]
pub async fn link_project_folder(
    app: tauri::AppHandle,
    project_id: String,
    name: String,
) -> Result<String, String> {
    waiting(move || {
        let state = app.state::<AppState>();
        crate::licence::permit(&state, crate::licence::Action::Edit)?;
        link_in(&state, &project_id, &name)
    })
    .await
}

/// [`link_project_folder`].
pub(crate) fn link_in(state: &AppState, project_id: &str, name: &str) -> Result<String, String> {
    crate::policy::permit_shared()?;
    let root = {
        let conn = state.db.lock().map_err(db_err)?;
        shared_root(&conn)?
    }
    .ok_or("Choose the shared projects folder first, under Settings → Shared projects.")?;
    if project_id.trim().is_empty() {
        return Err("No project is open.".into());
    }
    // Looked for and made with the database free: every folder there is
    // looked into, and the share may be slow to answer or not answer.
    let dir = link_folder(&root, name, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    db::set_project_setting(
        &conn,
        project_id,
        PROJECT_FOLDER_KEY,
        Some(&dir.display().to_string()),
    )
    .map_err(db_err)?;
    // Nothing of what is in that folder has been read yet.
    note_seen(&conn, project_id, None)?;
    Ok(dir.display().to_string())
}

/// Stops keeping a project in its folder. The files there are left;
/// this machine's lock is released.
#[tauri::command]
pub async fn unlink_project_folder(
    app: tauri::AppHandle,
    project_id: String,
) -> Result<(), String> {
    waiting(move || unlink_in(&app.state::<AppState>(), &project_id)).await
}

/// [`unlink_project_folder`].
pub(crate) fn unlink_in(state: &AppState, project_id: &str) -> Result<(), String> {
    let dir = {
        let conn = state.db.lock().map_err(db_err)?;
        let dir = project_folder(&conn, project_id)?;
        note_seen(&conn, project_id, None)?;
        db::set_project_setting(&conn, project_id, PROJECT_FOLDER_KEY, None).map_err(db_err)?;
        dir
    };
    // The project is kept nowhere by now, whatever the folder does: the
    // lock file is removed with the database free, and a share that does
    // not answer holds up nothing but this.
    if let Some(dir) = dir {
        let _ = release_lock(&dir, &Identity::here());
    }
    Ok(())
}

/// A project in the shared folder brought onto this machine, as the page
/// saves it next.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Adopted {
    /// The shared copy's text, for the page to save under its own id.
    pub text: String,
    /// The workspace the person chose for it, made ready: the page saves
    /// the project into this one.
    pub placed: crate::workspace_transfer::Placed,
}

/// A project in the shared folder, brought onto this machine once the
/// person has chosen its workspace: an existing one (`workspace_id`) or a
/// new one (`new_name`). The workspace is made at least as strict as the
/// one the copy says it was kept from, read here from the copy itself.
/// The folder is remembered as that project's and must be one the shared
/// list showed.
#[tauri::command]
pub async fn adopt_shared_project(
    app: tauri::AppHandle,
    folder: String,
    workspace_id: Option<String>,
    new_name: Option<String>,
) -> Result<Adopted, String> {
    waiting(move || {
        let state = app.state::<AppState>();
        crate::licence::permit(&state, crate::licence::Action::Edit)?;
        let target = crate::workspace_transfer::Target::from_args(workspace_id, new_name)?;
        // Read before anything is held: the folder may be on a share that
        // has stopped answering, and what follows is held from every project
        // that is opened or moved and from forwarding.
        let copy = copy_to_adopt(&state, &folder)?;
        let _switching = crate::mcp::local_only_switching();
        let before = crate::mcp::Scope::now(&state);
        let adopted = crate::mcp::forward::saving_local_only(|| adopt_copy(&state, copy, &target))?;
        let after = crate::mcp::Scope::now(&state);
        crate::mcp::local_only_followed(&app, crate::mcp::Cause::Workspace, &before, &after);
        Ok(adopted)
    })
    .await
}

/// [`adopt_shared_project`]'s two halves, the read and what follows it,
/// without following local only.
#[cfg(test)]
pub(crate) fn adopt_in(
    state: &AppState,
    folder: &str,
    target: &crate::workspace_transfer::Target,
) -> Result<Adopted, String> {
    let copy = copy_to_adopt(state, folder)?;
    adopt_copy(state, copy, target)
}

/// A shared copy as it was read from its folder.
pub(crate) struct SharedCopy {
    /// The folder it is in.
    dir: PathBuf,
    /// Its text, and the same parsed.
    text: String,
    value: serde_json::Value,
}

/// Reads and parses the shared copy in `dir`. The database is not held
/// while it is read, nor is anything else: see [`at_the_folder`].
fn read_copy(dir: PathBuf) -> Result<SharedCopy, String> {
    let text = read_kept(&dir)?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("{} is not a Corelens project: {e}", dir.display()))?;
    Ok(SharedCopy { dir, text, value })
}

/// The copy in a folder the page names, which must be one the shared
/// list showed, read with the database free.
fn copy_to_adopt(state: &AppState, folder: &str) -> Result<SharedCopy, String> {
    crate::policy::permit_shared()?;
    let root = {
        let conn = state.db.lock().map_err(db_err)?;
        shared_root(&conn)?
    }
    .ok_or("No shared projects folder is chosen.")?;
    read_copy(child_of(&root, folder)?)
}

/// Makes the chosen workspace ready for a copy that was read and
/// remembers its folder as the project's. Nothing in the folder is
/// touched.
fn adopt_copy(
    state: &AppState,
    copy: SharedCopy,
    target: &crate::workspace_transfer::Target,
) -> Result<Adopted, String> {
    let SharedCopy { dir, text, value } = copy;
    let id = meta_field(&value, "id");
    if id.is_empty() {
        return Err(format!("{} has no project id.", dir.display()));
    }
    let from = crate::workspace_transfer::read_stamp(&value);
    let placed = crate::workspace_transfer::place_for(state, target, from.as_ref())?;
    let conn = state.db.lock().map_err(db_err)?;
    db::set_project_setting(
        &conn,
        &id,
        PROJECT_FOLDER_KEY,
        Some(&dir.display().to_string()),
    )
    .map_err(db_err)?;
    // What is brought over is what this machine has now read.
    note_seen(&conn, &id, Some(meta_updated_at(&value)))?;
    Ok(Adopted { text, placed })
}

/// Where a kept project's shared copy stands; `None` for a project
/// not kept anywhere.
#[tauri::command]
pub async fn kept_project_status(
    app: tauri::AppHandle,
    project_id: String,
) -> Result<Option<KeptStatus>, String> {
    waiting(move || kept_status_in(&app.state::<AppState>(), &project_id)).await
}

/// [`kept_project_status`].
pub(crate) fn kept_status_in(
    state: &AppState,
    project_id: &str,
) -> Result<Option<KeptStatus>, String> {
    let (dir, seen) = {
        let conn = state.db.lock().map_err(db_err)?;
        (
            project_folder(&conn, project_id)?,
            seen_at(&conn, project_id)?,
        )
    };
    Ok(dir.map(|d| KeptStatus {
        seen_at: seen,
        ..kept_status(&d, &Identity::here(), now_ms())
    }))
}

/// The page has opened the shared copy with this stamp: it is what this
/// machine has now read of the folder. Only for a project that is kept.
#[tauri::command(async)]
pub fn note_kept_seen(
    state: State<'_, AppState>,
    project_id: String,
    updated_at: i64,
) -> Result<(), String> {
    let conn = state.db.lock().map_err(db_err)?;
    if project_folder(&conn, &project_id)?.is_none() {
        return Err("This project is not kept in a shared folder.".into());
    }
    note_seen(&conn, &project_id, Some(updated_at))
}

/// The shared copy of a kept project, as the page reads it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeptCopy {
    /// The shared copy's text.
    pub text: String,
    /// What reading it did to the project's workspace here, so the page
    /// can say it.
    pub placed: crate::workspace_transfer::Placed,
}

/// The shared copy of a project kept in a folder.
///
/// Whatever the page then does with it, the copy's content is now on this
/// machine, in this project's workspace: as this project, or kept aside
/// beside it. So the workspace is first made at least as strict as the one
/// the copy says it was kept from, read here from the copy itself, as on
/// the way in from the shared folder; it is never opened up.
#[tauri::command]
pub async fn read_kept_project(
    app: tauri::AppHandle,
    project_id: String,
) -> Result<KeptCopy, String> {
    waiting(move || {
        let state = app.state::<AppState>();
        // Read before anything is held: the folder may be on a share that
        // has stopped answering, and what follows is held from every project
        // that is opened or moved and from forwarding.
        let copy = kept_copy(&state, &project_id);
        let _switching = crate::mcp::local_only_switching();
        let before = crate::mcp::Scope::now(&state);
        let read = crate::mcp::forward::saving_local_only(|| {
            copy.and_then(|copy| place_kept(&state, &project_id, copy))
        });
        let after = crate::mcp::Scope::now(&state);
        crate::mcp::local_only_followed(&app, crate::mcp::Cause::Workspace, &before, &after);
        read
    })
    .await
}

/// [`read_kept_project`]'s two halves, the read and what follows it,
/// without following local only.
#[cfg(test)]
pub(crate) fn read_kept_in(state: &AppState, project_id: &str) -> Result<KeptCopy, String> {
    let copy = kept_copy(state, project_id)?;
    place_kept(state, project_id, copy)
}

/// The shared copy of a kept project, read from the folder stored for it
/// with the database free.
fn kept_copy(state: &AppState, project_id: &str) -> Result<SharedCopy, String> {
    let dir = {
        let conn = state.db.lock().map_err(db_err)?;
        project_folder(&conn, project_id)?
    }
    .ok_or("This project is not kept in a shared folder.")?;
    read_copy(dir)
}

/// Makes the project's workspace at least as strict as the copy that was
/// read says its own was. Nothing in the folder is touched.
fn place_kept(state: &AppState, project_id: &str, copy: SharedCopy) -> Result<KeptCopy, String> {
    let SharedCopy { dir, text, value } = copy;
    let conn = state.db.lock().map_err(db_err)?;
    // The database was free while the copy was read: the project may have
    // stopped being kept there since, and its copy then changes nothing.
    if project_folder(&conn, project_id)?.as_deref() != Some(dir.as_path()) {
        return Err("This project is not kept in a shared folder.".into());
    }
    let from = crate::workspace_transfer::read_stamp(&value);
    // A kept project is stored here; its workspace is the one the copy
    // lands in, Unassigned where none is recorded.
    let workspace = crate::workspaces::workspace_of(&conn, project_id)
        .map_err(db_err)?
        .unwrap_or_else(|| crate::workspaces::UNASSIGNED.to_string());
    let placed = crate::workspace_transfer::place(
        &conn,
        &crate::workspace_transfer::Target::Existing(workspace),
        from.as_ref(),
    )?;
    if placed.made_local_only || placed.kept_assistants_out {
        crate::applog::info(
            "workspaces",
            "a shared copy made its project's workspace stricter",
        );
    }
    Ok(KeptCopy { text, placed })
}

/// Writes the shared copy of a kept project — into the folder stored
/// for it, never one the page names, and only over the copy the page names
/// (`known_updated_at`): see [`write_kept`].
#[tauri::command]
pub async fn keep_project(
    app: tauri::AppHandle,
    project_id: String,
    json: String,
    yaml: String,
    known_updated_at: Option<i64>,
    chosen: bool,
) -> Result<Written, String> {
    waiting(move || {
        let state = app.state::<AppState>();
        crate::licence::permit(&state, crate::licence::Action::Save)?;
        let over = Over {
            known: known_updated_at,
            chosen,
        };
        keep_in(&state, &project_id, json, &yaml, over)
    })
    .await
}

/// [`keep_project`].
pub(crate) fn keep_in(
    state: &AppState,
    project_id: &str,
    json: String,
    yaml: &str,
    over: Over,
) -> Result<Written, String> {
    crate::policy::permit_shared()?;
    let project_id = project_id.to_string();
    let (dir, stamp) = {
        let conn = state.db.lock().map_err(db_err)?;
        (
            project_folder(&conn, &project_id)?,
            crate::workspace_transfer::stamp_of_project(&conn, &project_id).map_err(db_err)?,
        )
    };
    let dir = dir.ok_or("This project is not kept in a shared folder.")?;
    not_anothers(&dir, &project_id)?;
    // The copy says which workspace it is kept from, as this machine holds
    // it now, whatever the page sent.
    let project = crate::workspace_transfer::with_stamp(&json, stamp.as_ref())?;
    let stamp = meta_updated_at(&project);
    let written = write_kept(&dir, project, yaml, &Identity::here(), now_ms(), over)?;
    // What was written is what this machine last saw of the folder. The
    // write is made by now: that this could not be noted does not undo it.
    if written.refused.is_none() {
        let noted = state
            .db
            .lock()
            .map_err(db_err)
            .and_then(|conn| note_seen(&conn, &project_id, Some(stamp)));
        if let Err(why) = noted {
            crate::applog::warn(
                "shared",
                &format!("what was written to the shared folder could not be noted: {why}"),
            );
        }
    }
    Ok(written)
}

/// Takes or refreshes this machine's lock on a kept project; says whose
/// it is when it is somebody else's.
#[tauri::command]
pub async fn keep_project_lock(
    app: tauri::AppHandle,
    project_id: String,
) -> Result<Option<LockView>, String> {
    waiting(move || keep_lock_in(&app.state::<AppState>(), &project_id)).await
}

/// [`keep_project_lock`].
pub(crate) fn keep_lock_in(state: &AppState, project_id: &str) -> Result<Option<LockView>, String> {
    let dir = {
        let conn = state.db.lock().map_err(db_err)?;
        project_folder(&conn, project_id)?
    };
    match dir {
        Some(dir) if dir.is_dir() => take_lock(&dir, &Identity::here(), now_ms()).map(Some),
        _ => Ok(None),
    }
}

/// Releases this machine's lock on a kept project, if it holds it.
#[tauri::command]
pub async fn release_project_lock(app: tauri::AppHandle, project_id: String) -> Result<(), String> {
    waiting(move || {
        let dir = {
            let state = app.state::<AppState>();
            let conn = state.db.lock().map_err(db_err)?;
            project_folder(&conn, &project_id)?
        };
        match dir {
            Some(dir) if dir.is_dir() => release_lock(&dir, &Identity::here()),
            _ => Ok(()),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cv-shared-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn me() -> Identity {
        Identity {
            engineer: "sam".into(),
            machine: "laptop-1".into(),
            computer: None,
        }
    }

    fn other() -> Identity {
        Identity {
            engineer: "alex".into(),
            machine: "desk-7".into(),
            computer: None,
        }
    }

    fn project(id: &str, name: &str, updated: i64) -> String {
        format!(
            r#"{{"meta":{{"id":"{id}","name":"{name}","customer":"Example Co","site":"HQ","ticket":"","engineer":"","createdAt":1,"updatedAt":{updated},"archived":false}},"documentVersion":1,"document":{{"pages":[]}}}}"#
        )
    }

    /// A free lock is taken; a fresh one of somebody else's is reported,
    /// not replaced; a stale one is taken over; one's own is refreshed and
    /// keeps its start; a release removes only one's own.
    #[test]
    fn the_lock_informs_and_a_stale_one_is_taken_over() {
        let dir = scratch("lock");
        let t0 = 1_700_000_000_000;
        let first = take_lock(&dir, &me(), t0).unwrap();
        assert!(first.mine && !first.stale && first.since_ms == t0);
        // Somebody else, a minute later: told it is held.
        let held = take_lock(&dir, &other(), t0 + 60_000).unwrap();
        assert_eq!(
            (
                held.engineer.as_str(),
                held.machine.as_str(),
                held.mine,
                held.stale
            ),
            ("sam", "laptop-1", false, false)
        );
        assert_eq!(read_lock(&dir).unwrap().engineer, "sam", "left in place");
        // The holder refreshes: the start is kept, the seen time moves.
        let again = take_lock(&dir, &me(), t0 + 120_000).unwrap();
        assert_eq!(
            (again.since_ms, again.seen_ms, again.mine),
            (t0, t0 + 120_000, true)
        );
        // Nobody refreshes it for longer than the stale window: taken over.
        let taken = take_lock(&dir, &other(), t0 + 120_000 + LOCK_STALE_MS + 1).unwrap();
        assert!(taken.mine, "{taken:?}");
        assert_eq!(read_lock(&dir).unwrap().engineer, "alex");
        // A release by someone who does not hold it leaves it.
        release_lock(&dir, &me()).unwrap();
        assert!(dir.join(LOCK_FILE).exists());
        release_lock(&dir, &other()).unwrap();
        assert!(!dir.join(LOCK_FILE).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The shared folder lists each project folder under it, by name,
    /// with its lock; other folders and files are passed over.
    #[test]
    fn a_shared_folder_lists_its_projects_and_nothing_else() {
        let root = scratch("list");
        for (sub, body) in [
            ("zeta-site", project("p-z", "Zeta site", 5)),
            ("alpha-core", project("p-a", "Alpha core", 9)),
        ] {
            let dir = root.join(sub);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(PROJECT_FILE), body).unwrap();
        }
        std::fs::create_dir_all(root.join("minutes")).unwrap();
        std::fs::write(root.join("minutes/notes.txt"), "not a project").unwrap();
        std::fs::create_dir_all(root.join("broken")).unwrap();
        std::fs::write(root.join("broken").join(PROJECT_FILE), "{not json").unwrap();
        std::fs::write(root.join("stray.corelens"), "{}").unwrap();
        take_lock(&root.join("alpha-core"), &other(), 1_000).unwrap();
        let list = list_shared(&root, &me(), 2_000).unwrap();
        assert_eq!(
            list.iter()
                .map(|e| (e.name.as_str(), e.id.as_str(), e.updated_at))
                .collect::<Vec<_>>(),
            [("Alpha core", "p-a", 9), ("Zeta site", "p-z", 5)]
        );
        let lock = list[0].lock.as_ref().unwrap();
        assert_eq!(
            (lock.engineer.as_str(), lock.mine, lock.stale),
            ("alex", false, false)
        );
        assert!(list[1].lock.is_none());
        assert_eq!(list[0].customer, "Example Co");
        assert!(list_shared(&root.join("missing"), &me(), 0).is_err());
        assert!(list_shared(Path::new("relative"), &me(), 0).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The copy this machine last saw.
    fn knows(stamp: i64) -> Over {
        Over {
            known: Some(stamp),
            chosen: false,
        }
    }

    fn value(id: &str, updated: i64) -> serde_json::Value {
        serde_json::from_str(&project(id, "Kept", updated)).unwrap()
    }

    /// The files in a folder, by name.
    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A write puts both files in place, takes the lock, says who saved,
    /// and leaves nothing half written.
    #[test]
    fn a_write_keeps_both_files_and_says_who_saved() {
        let dir = scratch("write");
        let first = write_kept(
            &dir,
            value("p-1", 100),
            "a: 1\n",
            &me(),
            1_000,
            Over::default(),
        );
        let first = first.unwrap();
        assert_eq!(first.refused, None);
        assert!(first.lock.as_ref().unwrap().mine);
        assert_eq!(
            std::fs::read_to_string(dir.join(YAML_FILE)).unwrap(),
            "a: 1\n"
        );
        assert_eq!(files(&dir), [PROJECT_FILE, LOCK_FILE, YAML_FILE]);
        let status = kept_status(&dir, &other(), 1_000);
        assert_eq!((status.exists, status.updated_at), (true, Some(100)));
        assert_eq!(status.name.as_deref(), Some("Kept"));
        assert_eq!(status.saved_by.unwrap().engineer, "sam");
        assert_eq!(status.problem, None);
        // Seen up to date: written.
        let next = write_kept(&dir, value("p-1", 400), "a: 4\n", &me(), 3_000, knows(100)).unwrap();
        assert_eq!(next.refused, None);
        assert_eq!(kept_status(&dir, &me(), 0).updated_at, Some(400));
        assert!(write_kept(
            Path::new("relative/kept"),
            value("p-1", 1),
            "",
            &me(),
            0,
            Over::default()
        )
        .is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Two engineers with one project open. A save never replaces a shared
    /// copy this machine has not read: it is refused, nothing is written,
    /// and whose copy it is comes back.
    #[test]
    fn a_copy_this_machine_never_read_is_not_replaced() {
        let dir = scratch("refuse");
        write_kept(&dir, value("p-1", 100), "", &me(), 1_000, Over::default()).unwrap();
        // The colleague read 100 and saves 200.
        write_kept(
            &dir,
            value("p-1", 200),
            "b: 2\n",
            &other(),
            2_000,
            knows(100),
        )
        .unwrap();
        let as_it_was = read_kept(&dir).unwrap();
        for (what, over) in [
            ("an older copy known", knows(100)),
            ("none known", Over::default()),
        ] {
            let refused =
                write_kept(&dir, value("p-1", 300), "a: 3\n", &me(), 3_000, over).unwrap();
            assert_eq!(refused.refused, Some(200), "{what}");
            assert_eq!(
                refused.refused_by.as_ref().unwrap().engineer,
                "alex",
                "{what}"
            );
            assert_eq!(
                read_kept(&dir).unwrap(),
                as_it_was,
                "{what}: theirs was replaced"
            );
            assert_eq!(
                std::fs::read_to_string(dir.join(YAML_FILE)).unwrap(),
                "b: 2\n",
                "{what}"
            );
        }
        // By its stamp theirs is the older copy where their clock is
        // behind, and it is still one this machine never read.
        write_kept(&dir, value("p-1", 150), "", &other(), 4_000, knows(200)).unwrap();
        let refused = write_kept(&dir, value("p-1", 500), "", &me(), 5_000, knows(200)).unwrap();
        assert_eq!(refused.refused, Some(150));
        assert!(
            files(&dir).iter().all(|f| !f.contains(".part")),
            "{:?}",
            files(&dir)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Chosen over a colleague's, which was kept aside: the copy written
    /// says which one it replaced, and goes on saying it, so that the
    /// colleague's machine does not take it for a later state of its own.
    #[test]
    fn a_copy_chosen_over_another_names_the_one_set_aside() {
        let dir = scratch("chosen");
        write_kept(
            &dir,
            value("p-1", 200),
            "",
            &other(),
            1_000,
            Over::default(),
        )
        .unwrap();
        let chosen = Over {
            known: Some(200),
            chosen: true,
        };
        write_kept(&dir, value("p-1", 300), "", &me(), 2_000, chosen).unwrap();
        assert_eq!(kept_status(&dir, &other(), 0).set_aside, [200]);
        write_kept(&dir, value("p-1", 400), "", &me(), 3_000, knows(300)).unwrap();
        assert_eq!(
            kept_status(&dir, &other(), 0).set_aside,
            [200],
            "forgotten at the next save"
        );
        // What the page sends says nothing of either.
        let mut sent = value("p-1", 500);
        sent[SET_ASIDE_KEY] = serde_json::json!([1, 2, 3]);
        write_kept(&dir, sent, "", &me(), 4_000, knows(400)).unwrap();
        assert_eq!(kept_status(&dir, &other(), 0).set_aside, [200]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A shared folder that has moved, or is not connected, is not made
    /// again: a save there would be one nobody else opens.
    #[test]
    fn a_folder_that_is_away_is_not_made_again() {
        let root = scratch("away");
        let dir = root.join("moved").join("kept");
        let why = write_kept(&dir, value("p-1", 5), "", &me(), 1, knows(4)).unwrap_err();
        assert!(why.contains("is not there"), "{why}");
        assert!(!dir.exists() && !root.join("moved").exists());
        let status = kept_status(&dir, &me(), 1);
        assert!(!status.exists && status.problem.unwrap().contains("is not there"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A shared copy that is not a project any more (cut short by a sync
    /// that stopped) is kept under another name before one is written.
    #[test]
    fn a_copy_that_cannot_be_read_is_kept_aside_first() {
        let dir = scratch("cut-short");
        std::fs::write(dir.join(PROJECT_FILE), "{\"meta\": {\"id\": \"p-").unwrap();
        assert!(kept_status(&dir, &me(), 1).problem.is_some());
        let written = write_kept(&dir, value("p-1", 5), "", &me(), 77, knows(4)).unwrap();
        let kept = written.unreadable_kept.unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join(&kept)).unwrap(),
            "{\"meta\": {\"id\": \"p-"
        );
        assert_eq!(kept_status(&dir, &me(), 1).updated_at, Some(5));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The one who holds the lock is told who else has the project open,
    /// for as long as they do, and so is everybody else.
    #[test]
    fn everybody_who_has_the_project_open_is_told_of_the_others() {
        let third = Identity {
            engineer: "robin o'dell".into(),
            machine: "lab/2".into(),
            computer: None,
        };
        let names = |v: &LockView| {
            v.others
                .iter()
                .map(|o| o.engineer.clone())
                .collect::<Vec<_>>()
        };
        let dir = scratch("others");
        let t0 = 1_700_000_000_000;
        assert!(take_lock(&dir, &me(), t0).unwrap().others.is_empty());
        let theirs = take_lock(&dir, &other(), t0 + 1_000).unwrap();
        assert!(!theirs.mine && theirs.others.is_empty(), "{theirs:?}");
        let mine = take_lock(&dir, &me(), t0 + 2_000).unwrap();
        assert!(mine.mine);
        assert_eq!(names(&mine), ["alex"], "the holder is not told");
        assert_eq!(mine.others[0].since_ms, t0 + 1_000);
        take_lock(&dir, &third, t0 + 3_000).unwrap();
        assert_eq!(
            names(&take_lock(&dir, &me(), t0 + 4_000).unwrap()),
            ["alex", "robin o'dell"]
        );
        assert_eq!(
            names(&take_lock(&dir, &other(), t0 + 5_000).unwrap()),
            ["robin o'dell"]
        );
        // Looked at often, written seldom.
        assert_eq!(
            read_lock(&dir).unwrap().seen_ms,
            t0,
            "the lock was written at every look"
        );
        assert_eq!(
            take_lock(&dir, &me(), t0 + LOCK_REFRESH_MS)
                .unwrap()
                .seen_ms,
            t0 + LOCK_REFRESH_MS
        );
        // One leaves, one is not heard from again.
        release_lock(&dir, &other()).unwrap();
        assert_eq!(
            names(&take_lock(&dir, &me(), t0 + LOCK_REFRESH_MS + 1).unwrap()),
            ["robin o'dell"]
        );
        let later = t0 + 3_000 + LOCK_STALE_MS + 1;
        assert!(take_lock(&dir, &me(), later).unwrap().others.is_empty());
        // The holder goes: the next one to look holds the lock, and is not
        // listed beside it.
        take_lock(&dir, &other(), later).unwrap();
        release_lock(&dir, &me()).unwrap();
        let taken = take_lock(&dir, &other(), later + 1).unwrap();
        assert!(taken.mine && taken.others.is_empty(), "{taken:?}");
        release_lock(&dir, &other()).unwrap();
        take_lock(&dir, &me(), later + ALSO_OPEN_GONE_MS + 4_000).unwrap();
        assert_eq!(
            files(&dir),
            [LOCK_FILE],
            "files of sessions long gone are left"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The command's own half: a refused write is not noted as seen, so
    /// the next opening asks about the two copies.
    #[test]
    fn a_refused_write_is_not_noted_as_read() {
        let (root, dir, state) = a_kept_project("refused");
        std::fs::write(dir.join(PROJECT_FILE), project("p-x", "Kept", 9)).unwrap();
        let said = keep_in(&state, "p-x", project("p-x", "Kept", 12), "", knows(7)).unwrap();
        assert_eq!(said.refused, Some(9));
        let status = kept_status_in(&state, "p-x").unwrap().unwrap();
        assert_eq!((status.updated_at, status.seen_at), (Some(9), Some(7)));
        // And with the shared folder away, nothing is written or noted.
        std::fs::rename(&root, root.with_extension("away")).unwrap();
        assert!(keep_in(&state, "p-x", project("p-x", "Kept", 12), "", knows(7)).is_err());
        assert!(!root.exists(), "the missing folder was made again");
        assert_eq!(seen_at(&state.db.lock().unwrap(), "p-x").unwrap(), Some(7));
        std::fs::remove_dir_all(root.with_extension("away")).unwrap();
    }

    /// A folder that holds a different project is never the folder of
    /// this one. Two projects of one name were kept in one folder: the
    /// second's first save replaced the first's files, and from then on
    /// each engineer's save replaced the other's project.
    #[test]
    fn a_folder_that_holds_another_project_is_not_used() {
        let root = scratch("taken");
        let theirs = link_folder(&root, "core-upgrade", "p-a").unwrap();
        assert_eq!(theirs, root.join("core-upgrade"));
        std::fs::write(theirs.join(PROJECT_FILE), project("p-a", "Core upgrade", 5)).unwrap();
        // Another project of the same name gets a folder of its own.
        let mine = link_folder(&root, "core-upgrade", "p-b").unwrap();
        assert_eq!(
            mine,
            root.join("core-upgrade-2"),
            "a second project was given the first's folder"
        );
        assert!(mine.is_dir());
        assert_eq!(
            read_kept(&theirs).unwrap(),
            project("p-a", "Core upgrade", 5),
            "and the first's files were touched"
        );
        std::fs::write(mine.join(PROJECT_FILE), project("p-b", "Core upgrade", 6)).unwrap();
        // A third, and the next free name.
        assert_eq!(
            link_folder(&root, "core-upgrade", "p-c").unwrap(),
            root.join("core-upgrade-3")
        );
        // Each project comes back to its own folder: kept again after
        // being let go, it is not given another.
        assert_eq!(link_folder(&root, "core-upgrade", "p-a").unwrap(), theirs);
        assert_eq!(link_folder(&root, "core-upgrade", "p-b").unwrap(), mine);
        // Renamed since, it is still the project in its folder.
        assert_eq!(
            link_folder(&root, "core-upgrade-phase-two", "p-b").unwrap(),
            mine
        );
        // A folder that has come to hold another project is not written to.
        assert!(not_anothers(&theirs, "p-a").is_ok());
        assert!(not_anothers(&theirs, "p-b")
            .unwrap_err()
            .contains("holds a different project"));
        assert!(not_anothers(&root.join("nothing-here"), "p-b").is_ok());
        // A file there that cannot be read as a project is somebody's,
        // not nobody's.
        let odd = root.join("branch");
        std::fs::create_dir_all(&odd).unwrap();
        std::fs::write(odd.join(PROJECT_FILE), "not a project").unwrap();
        assert_eq!(
            link_folder(&root, "branch", "p-d").unwrap(),
            root.join("branch-2")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// What this machine last read from or wrote to a kept project's
    /// folder is remembered with the project, and forgotten when the
    /// project stops being kept.
    #[test]
    fn what_was_last_seen_of_the_shared_copy_is_remembered() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        for id in ["p-a", "p-b"] {
            conn.execute(
                "INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, 'P', 0, 0)",
                [id],
            )
            .unwrap();
        }
        assert_eq!(seen_at(&conn, "p-a").unwrap(), None);
        note_seen(&conn, "p-a", Some(1_700_000_000_123)).unwrap();
        assert_eq!(seen_at(&conn, "p-a").unwrap(), Some(1_700_000_000_123));
        assert_eq!(
            seen_at(&conn, "p-b").unwrap(),
            None,
            "one project's is not another's"
        );
        note_seen(&conn, "p-a", None).unwrap();
        assert_eq!(seen_at(&conn, "p-a").unwrap(), None);
    }

    /// A kept folder is made inside the shared folder under a plain name;
    /// a page may adopt only a direct child that holds a project.
    #[test]
    fn a_kept_folder_stays_inside_the_shared_folder() {
        let root = scratch("link");
        let dir = link_folder(&root, "branch-12", "p-b").unwrap();
        assert_eq!(dir, root.join("branch-12"));
        assert!(dir.is_dir());
        for bad in ["..", "../out", "a/b", "", "."] {
            assert!(link_folder(&root, bad, "p-b").is_err(), "{bad:?}");
        }
        assert!(link_folder(Path::new("relative"), "x", "p-b").is_err());
        assert!(
            child_of(&root, &dir.display().to_string()).is_err(),
            "no project in it yet"
        );
        std::fs::write(dir.join(PROJECT_FILE), project("p-b", "Branch 12", 1)).unwrap();
        assert_eq!(child_of(&root, &dir.display().to_string()).unwrap(), dir);
        let nested = dir.join("deeper");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join(PROJECT_FILE), project("p-n", "Nested", 1)).unwrap();
        assert!(
            child_of(&root, &nested.display().to_string()).is_err(),
            "not a direct child"
        );
        assert!(child_of(&root, &root.parent().unwrap().display().to_string()).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn profile() -> AppState {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        db::migrate_for_tests(&conn);
        let (engine, _rx) = corelens_probe::Engine::new(4);
        AppState {
            engine,
            db: std::sync::Mutex::new(conn),
            session_id: std::sync::Mutex::new(None),
            project_id: std::sync::Mutex::new(None),
            jobs: std::sync::Arc::new(crate::jobs::Jobs::default()),
            vault_key: std::sync::Mutex::new(None),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: std::sync::Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: std::sync::Mutex::new(None),
            open_workspace: std::sync::Mutex::new(None),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: std::sync::Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        }
    }

    fn stored(id: &str, updated: i64) -> db::ProjectPackage {
        let meta = db::ProjectMeta {
            id: id.into(),
            name: "Kept".into(),
            customer: String::new(),
            site: String::new(),
            ticket: String::new(),
            engineer: String::new(),
            description: String::new(),
            created_at: 1,
            updated_at: updated,
            archived: false,
        };
        db::ProjectPackage {
            meta,
            document_version: 1,
            document: serde_json::json!({ "pages": [] }),
        }
    }

    /// Two profiles exchange a project through the shared folder. The copy
    /// one keeps names its workspace and that local only holds there; the
    /// other is offered the workspace of the same name, and the project
    /// lands there only once that is chosen, the workspace made local only
    /// on the way in.
    #[test]
    fn two_profiles_exchange_a_project_into_the_same_named_workspace() {
        use crate::workspace_settings::{is_on, LOCAL_ONLY, MCP_ALLOWED};
        use crate::workspace_transfer::{same_named, Target};
        let root = scratch("two-profiles");
        let a = profile();
        let b = profile();
        let a_ws = {
            let conn = a.db.lock().unwrap();
            db::set_setting(&conn, SHARED_ROOT_KEY, Some(&root.display().to_string())).unwrap();
            let ws = crate::workspaces::create(&conn, "Example Customer").unwrap();
            crate::workspace_settings::set(&conn, &ws.id, LOCAL_ONLY, Some("1")).unwrap();
            db::save_project_into(&conn, &stored("p-x", 7), None, Some(&ws.id)).unwrap();
            let dir = link_folder(&root, "kept", "p-x").unwrap();
            db::set_project_setting(
                &conn,
                "p-x",
                PROJECT_FOLDER_KEY,
                Some(&dir.display().to_string()),
            )
            .unwrap();
            ws
        };
        // The page sends a stamp of its own; the folder gets this machine's.
        let page_json = project("p-x", "Kept", 7).replacen(
            '{',
            r#"{"workspace":{"name":"Elsewhere","localOnly":false,"assistants":true},"#,
            1,
        );
        keep_in(&a, "p-x", page_json, "a: 1\n", Over::default()).unwrap();

        let (b_ws, open_ws) = {
            let conn = b.db.lock().unwrap();
            db::set_setting(&conn, SHARED_ROOT_KEY, Some(&root.display().to_string())).unwrap();
            let same = crate::workspaces::create(&conn, "example customer").unwrap();
            let open = crate::workspaces::create(&conn, "Open Customer").unwrap();
            crate::workspace_settings::set(&conn, &open.id, MCP_ALLOWED, Some("1")).unwrap();
            (same, open)
        };
        let listed = list_shared(&root, &other(), 10).unwrap();
        assert_eq!(listed.len(), 1);
        let stamp = listed[0]
            .workspace
            .clone()
            .expect("the copy names its workspace");
        assert_eq!(
            (stamp.name.as_deref(), stamp.local_only, stamp.assistants),
            (Some("Example Customer"), true, false)
        );
        // Offered: the same name, whatever its case.
        let offered = same_named(&b.db.lock().unwrap(), stamp.name.as_deref().unwrap()).unwrap();
        assert_eq!(offered.as_deref(), Some(b_ws.id.as_str()));
        // Nothing has joined anything before the person chooses.
        assert!(!is_on(&b.db.lock().unwrap(), &b_ws.id, LOCAL_ONLY).unwrap());

        let adopted = adopt_in(&b, &listed[0].folder, &Target::Existing(b_ws.id.clone())).unwrap();
        assert_eq!(adopted.placed.workspace_id, b_ws.id);
        assert!(
            adopted.placed.made_local_only,
            "a local-only copy does not land as not local only"
        );
        let conn = b.db.lock().unwrap();
        assert!(is_on(&conn, &b_ws.id, LOCAL_ONLY).unwrap());
        assert!(
            !is_on(&conn, &open_ws.id, LOCAL_ONLY).unwrap(),
            "no other workspace is touched"
        );
        db::save_project_into(
            &conn,
            &stored("p-x", 7),
            None,
            Some(&adopted.placed.workspace_id),
        )
        .unwrap();
        assert_eq!(
            crate::workspaces::workspace_of(&conn, "p-x")
                .unwrap()
                .as_deref(),
            Some(b_ws.id.as_str())
        );
        assert_eq!(
            db::project_settings(&conn, "p-x")
                .unwrap()
                .get(PROJECT_FOLDER_KEY)
                .map(String::as_str),
            Some(listed[0].folder.as_str())
        );
        drop(conn);
        // Profile A's own workspace was not changed by any of it.
        assert!(is_on(&a.db.lock().unwrap(), &a_ws.id, LOCAL_ONLY).unwrap());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A project already on this machine takes a newer shared copy kept
    /// from a stricter workspace elsewhere: reading that copy makes the
    /// project's workspace here at least as strict as the copy says, so
    /// work that was local only there never lands where assistants or a
    /// remote provider can read it.
    #[test]
    fn a_newer_copy_of_a_project_already_here_tightens_its_workspace() {
        use crate::workspace_settings::{is_on, LOCAL_ONLY, MCP_ALLOWED};
        let root = scratch("newer-copy");
        let a = profile();
        let b = profile();
        let dir = {
            let conn = b.db.lock().unwrap();
            let ws = crate::workspaces::create(&conn, "Example Customer").unwrap();
            crate::workspace_settings::set(&conn, &ws.id, MCP_ALLOWED, Some("1")).unwrap();
            db::save_project_into(&conn, &stored("p-x", 7), None, Some(&ws.id)).unwrap();
            let dir = link_folder(&root, "kept", "p-x").unwrap();
            db::set_project_setting(
                &conn,
                "p-x",
                PROJECT_FOLDER_KEY,
                Some(&dir.display().to_string()),
            )
            .unwrap();
            dir
        };
        let b_ws = crate::workspaces::workspace_of(&b.db.lock().unwrap(), "p-x")
            .unwrap()
            .unwrap();
        keep_in(
            &b,
            "p-x",
            project("p-x", "Kept", 7),
            "a: 1\n",
            Over::default(),
        )
        .unwrap();
        {
            let conn = a.db.lock().unwrap();
            let ws = crate::workspaces::create(&conn, "Example Customer").unwrap();
            crate::workspace_settings::set(&conn, &ws.id, LOCAL_ONLY, Some("1")).unwrap();
            db::save_project_into(&conn, &stored("p-x", 7), None, Some(&ws.id)).unwrap();
            db::set_project_setting(
                &conn,
                "p-x",
                PROJECT_FOLDER_KEY,
                Some(&dir.display().to_string()),
            )
            .unwrap();
        }
        keep_in(&a, "p-x", project("p-x", "Kept", 9), "a: 2\n", knows(7)).unwrap();

        let read = read_kept_in(&b, "p-x").unwrap();
        assert!(
            read.text.contains("\"updatedAt\": 9"),
            "the newer copy is read"
        );
        assert_eq!(read.placed.workspace_id, b_ws);
        assert!(
            read.placed.made_local_only && read.placed.kept_assistants_out,
            "the page is told, so it can say so"
        );
        let conn = b.db.lock().unwrap();
        assert!(
            is_on(&conn, &b_ws, LOCAL_ONLY).unwrap(),
            "the copy was local only, so its workspace here is now"
        );
        assert!(
            !is_on(&conn, &b_ws, MCP_ALLOWED).unwrap(),
            "assistants were kept out there, so they are here"
        );
        drop(conn);
        // Read again, nothing more changes.
        let again = read_kept_in(&b, "p-x").unwrap();
        assert!(!again.placed.made_local_only && !again.placed.kept_assistants_out);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A copy kept before workspaces names none, and goes where the person
    /// puts it without changing that workspace; a copy that does not say
    /// its workspace let assistants in keeps them out of where it lands.
    #[test]
    fn a_copy_from_before_workspaces_goes_where_it_is_put() {
        use crate::workspace_settings::{is_on, MCP_ALLOWED};
        use crate::workspace_transfer::Target;
        let root = scratch("before-workspaces");
        let dir = root.join("old");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(PROJECT_FILE), project("p-old", "Old", 3)).unwrap();
        let b = profile();
        let open = {
            let conn = b.db.lock().unwrap();
            db::set_setting(&conn, SHARED_ROOT_KEY, Some(&root.display().to_string())).unwrap();
            let open = crate::workspaces::create(&conn, "Open Customer").unwrap();
            crate::workspace_settings::set(&conn, &open.id, MCP_ALLOWED, Some("1")).unwrap();
            open
        };
        let listed = list_shared(&root, &me(), 10).unwrap();
        assert_eq!(listed[0].workspace, None);
        let adopted = adopt_in(&b, &listed[0].folder, &Target::Existing(open.id.clone())).unwrap();
        assert!(!adopted.placed.made_local_only && !adopted.placed.kept_assistants_out);
        assert!(is_on(&b.db.lock().unwrap(), &open.id, MCP_ALLOWED).unwrap());
        // A project is open: only its own workspace may be chosen.
        *b.open_project.lock().unwrap() = Some("p-open".into());
        *b.open_workspace.lock().unwrap() = Some(crate::workspaces::UNASSIGNED.into());
        assert!(adopt_in(&b, &listed[0].folder, &Target::Existing(open.id.clone())).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Looks, each time the shared folder is touched on this thread,
    /// whether the database is free, until it is dropped. Gives the number
    /// of times the folder was touched and of those the database was held.
    struct Looking {
        touched: std::rc::Rc<std::cell::Cell<(usize, usize)>>,
    }

    impl Looking {
        fn at(state: &std::sync::Arc<AppState>) -> Self {
            let touched = std::rc::Rc::new(std::cell::Cell::new((0, 0)));
            let (count, state) = (touched.clone(), state.clone());
            AT_THE_FOLDER.with(|looking| {
                *looking.borrow_mut() = Some(Box::new(move || {
                    let (times, held) = count.get();
                    // On the thread that holds it, too, this says held.
                    let free = state.db.try_lock().is_ok();
                    count.set((times + 1, held + usize::from(!free)));
                }));
            });
            Self { touched }
        }

        /// Asserts the folder was touched, and never with the database
        /// held, and starts counting again.
        fn free_each_time(&self, what: &str) {
            let (times, held) = self.touched.replace((0, 0));
            assert!(times > 0, "{what}: the shared folder was not touched");
            assert_eq!(
                held, 0,
                "{what}: the database was held {held} of the {times} times the shared folder was touched"
            );
        }
    }

    impl Drop for Looking {
        fn drop(&mut self) {
            AT_THE_FOLDER.with(|looking| *looking.borrow_mut() = None);
        }
    }

    /// A shared folder with another project's folder already in it, and a
    /// profile that has it chosen and holds a project of its own, `p-x`.
    fn a_shared_folder(tag: &str) -> (PathBuf, std::sync::Arc<AppState>) {
        let root = scratch(tag);
        let others = root.join("another");
        std::fs::create_dir_all(&others).unwrap();
        std::fs::write(others.join(PROJECT_FILE), project("p-other", "Another", 1)).unwrap();
        let state = std::sync::Arc::new(profile());
        {
            let conn = state.db.lock().unwrap();
            db::set_setting(&conn, SHARED_ROOT_KEY, Some(&root.display().to_string())).unwrap();
            db::save_project_into(&conn, &stored("p-x", 7), None, None).unwrap();
        }
        (root, state)
    }

    /// The same, with `p-x` kept in the folder and its copy written there.
    fn a_kept_project(tag: &str) -> (PathBuf, PathBuf, std::sync::Arc<AppState>) {
        let (root, state) = a_shared_folder(tag);
        let dir = PathBuf::from(link_in(&state, "p-x", "kept").unwrap());
        keep_in(
            &state,
            "p-x",
            project("p-x", "Kept", 7),
            "a: 1\n",
            Over::default(),
        )
        .unwrap();
        (root, dir, state)
    }

    // The shared folder may be on a file server that has stopped answering.
    // Whatever a command does there, it does with the database free, so
    // that everything else that uses the database carries on meanwhile.

    /// Finding or making the project's folder, which looks into every
    /// folder that is there.
    #[test]
    fn keeping_a_project_in_the_folder_leaves_the_database_free_meanwhile() {
        let (root, state) = a_shared_folder("free-link");
        let looking = Looking::at(&state);
        let dir = PathBuf::from(link_in(&state, "p-x", "kept").unwrap());
        looking.free_each_time("keeping a project in the folder");
        assert_eq!(dir, root.join("kept"));
        assert!(dir.is_dir());
        assert_eq!(
            project_folder(&state.db.lock().unwrap(), "p-x").unwrap(),
            Some(dir),
            "the folder is remembered as the project's"
        );
        // Refused before the folder is looked at, as it was.
        assert!(link_in(&state, " ", "kept").is_err());
        assert!(link_in(&state, "p-x", "../out").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Reading the shared copy when a kept project is opened.
    #[test]
    fn reading_the_shared_copy_leaves_the_database_free_meanwhile() {
        let (root, _dir, state) = a_kept_project("free-read");
        let looking = Looking::at(&state);
        let read = read_kept_in(&state, "p-x").unwrap();
        looking.free_each_time("reading the shared copy");
        assert!(read.text.contains("\"updatedAt\": 7"), "{}", read.text);
        assert_eq!(read.placed.workspace_id, crate::workspaces::UNASSIGNED);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Bringing a project over from the folder onto another machine.
    #[test]
    fn bringing_a_project_over_leaves_the_database_free_meanwhile() {
        use crate::workspace_transfer::Target;
        let (root, dir, _kept_from) = a_kept_project("free-adopt");
        let state = std::sync::Arc::new(profile());
        let ws = {
            let conn = state.db.lock().unwrap();
            db::set_setting(&conn, SHARED_ROOT_KEY, Some(&root.display().to_string())).unwrap();
            crate::workspaces::create(&conn, "Example Customer").unwrap()
        };
        let looking = Looking::at(&state);
        let adopted = adopt_in(
            &state,
            &dir.display().to_string(),
            &Target::Existing(ws.id.clone()),
        )
        .unwrap();
        looking.free_each_time("bringing a project over from the folder");
        assert_eq!(adopted.placed.workspace_id, ws.id);
        assert!(
            adopted.text.contains("\"updatedAt\": 7"),
            "{}",
            adopted.text
        );
        let conn = state.db.lock().unwrap();
        assert_eq!(project_folder(&conn, "p-x").unwrap(), Some(dir));
        assert_eq!(
            seen_at(&conn, "p-x").unwrap(),
            Some(7),
            "what was brought over is what this machine has read"
        );
        drop(conn);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Stopping keeping a project there, which removes this machine's
    /// lock file. The project is kept nowhere from then on, the lock is
    /// gone and the files are left.
    #[test]
    fn stopping_keeping_a_project_leaves_the_database_free_meanwhile() {
        let (root, dir, state) = a_kept_project("free-unlink");
        assert!(keep_lock_in(&state, "p-x").unwrap().unwrap().mine);
        assert!(dir.join(LOCK_FILE).exists());
        let looking = Looking::at(&state);
        unlink_in(&state, "p-x").unwrap();
        looking.free_each_time("stopping keeping a project in the folder");
        assert!(
            !dir.join(LOCK_FILE).exists(),
            "this machine's lock is released"
        );
        assert!(dir.join(PROJECT_FILE).exists(), "the files are left");
        let conn = state.db.lock().unwrap();
        assert_eq!(project_folder(&conn, "p-x").unwrap(), None);
        assert_eq!(seen_at(&conn, "p-x").unwrap(), None);
        drop(conn);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Writing the copy, taking the lock and asking where the copy stands.
    #[test]
    fn writing_locking_and_asking_leave_the_database_free_meanwhile() {
        let (root, _dir, state) = a_kept_project("free-rest");
        let looking = Looking::at(&state);
        keep_in(&state, "p-x", project("p-x", "Kept", 8), "a: 2\n", knows(7)).unwrap();
        looking.free_each_time("writing the shared copy");
        assert!(keep_lock_in(&state, "p-x").unwrap().unwrap().mine);
        looking.free_each_time("taking the lock");
        assert_eq!(
            kept_status_in(&state, "p-x").unwrap().unwrap().updated_at,
            Some(8)
        );
        looking.free_each_time("asking where the shared copy stands");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Opening a kept project and bringing one over also hold the lock
    /// every project switch takes and the one forwarding waits on. The
    /// shared copy is read before either is taken, so a folder that has
    /// stopped answering does not stop projects being opened or records
    /// being forwarded.
    #[test]
    fn the_shared_copy_is_read_before_the_locks_a_project_switch_takes() {
        let source = include_str!("shared.rs");
        for (head, read) in [
            ("pub async fn read_kept_project(", "kept_copy("),
            ("pub async fn adopt_shared_project(", "copy_to_adopt("),
        ] {
            let body = &source[source.find(head).expect(head)..];
            let body = &body[..body.find("\n}\n").expect("the end of the command")];
            let read_at = body
                .find(read)
                .unwrap_or_else(|| panic!("{head} does not read with {read}"));
            for lock in ["local_only_switching()", "saving_local_only("] {
                let lock_at = body
                    .find(lock)
                    .unwrap_or_else(|| panic!("{head} does not take {lock}"));
                assert!(
                    read_at < lock_at,
                    "{head} takes {lock} before it has read the shared folder"
                );
            }
        }
    }

    /// A folder that never answers keeps one waiting thread and nothing
    /// else: with a single thread for every command, the next still runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_folder_that_never_answers_holds_up_no_other_command() {
        let (answer, silent) = std::sync::mpsc::channel::<()>();
        let hung = tokio::spawn(waiting(move || silent.recv().map_err(|e| e.to_string())));
        let next = tokio::spawn(async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            waiting(|| Ok(7)).await
        });
        let next = tokio::time::timeout(std::time::Duration::from_secs(20), next).await;
        // Let go first, so that a failure here is one and not a test that
        // never ends.
        answer.send(()).unwrap();
        assert_eq!(next.expect("the next command waited").unwrap(), Ok(7));
        assert_eq!(hung.await.unwrap(), Ok(()));
    }

    /// And every command that touches the folder goes that way.
    #[test]
    fn every_command_of_the_shared_folder_waits_on_a_thread_of_its_own() {
        let source = include_str!("shared.rs");
        let source = &source[..source.find("\nmod tests {").expect("the tests")];
        let mut seen = 0;
        for command in source.split("#[tauri::command").skip(1) {
            let body = &command[..command.find("\n}\n").expect("its end")];
            // This one only notes a stamp in the database.
            if body.contains("pub fn note_kept_seen(") {
                continue;
            }
            seen += 1;
            assert!(
                body.contains("pub async fn ") && body.contains("waiting(move ||"),
                "#[tauri::command{body}"
            );
        }
        assert_eq!(seen, 9);
    }

    /// What a write cut off by the window's closing left behind goes, and
    /// nothing else does.
    #[test]
    fn what_an_unfinished_write_left_is_removed() {
        let dir = scratch("parts");
        let this = file_safe(&Identity::here().machine);
        let hours = |n: u64| std::time::Duration::from_secs(n * 60 * 60);
        let file = |name: &str, age: std::time::Duration| {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - age)
                .unwrap();
        };
        let own = format!(".project.corelens.{this}-1.part");
        let own_yaml = format!(".project.yaml.{this}-1.part");
        let own_now = format!(".project.corelens.{this}-2.part");
        file(&own, hours(1));
        file(&own_yaml, hours(1));
        file(&own_now, std::time::Duration::ZERO);
        file(".project.corelens.desk-9-1.part", hours(1));
        file(".project.corelens.desk-8-1.part", hours(25));
        file(".project.corelens.part", hours(25));
        file(".somebody.elses.part", hours(25));
        file("project.corelens", hours(25));
        take_lock(&dir, &me(), 1_000).unwrap();
        assert_eq!(files(&dir), {
            let mut left = vec![
                ".project.corelens.desk-9-1.part".to_string(),
                own_now,
                ".somebody.elses.part".into(),
                "project.corelens".into(),
                LOCK_FILE.into(),
            ];
            left.sort();
            left
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Two computers of one name with one account name are two.
    #[test]
    fn two_computers_of_the_same_name_are_told_of_each_other() {
        let dir = scratch("same-name");
        let seat = |id: Option<&str>| Identity {
            engineer: "admin".into(),
            machine: "another computer".into(),
            computer: id.map(str::to_string),
        };
        let (first, second, third) = (seat(Some("aaaa")), seat(Some("bbbb")), seat(Some("cccc")));
        assert!(take_lock(&dir, &first, 1_000).unwrap().mine);
        let told = take_lock(&dir, &second, 2_000).unwrap();
        assert!(!told.mine, "the other's lock was taken for this one's own");
        assert_eq!(take_lock(&dir, &third, 2_500).unwrap().others.len(), 1);
        assert_eq!(take_lock(&dir, &first, 3_000).unwrap().others.len(), 2);
        // Closing here leaves the lock the other relies on.
        release_lock(&dir, &second).unwrap();
        release_lock(&dir, &third).unwrap();
        let left = take_lock(&dir, &first, 4_000).unwrap();
        assert!(left.mine && left.others.is_empty(), "{left:?}");
        // A lock from before the ids goes by the names, as it did.
        assert!(take_lock(&dir, &seat(None), 5_000).unwrap().mine);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_computers_id_is_made_once_and_kept() {
        let state = profile();
        let conn = state.db.lock().unwrap();
        let id = computer_id(&conn).unwrap();
        assert_eq!(id.len(), 32);
        assert_eq!(computer_id(&conn).unwrap(), id);
    }

    #[test]
    fn a_computers_name_is_the_first_its_system_gives() {
        let named = |said: &[Option<&str>]| {
            machine_named(
                said.iter()
                    .map(|s| s.map(str::to_string))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            named(&[None, None, Some("Sams-Laptop.local")]).as_deref(),
            Some("Sams-Laptop")
        );
        assert_eq!(
            named(&[Some(" "), Some("localhost"), Some("desk-9\n")]).as_deref(),
            Some("desk-9")
        );
        assert_eq!(named(&[None, Some("localhost")]), None);
        // The system's own call is one of those asked: a Mac application
        // has no variable that says it, and no file.
        let source = include_str!("shared.rs");
        let here = &source[source.find("pub fn here()").unwrap()..];
        assert!(here[..here.find("\n    }\n").unwrap()].contains("machine_name()"));
    }

    /// Who this is comes from the environment, and is never empty.
    #[test]
    fn an_identity_is_never_blank() {
        let id = Identity::here();
        assert!(!id.engineer.is_empty() && !id.machine.is_empty());
    }
}
