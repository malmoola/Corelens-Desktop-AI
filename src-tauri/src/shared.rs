//! Projects shared through a folder every engineer's machine can see — a
//! SharePoint library synced by OneDrive, a mapped drive, a Git checkout.
//!
//! Each kept project is its folder export, `project.corelens` with a
//! readable `project.yaml` beside it, written there after every local save
//! and read back before every open; the local database stays each machine's
//! working copy, because a database on a share has no safe locking. A
//! `project.lock` beside the files names who has the project open. It
//! informs rather than forbids: a second engineer is told who is in and that
//! the later save wins, and a lock nobody has refreshed for a few minutes is
//! treated as left behind by a session that is gone.
//!
//! The page never names the folder a save goes to. It is read here from the
//! project's own stored setting, so a message from the page can write into
//! the one folder somebody chose for that project, and nowhere else.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::AppState;
use crate::db;

pub const PROJECT_FILE: &str = "project.corelens";
pub const YAML_FILE: &str = "project.yaml";
pub const LOCK_FILE: &str = "project.lock";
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
}

impl Identity {
    pub fn here() -> Self {
        let engineer = ["USER", "USERNAME", "LOGNAME"]
            .iter()
            .find_map(|k| std::env::var(k).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "someone".into());
        let machine = ["COMPUTERNAME", "HOSTNAME"]
            .iter()
            .find_map(|k| std::env::var(k).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                std::fs::read_to_string("/etc/hostname")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "another computer".into());
        Self { engineer, machine }
    }
}

/// `project.lock` as it is written.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Lock {
    pub engineer: String,
    pub machine: String,
    pub since_ms: i64,
    pub seen_ms: i64,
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
}

impl Lock {
    fn view(&self, me: &Identity, now_ms: i64) -> LockView {
        LockView {
            engineer: self.engineer.clone(),
            machine: self.machine.clone(),
            since_ms: self.since_ms,
            seen_ms: self.seen_ms,
            mine: self.engineer == me.engineer && self.machine == me.machine,
            stale: now_ms - self.seen_ms > LOCK_STALE_MS,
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
    /// The `updatedAt` of a shared copy that was not the one this machine
    /// last saw, which this write replaced.
    pub overwrote: Option<i64>,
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

/// Written beside itself and renamed into place, so a sync client or a
/// crash never sees half a file.
fn write_whole(dir: &Path, file: &str, body: &str) -> Result<(), String> {
    let target = dir.join(file);
    let tmp = dir.join(format!(".{file}.part"));
    std::fs::write(&tmp, body).map_err(|e| format!("Could not write {}: {e}", target.display()))?;
    std::fs::rename(&tmp, &target).map_err(|e| format!("Could not write {}: {e}", target.display()))
}

/// Takes the lock when it is free, stale, or already this machine's, and
/// refreshes it; otherwise leaves the holder's in place and says whose it is.
pub fn take_lock(dir: &Path, me: &Identity, now_ms: i64) -> Result<LockView, String> {
    at_the_folder();
    if let Some(theirs) = read_lock(dir) {
        let view = theirs.view(me, now_ms);
        if !view.mine && !view.stale {
            return Ok(view);
        }
        let mine = Lock {
            engineer: me.engineer.clone(),
            machine: me.machine.clone(),
            since_ms: if view.mine { theirs.since_ms } else { now_ms },
            seen_ms: now_ms,
        };
        write_lock(dir, &mine)?;
        return Ok(mine.view(me, now_ms));
    }
    let mine = Lock {
        engineer: me.engineer.clone(),
        machine: me.machine.clone(),
        since_ms: now_ms,
        seen_ms: now_ms,
    };
    write_lock(dir, &mine)?;
    Ok(mine.view(me, now_ms))
}

/// Removes the lock when it is this machine's; somebody else's is left.
pub fn release_lock(dir: &Path, me: &Identity) -> Result<(), String> {
    at_the_folder();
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

/// Where a kept project's folder stands.
pub fn kept_status(dir: &Path, me: &Identity, now_ms: i64) -> KeptStatus {
    at_the_folder();
    let file = dir.join(PROJECT_FILE);
    let updated_at = read_capped(&file)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .map(|v| meta_updated_at(&v));
    KeptStatus {
        folder: dir.display().to_string(),
        exists: updated_at.is_some(),
        updated_at,
        seen_at: None,
        lock: read_lock(dir).map(|l| l.view(me, now_ms)),
    }
}

/// The shared copy's `project.corelens`, as text for the page to open.
pub fn read_kept(dir: &Path) -> Result<String, String> {
    at_the_folder();
    read_capped(&dir.join(PROJECT_FILE))
}

/// Writes the shared copy, takes or refreshes the lock, and says whether
/// a copy other than the one this machine last read or wrote
/// (`known_updated_at`) was replaced: somebody else's save since. Other,
/// not later: a colleague's clock may be behind this one.
pub fn write_kept(
    dir: &Path,
    json: &str,
    yaml: &str,
    me: &Identity,
    now_ms: i64,
    known_updated_at: Option<i64>,
) -> Result<Written, String> {
    at_the_folder();
    if !dir.is_absolute() {
        return Err(format!("{} is not a folder that exists.", dir.display()));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let before = kept_status(dir, me, now_ms);
    let overwrote = match (before.updated_at, known_updated_at) {
        (Some(theirs), Some(known)) if theirs != known => Some(theirs),
        _ => None,
    };
    write_whole(dir, PROJECT_FILE, json)?;
    write_whole(dir, YAML_FILE, yaml)?;
    let lock = take_lock(dir, me, now_ms).ok();
    Ok(Written {
        folder: dir.display().to_string(),
        overwrote,
        lock,
    })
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

/// The stamp of a project as it is written to the folder, read without
/// building the rest of it.
pub fn stamp_of(json: &str) -> Option<i64> {
    #[derive(serde::Deserialize)]
    struct Meta {
        #[serde(rename = "updatedAt")]
        updated_at: i64,
    }
    #[derive(serde::Deserialize)]
    struct Project {
        meta: Meta,
    }
    serde_json::from_str::<Project>(json)
        .ok()
        .map(|p| p.meta.updated_at)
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

/// Every project in the shared folder; none when no folder is chosen.
#[tauri::command(async)]
pub fn list_shared_projects(state: State<'_, AppState>) -> Result<Vec<SharedEntry>, String> {
    let root = {
        let conn = state.db.lock().map_err(db_err)?;
        shared_root(&conn)?
    };
    match root {
        Some(root) => list_shared(&root, &Identity::here(), now_ms()),
        None => Ok(Vec::new()),
    }
}

/// Keeps a project in `<shared>/<name>` from now on: the folder is made
/// and remembered as the project's. The page writes the files with
/// `keep_project` next.
#[tauri::command(async)]
pub fn link_project_folder(
    state: State<'_, AppState>,
    project_id: String,
    name: String,
) -> Result<String, String> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    link_in(&state, &project_id, &name)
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
#[tauri::command(async)]
pub fn unlink_project_folder(state: State<'_, AppState>, project_id: String) -> Result<(), String> {
    unlink_in(&state, &project_id)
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
#[tauri::command(async)]
pub fn adopt_shared_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder: String,
    workspace_id: Option<String>,
    new_name: Option<String>,
) -> Result<Adopted, String> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    let target = crate::workspace_transfer::Target::from_args(workspace_id, new_name)?;
    // Read before anything is held: the folder may be on a share that has
    // stopped answering, and what follows is held from every project that
    // is opened or moved and from forwarding.
    let copy = copy_to_adopt(&state, &folder)?;
    let _switching = crate::mcp::local_only_switching();
    let before = crate::mcp::Scope::now(&state);
    let adopted = crate::mcp::forward::saving_local_only(|| adopt_copy(&state, copy, &target))?;
    let after = crate::mcp::Scope::now(&state);
    crate::mcp::local_only_followed(&app, crate::mcp::Cause::Workspace, &before, &after);
    Ok(adopted)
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
#[tauri::command(async)]
pub fn kept_project_status(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Option<KeptStatus>, String> {
    kept_status_in(&state, &project_id)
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
#[tauri::command(async)]
pub fn read_kept_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<KeptCopy, String> {
    // Read before anything is held: the folder may be on a share that has
    // stopped answering, and what follows is held from every project that
    // is opened or moved and from forwarding.
    let copy = kept_copy(&state, &project_id);
    let _switching = crate::mcp::local_only_switching();
    let before = crate::mcp::Scope::now(&state);
    let read = crate::mcp::forward::saving_local_only(|| {
        copy.and_then(|copy| place_kept(&state, &project_id, copy))
    });
    let after = crate::mcp::Scope::now(&state);
    crate::mcp::local_only_followed(&app, crate::mcp::Cause::Workspace, &before, &after);
    read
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
/// for it, never one the page names.
#[tauri::command(async)]
pub fn keep_project(
    state: State<'_, AppState>,
    project_id: String,
    json: String,
    yaml: String,
    known_updated_at: Option<i64>,
) -> Result<Written, String> {
    crate::licence::permit(&state, crate::licence::Action::Save)?;
    keep_in(&state, &project_id, json, &yaml, known_updated_at)
}

/// [`keep_project`].
pub(crate) fn keep_in(
    state: &AppState,
    project_id: &str,
    json: String,
    yaml: &str,
    known_updated_at: Option<i64>,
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
    let json = crate::workspace_transfer::stamped(&json, stamp.as_ref())?;
    let written = write_kept(
        &dir,
        &json,
        yaml,
        &Identity::here(),
        now_ms(),
        known_updated_at,
    )?;
    // What was written is what this machine last saw of the folder.
    if let Some(stamp) = stamp_of(&json) {
        let conn = state.db.lock().map_err(db_err)?;
        note_seen(&conn, &project_id, Some(stamp))?;
    }
    Ok(written)
}

/// Takes or refreshes this machine's lock on a kept project; says whose
/// it is when it is somebody else's.
#[tauri::command(async)]
pub fn keep_project_lock(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Option<LockView>, String> {
    keep_lock_in(&state, &project_id)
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
#[tauri::command(async)]
pub fn release_project_lock(state: State<'_, AppState>, project_id: String) -> Result<(), String> {
    let dir = {
        let conn = state.db.lock().map_err(db_err)?;
        project_folder(&conn, &project_id)?
    };
    match dir {
        Some(dir) if dir.is_dir() => release_lock(&dir, &Identity::here()),
        _ => Ok(()),
    }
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
        }
    }

    fn other() -> Identity {
        Identity {
            engineer: "alex".into(),
            machine: "desk-7".into(),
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

    /// A write puts both files in place, takes the lock, and says when
    /// it replaced a copy newer than the one this machine last saw.
    #[test]
    fn a_write_keeps_both_files_and_names_what_it_overwrote() {
        let dir = scratch("write").join("kept");
        let first = write_kept(
            &dir,
            &project("p-1", "Kept", 100),
            "a: 1\n",
            &me(),
            1_000,
            None,
        )
        .unwrap();
        assert_eq!(first.overwrote, None);
        assert!(first.lock.as_ref().unwrap().mine);
        assert_eq!(
            std::fs::read_to_string(dir.join(YAML_FILE)).unwrap(),
            "a: 1\n"
        );
        assert!(!dir.join(format!(".{PROJECT_FILE}.part")).exists());
        let status = kept_status(&dir, &me(), 1_000);
        assert_eq!((status.exists, status.updated_at), (true, Some(100)));
        // Somebody else saved 200 while this machine last saw 100.
        std::fs::write(dir.join(PROJECT_FILE), project("p-1", "Kept", 200)).unwrap();
        let second = write_kept(
            &dir,
            &project("p-1", "Kept", 300),
            "a: 3\n",
            &me(),
            2_000,
            Some(100),
        )
        .unwrap();
        assert_eq!(second.overwrote, Some(200), "the newer copy it replaced");
        // Seen up to date: nothing overwritten.
        let third = write_kept(
            &dir,
            &project("p-1", "Kept", 400),
            "a: 4\n",
            &me(),
            3_000,
            Some(300),
        )
        .unwrap();
        assert_eq!(third.overwrote, None);
        assert_eq!(read_kept(&dir).unwrap(), project("p-1", "Kept", 400));
        // A colleague whose clock is behind saved since: by its stamp
        // theirs is the older copy, and it is still one this machine never
        // read, replaced. It is said like any other.
        std::fs::write(dir.join(PROJECT_FILE), project("p-1", "Kept", 350)).unwrap();
        let fourth = write_kept(
            &dir,
            &project("p-1", "Kept", 500),
            "a: 5\n",
            &me(),
            4_000,
            Some(400),
        )
        .unwrap();
        assert_eq!(
            fourth.overwrote,
            Some(350),
            "a copy this machine never read was replaced without a word"
        );
        assert!(write_kept(Path::new("relative/kept"), "{}", "", &me(), 0, None).is_err());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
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
        // The stamp of a project as it is written, read without the rest.
        assert_eq!(stamp_of(&project("p-a", "A", 77)), Some(77));
        assert_eq!(stamp_of("not a project"), None);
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
        keep_in(&a, "p-x", page_json, "a: 1\n", None).unwrap();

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
        keep_in(&b, "p-x", project("p-x", "Kept", 7), "a: 1\n", None).unwrap();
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
        keep_in(&a, "p-x", project("p-x", "Kept", 9), "a: 2\n", Some(7)).unwrap();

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
        keep_in(&state, "p-x", project("p-x", "Kept", 7), "a: 1\n", None).unwrap();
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
        keep_in(&state, "p-x", project("p-x", "Kept", 8), "a: 2\n", Some(7)).unwrap();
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
            ("pub fn read_kept_project(", "kept_copy("),
            ("pub fn adopt_shared_project(", "copy_to_adopt("),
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

    /// Who this is comes from the environment, and is never empty.
    #[test]
    fn an_identity_is_never_blank() {
        let id = Identity::here();
        assert!(!id.engineer.is_empty() && !id.machine.is_empty());
    }
}
