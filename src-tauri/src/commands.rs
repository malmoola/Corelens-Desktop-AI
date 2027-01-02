//! The complete IPC surface. Every command is narrow and typed; there is no
//! generic exec, no shell plugin, and no path passed through from JavaScript
//! except through the dialog plugin's user-chosen file handles.

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use corelens_probe::engine::{run_once, EngineEvent, SessionState};
use corelens_probe::sweep::{
    pace_events, parse_sweepable_cidr, sweep_many, SweepEvent, SweepOptions, MAX_SWEEP_HOSTS,
    PROGRESS_EVERY,
};
use corelens_probe::{run_traceroute_until, Engine, ProbeConfig, ProbeResult, TracerouteResult};
use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::db::{self, EventRow, ProjectMeta, ProjectPackage};

pub struct AppState {
    pub engine: Arc<Engine>,
    pub db: Mutex<Connection>,
    pub session_id: Mutex<Option<String>>,
    pub project_id: Mutex<Option<String>>,
    /// The crawl, the backup and the sweep that are running, one of
    /// each at most. Three separate slots because they are three different
    /// jobs and stopping one must not stop the others — and the validation
    /// engine's Stop must not touch any of them.
    pub jobs: Arc<crate::jobs::Jobs>,
    /// The unlocked vault key, for as long as the app is running. Never
    /// written anywhere, and zeroed when it is dropped.
    pub vault_key: Mutex<Option<corelens_discover::vault::VaultKey>>,
    /// How often each kind of network job may start.
    pub limiter: crate::ratelimit::RateLimiter,
    /// The interactive SSH sessions the window has open. Belongs to
    /// the window, never to a project — nothing here is ever written down.
    pub sessions: std::sync::Arc<crate::terminal::Sessions>,
    /// Where a native dialog pointed, by token, until it is written
    /// to once. The page never names a path to write; it names a token.
    pub export_targets: ExportTargets,
    /// The project the window has open, told by the page when it opens
    /// or closes one. Every secret is opened against it.
    pub open_project: Mutex<Option<String>>,
    /// The workspace the open project is in, kept with it.
    pub open_workspace: Mutex<Option<String>>,
    /// Where the ledger's signing key is kept, sealed with the vault key.
    pub ledger_keys: crate::mcp::ledger_sign::SigningKeys,
    /// The licence state, worked out from the licence file and the trial's
    /// markers and held only here; every gated action asks it.
    pub licence: Arc<crate::licence::Licensing>,
    /// The assertions an assistant drafted and the engineer has neither
    /// added nor discarded; the window's alone.
    pub drafts: crate::intent::Drafts,
}

/// The project the window has open, as the vault checks against it.
pub fn open_project(state: &AppState) -> Option<String> {
    state
        .open_project
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .filter(|p| !p.is_empty())
}

/// The workspace of the project the window has open; none on the start
/// screen.
pub fn open_workspace(state: &AppState) -> Option<String> {
    state.open_workspace.lock().ok().and_then(|g| g.clone())
}

/// Refuses a project that is not the one the window has open.
///
/// Every command that reads or writes one project's data — its events, its
/// crawl and collection runs, its backups, its settings — is handed the
/// project by the page. The page is ours, but a run that started in one
/// project can finish after another is opened, and its follow-up call then
/// names the first project from inside the second. This is where that stops:
/// while a project is open, only that project's data is reachable.
///
/// With none open — the start screen, which lists the projects themselves —
/// nothing is refused here; saved logins and host keys have their own,
/// stricter rule and are not reachable from there at all.
pub fn not_another_project(state: &AppState, project_id: &str) -> CmdResult<()> {
    match open_project(state) {
        Some(open) if open != project_id.trim() => {
            Err("That belongs to a project other than the one that is open.".into())
        }
        _ => Ok(()),
    }
}

/// `work` on a thread of its own, for a command that takes its time.
///
/// A command written as a plain function runs on one of the few threads
/// every other command and every session shares. One that reads whole runs
/// and builds their graphs keeps its thread for seconds, and as many of
/// them as there are threads leave nothing to run a Stop on. On a system
/// that keeps freed memory with the process, what the work had is given
/// back when it ends.
pub async fn aside<T: Send + 'static>(
    app: tauri::AppHandle,
    work: impl FnOnce(&tauri::AppHandle, &AppState) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let out = work(&app, &state);
        crate::memory::give_back();
        out
    })
    .await
    .map_err(|_| "That stopped because of a fault inside the application.".to_string())?
}

/// Counts every change of the open project. A job notes it when it starts.
static PROJECT_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The count now, for a job to keep.
pub fn project_epoch() -> u64 {
    PROJECT_EPOCH.load(std::sync::atomic::Ordering::SeqCst)
}

/// Tells the page about a job's progress or result — unless the window has
/// moved to another project since the job began (`epoch`). A crawl, a
/// collection or a backup started in one project names that customer's
/// devices in everything it reports; once the project is closed there is
/// nobody on the page those reports are for, and the next project must not
/// be shown them.
pub fn emit_in<S: serde::Serialize + Clone>(
    app: &tauri::AppHandle,
    epoch: u64,
    event: &str,
    payload: S,
) {
    use tauri::Emitter;
    if project_epoch() == epoch {
        let _ = app.emit(event, payload);
    }
}

/// The page says which project is open, or that none is.
///
/// A change of project ends every job still running — a crawl, a
/// collection, a backup, a sweep, a Diagnose run, a chat turn: each belongs
/// to the project it was started in, and from here on reports to nobody.
///
/// Local only follows the workspace opened: where it turns on or off, the
/// `--mcp` proxy's marker is rewritten, the bridge stopped or started
/// again, and the change written to the audit log once.
#[tauri::command(async)]
pub fn set_open_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> CmdResult<()> {
    use tauri::Manager;
    let _switching = crate::mcp::local_only_switching();
    let before = crate::mcp::Scope::now(&state);
    let mut left: Vec<String> = Vec::new();
    open_in(&state, project_id, || {
        if let Some(hub) = app.try_state::<crate::diagnose::DiagnoseHub>() {
            hub.cancel_all();
        }
        left = crate::ai::stop_all(&app);
    })?;
    // Written once the open project is settled, not while it is changed.
    let ai = app.try_state::<crate::ai::AiState>();
    crate::ai::note_left(&state, ai.as_ref().map(|a| a.inner()), &left);
    let after = crate::mcp::Scope::now(&state);
    crate::mcp::local_only_followed(&app, crate::mcp::Cause::Opened, &before, &after);
    Ok(())
}

/// Records which project is open, and its workspace. A change of project
/// ends every job of the one before; `ended` ends what lives outside this
/// state (a Diagnose run, a chat turn).
pub(crate) fn open_in(
    state: &AppState,
    project_id: Option<String>,
    ended: impl FnOnce(),
) -> CmdResult<()> {
    let next = project_id.filter(|p| !p.trim().is_empty());
    // Read before the open project is locked, so the two locks are never
    // taken in the other order.
    let workspace = match &next {
        Some(p) => crate::workspaces::workspace_of(&*state.db.lock().map_err(db_err)?, p)
            .map_err(db_err)?,
        None => None,
    };
    let mut open = state.open_project.lock().map_err(db_err)?;
    if *open != next {
        PROJECT_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        for job in state.jobs.list() {
            state.jobs.cancel_id(job.id);
        }
        // What a device answered for a comparison is the closed project's.
        crate::live_compare::forget_all();
        ended();
    }
    *open = next;
    *state.open_workspace.lock().map_err(db_err)? = workspace;
    Ok(())
}

/// What a page that has just started is told of the window it starts in.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct OpenNow {
    /// The project this window has open, if it has one.
    pub project: Option<String>,
}

/// Which project this window has open, asked by a page as it starts.
///
/// The application starts with none. A page that starts and is told of one
/// is a page started again in a window that was already at work (its web
/// content process ended and the page was loaded afresh), and it opens that
/// project rather than leaving the person on the start screen.
///
/// Off the main thread: it waits for the lock a change of project holds
/// while that change ends the jobs of the project before.
#[tauri::command(async)]
pub fn get_open_project(state: State<'_, AppState>) -> OpenNow {
    open_now(&state)
}

pub(crate) fn open_now(state: &AppState) -> OpenNow {
    OpenNow {
        project: open_project(state),
    }
}

#[cfg(test)]
mod open_now_tests {
    use super::*;

    /// A page that starts is told the project last opened in this window,
    /// and none before one is opened or after it is closed.
    #[test]
    fn a_starting_page_is_told_the_project_the_window_has_open() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        open_in(&state, None, || {}).unwrap();
        assert_eq!(open_now(&state), OpenNow { project: None });
        open_in(&state, Some("p1".into()), || {}).unwrap();
        assert_eq!(
            open_now(&state),
            OpenNow {
                project: Some("p1".into())
            }
        );
        // Asking changes nothing: no job is ended and the project stays open.
        let epoch = project_epoch();
        assert_eq!(open_now(&state).project.as_deref(), Some("p1"));
        assert_eq!(project_epoch(), epoch);
        assert_eq!(
            serde_json::to_value(open_now(&state)).unwrap(),
            serde_json::json!({ "project": "p1" })
        );
        open_in(&state, None, || {}).unwrap();
        assert_eq!(open_now(&state), OpenNow { project: None });
    }
}

/// The paths a save or folder dialog returned, each spent by one
/// write. A page that could send any path could write anywhere on the
/// machine; a page that can only send back a token can write only where a
/// person just pointed, and only once.
#[derive(Default)]
pub struct ExportTargets {
    paths: Mutex<std::collections::HashMap<String, std::path::PathBuf>>,
}

impl ExportTargets {
    /// Keeps a path the dialog returned and hands back the token for it.
    pub fn keep(&self, path: std::path::PathBuf) -> String {
        let token = Uuid::new_v4().to_string();
        if let Ok(mut m) = self.paths.lock() {
            m.insert(token.clone(), path);
        }
        token
    }

    /// The path behind a token, once. A second use, or a token nobody was
    /// given, is refused.
    pub fn take(&self, token: &str) -> Result<std::path::PathBuf, String> {
        self.paths
            .lock()
            .map_err(|e| e.to_string())?
            .remove(token)
            .ok_or_else(|| {
                "That save location is not one a dialog chose, or it was already written to."
                    .to_string()
            })
    }
}

/// Where an export goes. `folder` is the project's chosen export
/// folder, if any; with one, the file goes straight there without a dialog
/// (a standing answer to "where should this go"); without one, the native
/// save dialog is shown here, in Rust, and the page never sees the path
/// except to tell the person where the file went.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTarget {
    pub token: String,
    pub path: String,
}

#[tauri::command(async)]
pub fn pick_export_target(
    app: AppHandle,
    state: State<'_, AppState>,
    filename: String,
    folder: Option<String>,
) -> CmdResult<Option<ExportTarget>> {
    use tauri_plugin_dialog::DialogExt;
    let name = std::path::Path::new(filename.trim())
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .filter(|f| !f.is_empty())
        .ok_or("An export needs a file name.")?;
    let path = match folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        Some(dir) => std::path::PathBuf::from(dir).join(&name),
        None => {
            let ext = std::path::Path::new(&name)
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut dialog = app.dialog().file().set_file_name(&name);
            if !ext.is_empty() {
                dialog = dialog.add_filter(ext.to_uppercase(), &[ext.as_str()]);
            }
            match dialog.blocking_save_file() {
                Some(picked) => picked.into_path().map_err(|e| e.to_string())?,
                None => return Ok(None),
            }
        }
    };
    let shown = path.to_string_lossy().into_owned();
    Ok(Some(ExportTarget {
        token: state.export_targets.keep(path),
        path: shown,
    }))
}

/// The folder a project folder is written into — the chosen export
/// folder, or the one a native folder dialog returns. With `only_path`
/// the folder is only chosen, for files each written through their own
/// target: no token is kept, and the one handed back is empty.
#[tauri::command(async)]
pub fn pick_export_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    folder: Option<String>,
    only_path: Option<bool>,
) -> CmdResult<Option<ExportTarget>> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    use tauri_plugin_dialog::DialogExt;
    let path = match folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        Some(dir) => std::path::PathBuf::from(dir),
        None => match app.dialog().file().blocking_pick_folder() {
            Some(picked) => picked.into_path().map_err(|e| e.to_string())?,
            None => return Ok(None),
        },
    };
    let shown = path.to_string_lossy().into_owned();
    let token = if only_path.unwrap_or(false) {
        String::new()
    } else {
        state.export_targets.keep(path)
    };
    Ok(Some(ExportTarget { token, path: shown }))
}

type CmdResult<T> = Result<T, String>;

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

// ---------------------------------------------------------------- projects

#[tauri::command(async)]
pub fn list_projects(state: State<'_, AppState>) -> CmdResult<Vec<ProjectMeta>> {
    let conn = state.db.lock().map_err(db_err)?;
    db::list_projects(&conn).map_err(db_err)
}

/// Saves a project. With `known_updated_at`, the stamp of the copy the
/// window last read or wrote, the save is made only over that copy; when
/// something else has saved since, nothing is written and the stamp of
/// what is stored comes back for the page to say so.
///
/// `workspace_id` is where a project this save makes goes; with none, it
/// goes into Unassigned. A project already stored stays where it is.
///
/// `lean` is the document when the page sent it with each long string once
/// (see [`crate::lean`]); the package's own document is then empty and this
/// one, whole again, is what is stored.
#[tauri::command(async)]
pub fn save_project(
    state: State<'_, AppState>,
    mut package: ProjectPackage,
    known_updated_at: Option<i64>,
    workspace_id: Option<String>,
    lean: Option<crate::lean::LeanDocument>,
) -> CmdResult<Option<i64>> {
    crate::licence::permit(&state, crate::licence::Action::Save)?;
    // A document whose pictures repeat is sent with each once, and made
    // whole here, before the database is held.
    package.document = crate::lean::document_to_store(package.document, lean)?;
    let conn = state.db.lock().map_err(db_err)?;
    let workspace = workspace_id
        .as_deref()
        .map(str::trim)
        .filter(|w| !w.is_empty());
    if let Some(w) = workspace {
        if !crate::workspaces::exists(&conn, w).map_err(db_err)? {
            return Err("That workspace no longer exists.".into());
        }
    }
    db::save_project_into(&conn, &package, known_updated_at, workspace).map_err(db_err)
}

#[tauri::command(async)]
pub fn load_project(state: State<'_, AppState>, id: String) -> CmdResult<Option<ProjectPackage>> {
    let conn = state.db.lock().map_err(db_err)?;
    db::load_project(&conn, &id).map_err(db_err)
}

/// Deletes a project, and its files with it: a deleted project leaves no
/// customer's device output behind. Its chain of the ledger keeps its
/// records with their content erased, and the application's chain records
/// the deletion; both are then signed, or owed a signature while the vault
/// is locked. Refused while a change of the project is still open, which
/// would write its records again after they were erased.
#[tauri::command(async)]
pub fn delete_project(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    delete_project_in(&state, &db::data_dir(), &id)
}

/// [`delete_project`], with the data folder its files are in.
pub(crate) fn delete_project_in(
    state: &AppState,
    data: &std::path::Path,
    id: &str,
) -> CmdResult<()> {
    {
        let conn = state.db.lock().map_err(db_err)?;
        crate::mcp::changes::store::refuse_delete(&conn, id)?;
        crate::workspaces::remove_project_everywhere(&conn, data, id).map_err(db_err)?;
    }
    sign_deleted(state, &[id.to_string()]);
    Ok(())
}

/// Signs the chains of deleted projects and the application's chain that
/// holds their tombstones. Takes the vault and then the database, neither
/// held here.
fn sign_deleted(state: &AppState, projects: &[String]) {
    for p in projects {
        crate::mcp::ledger_sign::checkpoint_logged(
            state,
            &crate::mcp::ledger::project_chain(p),
            "project deleted",
        );
    }
    if !projects.is_empty() {
        crate::mcp::ledger_sign::checkpoint_logged(
            state,
            crate::mcp::ledger::APP_CHAIN,
            "project deleted",
        );
    }
}

#[tauri::command(async)]
pub fn set_project_archived(
    state: State<'_, AppState>,
    id: String,
    archived: bool,
) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    db::set_archived(&conn, &id, archived).map_err(db_err)
}

// -------------------------------------------------------- project folders
// This machine's arrangement of the project screen. Stored beside the
// projects, never inside a document or a package.

#[tauri::command(async)]
pub fn list_project_folders(state: State<'_, AppState>) -> CmdResult<db::FolderTree> {
    let conn = state.db.lock().map_err(db_err)?;
    db::list_folders(&conn).map_err(db_err)
}

#[tauri::command(async)]
pub fn create_project_folder(
    state: State<'_, AppState>,
    name: String,
    parent_id: Option<String>,
) -> CmdResult<db::ProjectFolder> {
    let conn = state.db.lock().map_err(db_err)?;
    db::create_folder(&conn, &name, parent_id.as_deref())
}

#[tauri::command(async)]
pub fn rename_project_folder(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    db::rename_folder(&conn, &id, &name)
}

#[tauri::command(async)]
pub fn move_project_folder(
    state: State<'_, AppState>,
    id: String,
    parent_id: Option<String>,
) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    db::move_folder(&conn, &id, parent_id.as_deref())
}

#[tauri::command(async)]
pub fn delete_project_folder(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    db::delete_folder(&conn, &id)
}

// ------------------------------------------------------------- workspaces
// A customer's workspace owns its projects; see workspaces.rs.

#[tauri::command(async)]
pub fn list_workspaces(state: State<'_, AppState>) -> CmdResult<crate::workspaces::WorkspaceTree> {
    let conn = state.db.lock().map_err(db_err)?;
    crate::workspaces::list(&conn).map_err(db_err)
}

#[tauri::command(async)]
pub fn create_workspace(
    state: State<'_, AppState>,
    name: String,
) -> CmdResult<crate::workspaces::Workspace> {
    let conn = state.db.lock().map_err(db_err)?;
    crate::workspaces::create(&conn, &name)
}

#[tauri::command(async)]
pub fn rename_workspace(state: State<'_, AppState>, id: String, name: String) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    crate::workspaces::rename(&conn, &id, &name)
}

/// Deletes a workspace with every project in it. Refused while one of
/// them is open: the window would go on working in a project that is gone.
#[tauri::command(async)]
pub fn delete_workspace(state: State<'_, AppState>, id: String) -> CmdResult<usize> {
    let projects = {
        let conn = state.db.lock().map_err(db_err)?;
        if open_workspace(&state).as_deref() == Some(id.as_str()) {
            return Err("A project in that workspace is open. Close it first.".into());
        }
        crate::workspaces::delete(&conn, &db::data_dir(), &id)?
    };
    sign_deleted(&state, &projects);
    if projects.is_empty() {
        // Bodies on the application's chain naming the workspace may have
        // been erased even where it held no project.
        crate::mcp::ledger_sign::checkpoint_logged(
            &state,
            crate::mcp::ledger::APP_CHAIN,
            "workspace deleted",
        );
    }
    Ok(projects.len())
}

/// One workspace's settings: its local-only switch, whether a connected
/// assistant may use it, its documents folder. Kept apart from
/// `get_settings`; see workspace_settings.rs.
#[tauri::command(async)]
pub fn get_workspace_settings(
    state: State<'_, AppState>,
    workspace_id: String,
) -> CmdResult<std::collections::HashMap<String, String>> {
    crate::workspace_settings::get_for(&state, &workspace_id)
}

/// Stores one of a workspace's settings, or clears it when `value` is
/// absent or empty, and returns them all. Only the keys in
/// `WORKSPACE_KEYS` are accepted; this computer's settings are never
/// written from here.
///
/// The open project's workspace's local-only switch takes effect at once,
/// as this computer's does.
#[tauri::command(async)]
pub fn set_workspace_setting(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    key: String,
    value: Option<String>,
) -> CmdResult<std::collections::HashMap<String, String>> {
    let _switching = crate::mcp::local_only_switching();
    let before = crate::mcp::Scope::now(&state);
    let out = crate::mcp::forward::saving_local_only(|| {
        crate::workspace_settings::set_for(&state, &workspace_id, &key, value.as_deref())
    })?;
    let after = crate::mcp::Scope::now(&state);
    crate::mcp::local_only_followed(&app, crate::mcp::Cause::Workspace, &before, &after);
    Ok(out)
}

/// Moves a project to another workspace. The open one takes that
/// workspace's settings with it, local only among them.
#[tauri::command(async)]
pub fn move_project_to_workspace(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    workspace_id: String,
) -> CmdResult<()> {
    let _switching = crate::mcp::local_only_switching();
    let before = crate::mcp::Scope::now(&state);
    crate::mcp::forward::saving_local_only(|| move_in(&state, &id, workspace_id))?;
    let after = crate::mcp::Scope::now(&state);
    crate::mcp::local_only_followed(&app, crate::mcp::Cause::Moved, &before, &after);
    Ok(())
}

/// The move itself, and the open workspace with it.
pub(crate) fn move_in(state: &AppState, id: &str, workspace_id: String) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    crate::workspaces::move_project(&conn, id, &workspace_id)?;
    if open_project(state).as_deref() == Some(id) {
        *state.open_workspace.lock().map_err(db_err)? = Some(workspace_id);
    }
    Ok(())
}

#[tauri::command(async)]
pub fn move_project_to_folder(
    state: State<'_, AppState>,
    id: String,
    folder_id: Option<String>,
) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    db::move_project(&conn, &id, folder_id.as_deref())
}

// ------------------------------------------------------------------ probes

/// One-off test. Runs exactly once and registers no schedule, so `Test Now`
/// can never leave background monitoring behind (test case 12).
#[tauri::command]
pub async fn test_probe_now(
    state: State<'_, AppState>,
    config: ProbeConfig,
) -> CmdResult<ProbeResult> {
    crate::licence::permit(&state, crate::licence::Action::Check)?;
    state.limiter.allow(crate::ratelimit::Job::ProbeTest)?;
    Ok(run_once(&config).await)
}

/// On-demand diagnostic: the current path to a target, once — not a
/// scheduled probe, and nothing is written to the event log. Useful mid-drill
/// when something is not reaching the backup site and the question is where
/// it is actually going, not whether it is up.
#[tauri::command]
pub async fn traceroute_now(
    state: State<'_, AppState>,
    target: String,
) -> CmdResult<TracerouteResult> {
    crate::licence::permit(&state, crate::licence::Action::Check)?;
    state.limiter.allow(crate::ratelimit::Job::Traceroute)?;
    // A job, so its Stop ends it and keeps the hops found by then.
    let ticket = state.jobs.start(crate::jobs::Kind::TraceHere)?;
    let token = ticket.token();
    ticket
        .progress()
        .set(format!("Tracing to {}", target.trim()), 0, None);
    run_traceroute_until(&target, 30_000, async move { token.cancelled().await }).await
}

/// Open a hyperlink on a device or note in the OS's own browser.
/// There is no shell/HTTP plugin in this app by design (see
/// `capabilities/default.json`), so this is the one narrow, explicit door:
/// http(s) only, checked here rather than trusted from the frontend, since a
/// link can arrive inside an imported or shared project file.
#[tauri::command]
pub fn open_external_url(url: String) -> CmdResult<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("only http:// and https:// links can be opened".into());
    }
    open::that(&url).map_err(|e| {
        crate::applog::warn("open", &format!("a link was not opened: {e}"));
        not_opened_words(What::Link, &url)
    })
}

/// What the system was asked to open.
#[derive(Clone, Copy)]
enum What {
    Link,
    Folder,
    File,
}

/// Why something is not on the screen, in one sentence that says where it
/// is, so it can be opened by hand; the system's own words go to the log.
fn not_opened_words(what: What, at: &str) -> String {
    match what {
        What::Link => {
            format!("This computer has no browser Corelens could open. The address is {at}")
        }
        What::Folder => {
            format!("This computer has no file manager Corelens could open. The folder is {at}")
        }
        What::File => {
            format!("This computer has no program Corelens could open it with. The file is {at}")
        }
    }
}

/// The kinds of file a device attachment may open as. Documents,
/// pictures, drawings and text — never anything the system would run, because
/// a path can arrive inside an imported project file.
///
/// The legacy Office formats (`.doc`, `.xls`, `.ppt`) and `.rtf` are
/// not here, because they carry macros behind a prompt people click through;
/// nor is `.zip`, because an archive can hold anything. The OOXML forms without
/// a macro suffix (`.docx`, `.xlsx`, `.pptx`) stay.
const ATTACHMENT_KINDS: &[&str] = &[
    "pdf", "txt", "log", "cfg", "conf", "md", "csv", "json", "xml", "yaml", "yml", "png", "jpg",
    "jpeg", "gif", "svg", "webp", "bmp", "docx", "xlsx", "pptx", "odt", "ods", "odp", "vsd",
    "vsdx", "drawio", "pcap", "pcapng",
];

/// Whether a path may be opened as a device attachment: absolute, an existing
/// file, of a document kind. Returns why not.
pub fn attachment_problem(path: &std::path::Path) -> Option<String> {
    if !path.is_absolute() {
        return Some("An attachment needs a full path.".into());
    }
    if !path.is_file() {
        return Some(format!("{} is not there any more.", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ATTACHMENT_KINDS.contains(&ext.as_str()) {
        return Some(format!(
            "A .{ext} file is not opened from here; use Show in folder."
        ));
    }
    None
}

/// The folder to open so that `path` can be seen in it: the folder itself
/// when it is a plain one, and otherwise the folder it is in.
///
/// A folder whose name has an extension is shown in its parent. On a Mac
/// such a folder is an application or another bundle, and the system opens
/// one by running it; a real folder named like `v1.2` is shown in its
/// parent too, which is still where it is.
fn folder_to_show(path: &std::path::Path) -> Option<std::path::PathBuf> {
    if path.is_dir() && path.extension().is_none() {
        Some(path.to_path_buf())
    } else {
        path.parent().map(|x| x.to_path_buf())
    }
}

/// The computer a path leads to over the network: `\\server\share` in any
/// spelling Windows takes, its `\\?\UNC\` and `\\.\` forms, and the
/// folder where a Mac or Linux mounts what is named in it. None for a path
/// of this computer, a mapped drive among them.
fn on_the_network(path: &str) -> Option<String> {
    let path = path.trim().replace('\\', "/");
    let named = |rest: &str| {
        let host = rest.trim_start_matches('/').split('/').next();
        host.unwrap_or("").to_string()
    };
    // A path that is not from the root may still climb to it.
    let on_a_drive = path.as_bytes().get(1) == Some(&b':');
    let from_root = !path.starts_with("//")
        && !on_a_drive
        && (path.starts_with('/') || path.split('/').any(|step| step == ".."));
    if from_root {
        // Asked at every step and not of where they all lead: the system
        // takes them one at a time, so a path that enters another computer
        // and climbs out again has reached it, and a link there decides
        // what the steps up are counted from.
        let mut steps: Vec<&str> = Vec::new();
        for step in path.split('/').filter(|s| !s.is_empty() && *s != ".") {
            if step == ".." {
                steps.pop();
                continue;
            }
            steps.push(step);
            // Where a Mac has its data volume, whose folders are the root's own.
            let at = match steps.as_slice() {
                [s, v, d, rest @ ..]
                    if s.eq_ignore_ascii_case("system")
                        && v.eq_ignore_ascii_case("volumes")
                        && d.eq_ignore_ascii_case("data") =>
                {
                    rest
                }
                all => all,
            };
            if let [net, host] = at {
                if net.eq_ignore_ascii_case("net") {
                    return Some((*host).to_string());
                }
            }
        }
    }
    let rest = path
        .strip_prefix("//")
        // Written as a path of the system's own namespace, one slash and two.
        .or_else(|| path.strip_prefix("/??/").map(|_| &path[1..]))?;
    let Some(device) = ["?/", "./", "??/"]
        .iter()
        .find_map(|p| rest.strip_prefix(p))
    else {
        return Some(named(rest));
    };
    // In the system's own namespace a step up can leave the drive it begins
    // on, for a share among others: such a path is never this computer's.
    let climbs = |step: &str| !step.is_empty() && step.trim_end_matches(['.', ' ']).is_empty();
    if device.split('/').any(climbs) {
        let mut rest = device.split('/').filter(|s| !s.is_empty() && !climbs(s));
        let host = match rest.clone().position(|s| s.eq_ignore_ascii_case("unc")) {
            Some(at) => rest.nth(at + 1),
            None => rest.next(),
        };
        return Some(host.unwrap_or(device).to_string());
    }
    let bytes = device.as_bytes();
    // `\\?\C:\…`, a long path of this computer.
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":/" {
        return None;
    }
    let first = device.split('/').next().unwrap_or("");
    Some(if first.eq_ignore_ascii_case("unc") {
        named(&device[first.len()..])
    } else {
        named(device)
    })
}

/// Opens a device attachment, or shows the folder it is in. Showing
/// the folder never opens the file itself.
///
/// A path on the network is not touched until the person has said yes:
/// looking whether it is there is enough for the system to offer that
/// computer the person's own login. Without `network` it answers with the
/// computer's name, for the window to ask about.
#[tauri::command]
pub fn open_attachment(path: String, reveal: bool, network: bool) -> CmdResult<Option<String>> {
    if let Some(server) = on_the_network(&path).filter(|_| !network) {
        return Ok(Some(server));
    }
    open_attached(path, reveal).map(|()| None)
}

fn open_attached(path: String, reveal: bool) -> CmdResult<()> {
    let p = std::path::PathBuf::from(path.trim());
    if reveal {
        if !p.is_absolute() || !p.exists() {
            return Err(format!("{} is not there any more.", p.display()));
        }
        let folder = folder_to_show(&p).ok_or("That file has no folder.")?;
        return open::that(&folder).map_err(|e| {
            crate::applog::warn("open", &format!("a folder was not shown: {e}"));
            not_opened_words(What::Folder, &folder.display().to_string())
        });
    }
    if let Some(why) = attachment_problem(&p) {
        return Err(why);
    }
    open::that(&p).map_err(|e| {
        crate::applog::warn("open", &format!("an attachment was not opened: {e}"));
        not_opened_words(What::File, &p.display().to_string())
    })
}

// ------------------------------------------------------------- validation

#[derive(Serialize, Clone)]
pub struct SessionInfo {
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub state: SessionState,
    pub probe_count: usize,
}

#[tauri::command]
pub async fn start_validation(
    state: State<'_, AppState>,
    project_id: String,
    operator: String,
    probes: Vec<ProbeConfig>,
) -> CmdResult<SessionInfo> {
    crate::licence::permit(&state, crate::licence::Action::Check)?;
    not_another_project(&state, &project_id)?;
    state.limiter.allow(crate::ratelimit::Job::Validation)?;
    // Switching projects always stops the prior session first.
    stop_internal(&state).await?;

    let session_id = Uuid::new_v4().to_string();
    {
        let conn = state.db.lock().map_err(db_err)?;
        db::open_session(&conn, &session_id, &project_id, &operator).map_err(db_err)?;
    }

    let count = state
        .engine
        .start(session_id.clone(), project_id.clone(), probes)
        .await?;

    *state.session_id.lock().map_err(db_err)? = Some(session_id.clone());
    *state.project_id.lock().map_err(db_err)? = Some(project_id.clone());

    Ok(SessionInfo {
        session_id: Some(session_id),
        project_id: Some(project_id),
        state: SessionState::Running,
        probe_count: count,
    })
}

/// Bring a running session's targets in line with the document.
/// Adding a check while validation runs starts probing it within one
/// interval; deleting one stops its probe; nothing restarts. With no session
/// running this quietly does nothing — the next start carries the change.
#[tauri::command]
pub async fn update_validation(
    state: State<'_, AppState>,
    probes: Vec<ProbeConfig>,
) -> CmdResult<SessionInfo> {
    crate::licence::permit(&state, crate::licence::Action::Check)?;
    let sid = state.session_id.lock().map_err(db_err)?.clone();
    let pid = state.project_id.lock().map_err(db_err)?.clone();
    let (Some(sid), Some(pid)) = (sid, pid) else {
        return Ok(SessionInfo {
            session_id: None,
            project_id: None,
            state: SessionState::Stopped,
            probe_count: 0,
        });
    };
    let count = state.engine.update(probes).await?;
    Ok(SessionInfo {
        session_id: Some(sid),
        project_id: Some(pid),
        state: SessionState::Running,
        probe_count: count,
    })
}

#[tauri::command]
pub async fn stop_validation(state: State<'_, AppState>) -> CmdResult<SessionInfo> {
    stop_internal(&state).await?;
    Ok(SessionInfo {
        session_id: None,
        project_id: None,
        state: SessionState::Stopped,
        probe_count: 0,
    })
}

async fn stop_internal(state: &State<'_, AppState>) -> CmdResult<()> {
    state.engine.stop().await;
    let sid = state.session_id.lock().map_err(db_err)?.take();
    *state.project_id.lock().map_err(db_err)? = None;
    if let Some(sid) = sid {
        let conn = state.db.lock().map_err(db_err)?;
        db::close_session(&conn, &sid).map_err(db_err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn session_status(state: State<'_, AppState>) -> CmdResult<SessionInfo> {
    let engine_state = state.engine.session_state().await;
    let snapshot = state.engine.snapshot().await;
    let project_id = state.engine.active_project().await;
    // Every await happens above. A std::sync::MutexGuard is !Send, so taking
    // this lock inside the struct literal below would hold it across the
    // `active_project().await` and make the whole future !Send, which Tauri
    // rejects. Bind it after the last await instead.
    let session_id = state.session_id.lock().map_err(db_err)?.clone();
    Ok(SessionInfo {
        session_id,
        project_id,
        state: engine_state,
        probe_count: snapshot.len(),
    })
}

// ------------------------------------------------------------------ events

#[tauri::command(async)]
pub fn list_events(
    state: State<'_, AppState>,
    project_id: String,
    limit: Option<i64>,
) -> CmdResult<Vec<EventRow>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    db::list_events(&conn, &project_id, limit.unwrap_or(2000)).map_err(db_err)
}

/// The frontend records the object *name* alongside the transition, because the
/// engine only knows ids.
#[tauri::command(async)]
pub fn record_event(state: State<'_, AppState>, event: EventRow) -> CmdResult<()> {
    crate::commands::not_another_project(&state, &event.project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    db::insert_event(&conn, &event).map_err(db_err)?;
    // The table is capped per project, the way samples are per probe.
    db::prune_events(&conn, &event.project_id).map_err(db_err)?;
    Ok(())
}

#[tauri::command(async)]
pub fn app_info() -> CmdResult<serde_json::Value> {
    Ok(serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "dataDir": db::data_dir().to_string_lossy(),
        "schemaVersion": db::SCHEMA_VERSION,
        "documentVersion": db::DOCUMENT_VERSION,
        // The operating system, by Rust's name for it: the page says things
        // only one platform needs saying, such as the Mac's local network
        // permission.
        "os": std::env::consts::OS,
    }))
}

/// Forward engine events to the webview. Runs for the life of the process.
///
/// Every result is kept for the history sparklines on the way. The results
/// that arrive close together are written in one transaction, so the
/// database lock is taken and the disk synced once for the batch and not
/// once for each; the window is then sent each event of the batch, one by
/// one and in the order the engine gave them.
pub fn pump_events(app: AppHandle, mut rx: tokio::sync::mpsc::UnboundedReceiver<EngineEvent>) {
    tauri::async_runtime::spawn(async move {
        let mut batch = Vec::new();
        let mut pruning = crate::samples::Pruning::default();
        while crate::samples::next_batch(&mut rx, &mut batch).await {
            if crate::samples::any(&batch) {
                use tauri::Manager;
                let state = app.state::<AppState>();
                let guard = state.db.lock();
                if let Ok(conn) = guard {
                    let _ = crate::samples::keep(&conn, &batch, &mut pruning);
                }
            }
            for event in batch.drain(..) {
                let _ = app.emit("corelens://engine", &event);
            }
        }
    });
}

/// A project's validation sessions, newest first.
#[tauri::command(async)]
pub fn list_sessions(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<db::SessionRow>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::list_sessions(&conn, &project_id).map_err(|e| e.to_string())
}

/// What each probe did in one session.
#[tauri::command(async)]
pub fn session_summary(
    state: State<'_, AppState>,
    session_id: String,
) -> CmdResult<Vec<db::ProbeSummary>> {
    {
        let conn = state.db.lock().map_err(db_err)?;
        let owner: Option<String> = conn
            .query_row(
                "SELECT project_id FROM validation_sessions WHERE id = ?1",
                [&session_id],
                |r| r.get(0),
            )
            .ok();
        if let Some(owner) = owner {
            not_another_project(&state, &owner)?;
        }
    }
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::session_summary(&conn, &session_id).map_err(|e| e.to_string())
}

/// The crawls a project has kept, so two can be compared. Since
/// A run is written by the crawl itself, device by device, so there is
/// no command to save one — see `discovery::start_crawl`.
#[tauri::command(async)]
pub fn list_crawl_runs(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<db::CrawlRunRow>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::list_crawl_runs(&conn, &project_id).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn crawl_run_result(
    state: State<'_, AppState>,
    id: String,
    project_id: String,
) -> CmdResult<serde_json::Value> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::crawl_run_result(&conn, &id, &project_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That crawl is no longer kept.".into())
}

/// A probe's recorded results since `since_ms`, oldest first.
#[tauri::command(async)]
pub fn probe_history(
    state: State<'_, AppState>,
    probe_id: String,
    project_id: String,
    since_ms: i64,
    limit: Option<i64>,
) -> CmdResult<Vec<db::SampleRow>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::samples_for(
        &conn,
        &probe_id,
        &project_id,
        since_ms,
        limit.unwrap_or(2_000).clamp(1, 20_000),
    )
    .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------- icons

/// Index a user-chosen folder of SVGs as an icon library.
///
/// The artwork stays on disk in the user's own directory; nothing is
/// bundled or committed. Returns sanitised SVG source plus the list of files
/// that were skipped and why, so the palette can say what it could not read
/// rather than quietly showing fewer icons.
///
/// A job, because a folder of stencils converts through LibreOffice
/// and that takes minutes; the header shows the count and Stop ends it.
/// What each Visio, EMF and WMF file converted to is kept in the data
/// folder, so the next start converts only the files that are new or
/// changed.
#[tauri::command(async)]
pub fn list_icon_library(
    state: State<'_, AppState>,
    dir: String,
) -> CmdResult<crate::icons::IconLibrary> {
    let ticket = state.jobs.start(crate::jobs::Kind::IconScan)?;
    let token = ticket.token();
    let progress = ticket.progress();
    crate::icons::scan_cached(
        &dir,
        &[],
        &|phase, done, total| progress.set(phase, done, total),
        &|| token.is_cancelled(),
        &db::data_dir().join(crate::stencil_cache::FOLDER),
    )
}

/// The diagram as a PDF. The frontend renders the drawing to SVG —
/// one function, the same one the screen and the SVG export use — and this
/// turns it into a vector PDF the operator can attach to a change record.
#[tauri::command(async)]
pub fn diagram_pdf(state: State<'_, AppState>, svg: String) -> CmdResult<Vec<u8>> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    crate::pdf::svg_to_pdf(&svg)
}

/// Every page asked for, as one PDF.
#[tauri::command(async)]
pub fn diagram_pdf_pages(state: State<'_, AppState>, svgs: Vec<String>) -> CmdResult<Vec<u8>> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    crate::pdf::svgs_to_pdf(&svgs)
}

/// The diagram as a Visio drawing. Shapes and connectors, not a
/// picture: a colleague without Corelens can open it and move things.
#[tauri::command(async)]
pub fn diagram_vsdx(
    state: State<'_, AppState>,
    drawing: crate::visio::VisioDrawing,
) -> CmdResult<Vec<u8>> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    crate::visio::to_vsdx(&drawing)
}

/// Where the bundled stencils live. In dev that is the repo's `stencils/`.
fn stencil_dir(app: &AppHandle) -> CmdResult<String> {
    use tauri::path::BaseDirectory;
    use tauri::Manager;
    let dir = app
        .path()
        .resolve("stencils", BaseDirectory::Resource)
        .map_err(|e| format!("no bundled stencils: {e}"))?;
    dir.to_str()
        .map(str::to_string)
        .ok_or_else(|| "resource path is not unicode".to_string())
}

/// The setting holding the packs the operator has removed.
const REMOVED_PACKS: &str = "removedStencilPacks";

/// Which packs to behave as though are not installed.
///
/// Kept in settings rather than inferred from the disk, because removing a
/// pack has to work on an install whose files cannot be deleted. A read-only
/// install is the normal case, not an exotic one.
fn removed_packs(state: &State<'_, AppState>) -> Vec<String> {
    let Ok(db) = state.db.lock() else {
        return Vec::new();
    };
    let Ok(settings) = crate::db::all_settings(&db) else {
        return Vec::new();
    };
    settings
        .get(REMOVED_PACKS)
        .and_then(|v| serde_json::from_str::<Vec<String>>(v).ok())
        .unwrap_or_default()
}

/// The stencils bundled as a Tauri resource, indexed with the same scan as a
/// user's own folder, minus any pack the operator has removed. Ships empty:
/// vendor packs are no longer bundled and a test
/// keeps it that way.
#[tauri::command(async)]
pub fn list_bundled_icons(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<crate::icons::IconLibrary> {
    crate::icons::scan_excluding(&stencil_dir(&app)?, &removed_packs(&state))
}

/// The bundled stencil packs — none ship — each an
/// immediate subdirectory of the same resource
/// `list_bundled_icons` scans.
#[tauri::command(async)]
pub fn list_stencil_packs(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<Vec<crate::icons::StencilPack>> {
    crate::icons::list_packs_excluding(&stencil_dir(&app)?, &removed_packs(&state))
}

/// Removes one bundled stencil pack (fixed).
///
/// Two things happen, and only one of them can fail. The pack is recorded as
/// removed, which is what makes its shapes disappear and is the part that
/// matters; then its files are deleted to free the space,
/// which cannot happen on a read-only install. The result says which, so the
/// interface can stop claiming space was freed when it was not.
#[tauri::command(async)]
pub fn remove_stencil_pack(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> CmdResult<crate::icons::PackRemoval> {
    let mut removed = removed_packs(&state);
    // Asked for again — the files were already deleted, or never could be.
    // Nothing to do on disk, and not an error: it is gone either way.
    let outcome = if removed.iter().any(|p| p == &name) {
        crate::icons::PackRemoval {
            deleted: false,
            reason: None,
        }
    } else {
        let outcome = crate::icons::remove_pack(&stencil_dir(&app)?, &name)?;
        removed.push(name);
        outcome
    };
    let json = serde_json::to_string(&removed).map_err(|e| e.to_string())?;
    let db = state.db.lock().map_err(|e| e.to_string())?;
    crate::db::set_setting(&db, REMOVED_PACKS, Some(&json)).map_err(|e| e.to_string())?;
    Ok(outcome)
}

// ------------------------------------------------------------------ exports

/// Writes an export where a dialog pointed.
///
/// This is the only way anything in the webview can write to disk: there is no
/// filesystem plugin, and the page cannot name a path at all — it
/// names the token `pick_export_target` gave it, which is spent by this write.
///
/// Bytes arrive base64-encoded because one of the five exports (PNG) is binary
/// and the other four are text. Encoding them all the same way keeps this to a
/// single command rather than a text one and a binary one.
#[tauri::command(async)]
pub fn save_export(
    state: State<'_, AppState>,
    token: String,
    contents_b64: String,
) -> CmdResult<()> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let path = state.export_targets.take(&token)?;
    write_export(&path, &contents_b64)
}

fn write_export(path: &std::path::Path, contents_b64: &str) -> CmdResult<()> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(contents_b64.as_bytes())
        .map_err(|e| format!("Export could not be encoded: {e}"))?;
    std::fs::write(path, bytes).map_err(|e| format!("Could not write {}: {e}", path.display()))
}

/// Reads a project package the user picked in the open dialog.
///
/// The counterpart to `save_export`, and the only way the webview can read a
/// file: it cannot name a path on its own, only pass back one chosen in a
/// native dialog.
///
/// Import used an `<input type="file">` instead, which is how it came to be
/// unusable on Linux — WebKitGTK turns the `accept` list into a filter that
/// matches nothing when the extension has no registered MIME type, so the
/// dialog showed an empty folder and Open stayed greyed out.
/// Reads a Visio drawing as a topology.
///
/// A `.vsdx` is far larger than a Corelens project — the sample drawings run
/// to several MB of embedded artwork — so this gets its own, bigger limit
/// rather than borrowing the one below, which exists to reject a file that is
/// obviously not a project.
/// A draw.io drawing, read into the same preview a Visio one gets.
#[tauri::command(async)]
pub fn import_drawio(path: String) -> CmdResult<corelens_formats::visio_import::VisioImport> {
    const MAX: u64 = 64 * 1024 * 1024;
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("Could not read {path}: {e}"))?
        .len();
    if size > MAX {
        return Err(format!(
            "{path} is {} MB, which is larger than any drawing this can read.",
            size / (1024 * 1024)
        ));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Could not read {path}: {e}"))?;
    corelens_formats::drawio_import::import_drawio(&text)
}

#[tauri::command(async)]
pub fn import_visio(path: String) -> CmdResult<corelens_formats::visio_import::VisioImport> {
    const MAX: u64 = 128 * 1024 * 1024;
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("Could not read {path}: {e}"))?
        .len();
    if size > MAX {
        return Err(format!(
            "{path} is {} MB, which is larger than any drawing this can read.",
            size / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("Could not read {path}: {e}"))?;
    corelens_formats::visio_import::import_vsdx(&bytes)
}

/// Where the isolation frame sends a message it refused. Nothing the
/// page asked for runs; the call fails with why.
#[tauri::command]
pub fn ipc_refused(command: String, reason: String) -> CmdResult<()> {
    crate::applog::warn("ipc", &format!("refused a call to {command}: {reason}"));
    Err(format!(
        "{command} was refused before it reached Corelens: {reason}."
    ))
}

/// A project as a folder — `project.corelens` and `project.yaml` —
/// inside `folder/name`, for version control. The name becomes one folder, so
/// anything that would climb out of the chosen folder is refused. Each file is
/// written beside itself and renamed into place, so a crash never leaves half
/// a project in a repository. Returns the folder written.
pub fn write_project_folder(folder: &str, name: &str, json: &str, yaml: &str) -> CmdResult<String> {
    let base = std::path::Path::new(folder);
    if !base.is_absolute() || !base.is_dir() {
        return Err(format!("{folder} is not a folder that exists."));
    }
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err("The project folder needs a plain name.".into());
    }
    let dir = base.join(name);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    for (file, body) in [("project.corelens", json), ("project.yaml", yaml)] {
        let target = dir.join(file);
        let tmp = dir.join(format!(".{file}.part"));
        std::fs::write(&tmp, body)
            .map_err(|e| format!("Could not write {}: {e}", target.display()))?;
        std::fs::rename(&tmp, &target)
            .map_err(|e| format!("Could not write {}: {e}", target.display()))?;
    }
    Ok(dir.display().to_string())
}

#[tauri::command]
pub fn save_project_folder(
    state: State<'_, AppState>,
    token: String,
    name: String,
    json: String,
    yaml: String,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    // The folder is the one a dialog returned, spent by this write.
    let folder = state.export_targets.take(&token)?;
    write_project_folder(&folder.to_string_lossy(), &name, &json, &yaml)
}

/// One project of a bulk export: a package (`yaml` none), written as
/// `<name>.corelens`, or a folder for version control (`yaml` given),
/// written as `<name>/project.corelens` and `<name>/project.yaml`.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BulkProject {
    pub name: String,
    pub json: String,
    pub yaml: Option<String>,
}

/// Writes several projects into one folder a dialog gave, none over a file
/// or folder already there: a name taken gets `-2`, `-3`... Returns where
/// each went, in order. Every name is checked before anything is written.
pub fn write_projects(
    folder: &std::path::Path,
    projects: &[BulkProject],
) -> CmdResult<Vec<String>> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(format!("{} is not a folder that exists.", folder.display()));
    }
    let plain = |n: &str| {
        let n = n.trim();
        !(n.is_empty() || n == "." || n == ".." || n.contains(['/', '\\', '\0']))
    };
    if let Some(bad) = projects.iter().find(|p| !plain(&p.name)) {
        return Err(format!(
            "{:?} is not a plain name for a project's file.",
            bad.name
        ));
    }
    let mut taken = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for p in projects {
        let entry = |n: &str| {
            if p.yaml.is_some() {
                n.to_string()
            } else {
                format!("{n}.corelens")
            }
        };
        let base = p.name.trim();
        let mut name = base.to_string();
        let mut k = 1;
        while taken.contains(&entry(&name).to_lowercase()) || folder.join(entry(&name)).exists() {
            k += 1;
            name = format!("{base}-{k}");
        }
        taken.insert(entry(&name).to_lowercase());
        match &p.yaml {
            Some(yaml) => out.push(write_project_folder(
                &folder.to_string_lossy(),
                &name,
                &p.json,
                yaml,
            )?),
            None => {
                let target = folder.join(entry(&name));
                let tmp = folder.join(format!(".{}.part", entry(&name)));
                std::fs::write(&tmp, &p.json)
                    .map_err(|e| format!("Could not write {}: {e}", target.display()))?;
                std::fs::rename(&tmp, &target)
                    .map_err(|e| format!("Could not write {}: {e}", target.display()))?;
                out.push(target.display().to_string());
            }
        }
    }
    Ok(out)
}

/// [`write_projects`] into the folder a dialog returned, spent by this write.
#[tauri::command(async)]
pub fn save_projects(
    state: State<'_, AppState>,
    token: String,
    projects: Vec<BulkProject>,
) -> CmdResult<Vec<String>> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let folder = state.export_targets.take(&token)?;
    write_projects(&folder, &projects)
}

/// Every sheet of an Excel workbook the user chose, as rows of text.
#[tauri::command(async)]
pub fn read_spreadsheet(path: String) -> CmdResult<Vec<crate::spreadsheet::Sheet>> {
    const MAX: u64 = 64 * 1024 * 1024;
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("Could not read {path}: {e}"))?
        .len();
    if size > MAX {
        return Err(format!(
            "{path} is {} MB, which is more than an inventory workbook should be.",
            size / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("Could not read {path}: {e}"))?;
    crate::spreadsheet::read_xlsx(&bytes)
}

#[tauri::command(async)]
pub fn read_import(path: String) -> CmdResult<String> {
    const MAX: u64 = 64 * 1024 * 1024;
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("Could not read {path}: {e}"))?
        .len();
    if size > MAX {
        return Err(format!(
            "{path} is {} MB. A Corelens project is not that large, so this is not one.",
            size / (1024 * 1024)
        ));
    }
    std::fs::read_to_string(&path).map_err(|e| format!("Could not read {path}: {e}"))
}

#[cfg(test)]
mod export_tests {

    /// Several projects go into one folder: packages as files, version
    /// control as folders, a name already there or used twice never
    /// overwritten, and a name that is a path refused before anything is
    /// written.
    #[test]
    fn several_projects_are_written_into_one_folder_and_none_over_another() {
        use super::{write_projects, BulkProject};
        let base = std::env::temp_dir().join(format!("cv-bulk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("core.corelens"), "older").unwrap();
        let p = |name: &str, yaml: Option<&str>| BulkProject {
            name: name.into(),
            json: format!("{{\"name\":\"{name}\"}}"),
            yaml: yaml.map(String::from),
        };
        let wrote = write_projects(
            &base,
            &[
                p("core", None),
                p("core", None),
                p("lab", Some("name: lab\n")),
                p("lab", Some("name: lab\n")),
            ],
        )
        .unwrap();
        let names: Vec<String> = wrote
            .iter()
            .map(|w| {
                std::path::Path::new(w)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            names,
            ["core-2.corelens", "core-3.corelens", "lab", "lab-2"]
        );
        assert_eq!(
            std::fs::read_to_string(base.join("core.corelens")).unwrap(),
            "older"
        );
        assert!(
            base.join("lab-2/project.yaml").is_file()
                && base.join("lab/project.corelens").is_file()
        );
        let before = std::fs::read_dir(&base).unwrap().count();
        assert!(write_projects(&base, &[p("fine", None), p("../out", None)]).is_err());
        assert_eq!(
            std::fs::read_dir(&base).unwrap().count(),
            before,
            "nothing written"
        );
        assert!(write_projects(std::path::Path::new("relative"), &[p("x", None)]).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The folder a project is kept in is where its files are written on
    /// every save. It is set by keeping the project in the company folder,
    /// which makes the folder; a page that could store it as a setting
    /// could have those files written wherever it named.
    /// Showing the folder never opens the thing itself. A folder with an
    /// extension is, on a Mac, an application or another bundle, and the
    /// system opens one by running it: a path to `Something.app` in a
    /// project from somebody else was launched by Show in folder.
    /// A computer with no file manager answers with its launcher's exit
    /// status, which is nothing to put before a person: the sentence says
    /// what could not be opened and where it is.
    #[test]
    fn a_thing_the_system_could_not_open_is_said_in_words() {
        for what in [super::What::Link, super::What::Folder, super::What::File] {
            let words = super::not_opened_words(what, "/tmp/example-exports");
            assert!(words.ends_with(" is /tmp/example-exports"), "{words}");
            assert!(words.starts_with("This computer has no "), "{words}");
        }
    }

    #[test]
    fn showing_a_folder_never_opens_what_the_path_names() {
        let base = std::env::temp_dir().join(format!("cv-reveal-{}", std::process::id()));
        let (bundle, plain, file) = (
            base.join("Tool.app"),
            base.join("Site survey"),
            base.join("Site survey").join("notes.txt"),
        );
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::write(&file, "x").unwrap();
        assert_eq!(
            super::folder_to_show(&bundle).as_deref(),
            Some(base.as_path()),
            "a bundle is shown in its folder, not opened"
        );
        assert_eq!(
            super::folder_to_show(&plain).as_deref(),
            Some(plain.as_path()),
            "a plain folder is the folder to show"
        );
        assert_eq!(
            super::folder_to_show(&file).as_deref(),
            Some(plain.as_path())
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_page_cannot_name_the_folder_a_project_is_kept_in() {
        assert!(!super::SETTABLE.contains(&"projectFolder"));
        assert!(!super::SETTABLE.contains(&crate::shared::PROJECT_SEEN_KEY));
        for kept in [
            "sharedProjectsFolder",
            "backupFolder",
            "exportFolder",
            "scanSeed",
        ] {
            assert!(super::SETTABLE.contains(&kept), "{kept}");
        }
    }

    /// The install markers are this computer's, so the page can write them
    /// with no project open.
    #[test]
    fn the_install_markers_are_machine_settings_the_page_may_write() {
        for key in [
            crate::db::WELCOME_SEEN_KEY,
            crate::db::LAST_SEEN_VERSION_KEY,
        ] {
            assert!(super::SETTABLE.contains(&key), "{key}");
            assert!(!crate::db::is_project_key(key), "{key}");
        }
    }

    /// Every choice the Discover form makes about how a run logs in is
    /// one the page may write, and each is kept with the project it was
    /// made for.
    #[test]
    fn how_a_run_logs_in_is_remembered_with_its_project() {
        for key in [
            "scanLoginKinds",
            "scanEngine",
            "scanTransport",
            "scanHopThrough",
            "scanSecondFactor",
            "scanForbidOlderSsh",
            "scanPace",
            "scanMaxDevices",
            "scanLegacySsh",
            "scanJumpServer",
            "scanApiCredentialId",
            "scanOsHint",
            "scanRole",
            "scanLightOnly",
            "scanFmcHost",
        ] {
            assert!(super::SETTABLE.contains(&key), "{key}");
            assert!(crate::db::is_project_key(key), "{key}");
        }
    }

    /// The ping sweep's form and the terminal's recent addresses are the
    /// page's to write and belong to the project they were typed in.
    #[test]
    fn the_sweep_form_and_the_recent_addresses_are_kept_with_their_project() {
        for key in ["sweepSubnets", "sweepOptions", "sshRecentAddresses"] {
            assert!(super::SETTABLE.contains(&key), "{key}");
            assert!(crate::db::is_project_key(key), "{key}");
        }
    }

    #[test]
    fn what_each_imported_icon_stands_for_is_kept_for_the_computer() {
        assert!(super::SETTABLE.contains(&"iconClasses"));
        assert!(!crate::db::is_project_key("iconClasses"));
    }

    #[test]
    fn the_welcome_is_remembered_for_the_computer_not_a_project() {
        assert!(super::SETTABLE.contains(&"welcomeSeen"));
        assert!(!crate::db::is_project_key("welcomeSeen"));
    }

    /// A project folder is written whole, and a name cannot climb out.
    #[test]
    fn a_project_folder_is_written_inside_the_chosen_folder_only() {
        let base = std::env::temp_dir().join(format!("cv-folder-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let dir =
            super::write_project_folder(base.to_str().unwrap(), "lab-network", "{}\n", "a: 1\n")
                .unwrap();
        assert_eq!(
            std::fs::read_to_string(std::path::Path::new(&dir).join("project.corelens")).unwrap(),
            "{}\n"
        );
        assert_eq!(
            std::fs::read_to_string(std::path::Path::new(&dir).join("project.yaml")).unwrap(),
            "a: 1\n"
        );
        assert!(!std::path::Path::new(&dir)
            .join(".project.yaml.part")
            .exists());
        for bad in ["..", "../escape", "a/b", "", "."] {
            assert!(
                super::write_project_folder(base.to_str().unwrap(), bad, "{}", "").is_err(),
                "{bad:?}"
            );
        }
        assert!(super::write_project_folder("relative/path", "x", "{}", "").is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Only existing documents open; anything runnable, relative or
    /// missing is refused.
    #[test]
    fn attachments_open_only_documents_that_exist() {
        let dir = std::env::temp_dir().join(format!("cv-attach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("rack-photo.PNG");
        let script = dir.join("setup.sh");
        std::fs::write(&doc, b"x").unwrap();
        std::fs::write(&script, b"x").unwrap();
        assert_eq!(super::attachment_problem(&doc), None);
        assert!(super::attachment_problem(&script)
            .unwrap()
            .contains(".sh file is not opened"));
        // What carries a macro, or anything at all, is not opened.
        for legacy in [
            "rack.xls",
            "notes.doc",
            "deck.ppt",
            "memo.rtf",
            "bundle.zip",
            "sheet.xlsm",
            "form.docm",
        ] {
            let f = dir.join(legacy);
            std::fs::write(&f, b"x").unwrap();
            assert!(
                super::attachment_problem(&f)
                    .unwrap()
                    .contains("not opened from here"),
                "{legacy}"
            );
        }
        for fine in ["rack.xlsx", "notes.docx", "deck.pptx"] {
            let f = dir.join(fine);
            std::fs::write(&f, b"x").unwrap();
            assert_eq!(super::attachment_problem(&f), None, "{fine}");
        }
        assert!(
            super::attachment_problem(std::path::Path::new("relative.pdf"))
                .unwrap()
                .contains("full path")
        );
        assert!(super::attachment_problem(&dir.join("gone.pdf"))
            .unwrap()
            .contains("not there"));
        assert!(super::attachment_problem(&dir.join("folder.pdf")).is_some());
        std::fs::remove_dir_all(&dir).ok();
    }
    use super::*;

    /// A token is spent by one write, and a token nobody was given
    /// opens nothing.
    #[test]
    fn a_save_location_is_used_once_and_only_when_a_dialog_gave_it() {
        let targets = super::ExportTargets::default();
        let token = targets.keep(std::path::PathBuf::from("/tmp/corelens-lt456/out.svg"));
        assert_eq!(
            targets.take(&token).unwrap(),
            std::path::PathBuf::from("/tmp/corelens-lt456/out.svg")
        );
        assert!(
            targets
                .take(&token)
                .unwrap_err()
                .contains("already written"),
            "spent"
        );
        assert!(targets
            .take("made-up")
            .unwrap_err()
            .contains("not one a dialog chose"));
    }

    #[test]
    fn writes_decoded_bytes_to_the_given_path() {
        let dir = std::env::temp_dir().join(format!("corelens-export-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("diagram.png");
        // PNG magic, so this also covers the binary case rather than only text.
        let png = [0x89u8, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let b64 = base64::engine::general_purpose::STANDARD.encode(png);

        write_export(&path, &b64).unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), png);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_a_payload_that_is_not_base64() {
        // A folder of the test's own: a fixed name in the shared temporary
        // folder is shared with every other run on the machine.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("should-not-appear");

        let err = write_export(&path, "not base64!!").unwrap_err();

        assert!(
            err.contains("could not be encoded"),
            "unexpected error: {err}"
        );
        // Fail closed: a bad payload must not leave a truncated or empty file.
        assert!(!path.exists());
    }

    #[test]
    fn reports_the_path_when_the_directory_does_not_exist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("no-such-dir").join("x.svg");
        let err = write_export(&path, "").unwrap_err();
        assert!(err.contains("Could not write"), "unexpected error: {err}");
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    // Not a live-open assertion — nothing here can assume a browser is
    // installed on CI. This tests the actual security boundary: a link on a
    // device or note can arrive inside an imported or shared project file,
    // and must never be trusted to name anything but a web page.
    /// A path on another computer is only named until the person says yes:
    /// nothing looks for it. A path of this computer is opened as before.
    #[test]
    fn an_attachment_on_the_network_waits_for_a_yes() {
        for (path, server) in [
            (r"\\files.example.test\share\a.pdf", "files.example.test"),
            (r"//files.example.test/share/a.pdf", "files.example.test"),
            (r"\/192.0.2.9\share\a.pdf", "192.0.2.9"),
            (r" \\?\UNC\192.0.2.9\share\a.pdf", "192.0.2.9"),
            (r"\\?\unc\192.0.2.9\share\a.pdf", "192.0.2.9"),
            (r"\??\UNC\192.0.2.9\share\a.pdf", "192.0.2.9"),
            (r"\\.\UNC\192.0.2.9\share\a.pdf", "192.0.2.9"),
            (r"\\192.0.2.9@80\dav\a.pdf", "192.0.2.9@80"),
            ("/net/192.0.2.9/share/a.pdf", "192.0.2.9"),
            (r"\\.\C:\..\UNC\192.0.2.9\share\a.pdf", "192.0.2.9"),
            (r"\\?\C:\docs\..\..\UNC\192.0.2.9\share\a.pdf", "192.0.2.9"),
            ("//?/C:/../UNC/192.0.2.9/share/a.pdf", "192.0.2.9"),
            (r"\??\C:\.. \UNC\192.0.2.9\share\a.pdf", "192.0.2.9"),
            ("/tmp/../net/192.0.2.9/share/a.pdf", "192.0.2.9"),
            ("/./net/192.0.2.9/share/a.pdf", "192.0.2.9"),
            ("/Net/192.0.2.9/share/a.pdf", "192.0.2.9"),
            ("../../net/192.0.2.9/share/a.pdf", "192.0.2.9"),
            ("/net/192.0.2.9/../../tmp/a.pdf", "192.0.2.9"),
            ("/net/192.0.2.9/share/l/../../../../tmp/a.pdf", "192.0.2.9"),
            ("/tmp/../net/192.0.2.9/../../tmp/a.pdf", "192.0.2.9"),
            (
                "/System/Volumes/Data/net/192.0.2.9/../../../../../tmp/a.pdf",
                "192.0.2.9",
            ),
        ] {
            for reveal in [false, true] {
                assert_eq!(
                    open_attachment(path.into(), reveal, false),
                    Ok(Some(server.into())),
                    "{path}"
                );
            }
        }
        for path in [
            r"C:\docs\a.pdf",
            r"\\?\C:\docs\a.pdf",
            "/home/x/a.pdf",
            "/home/x/../y/net/a.pdf",
            r"C:\docs\..\net\a.pdf",
            "net/plan/a.pdf",
            "a.pdf",
        ] {
            assert_eq!(on_the_network(path), None, "{path}");
        }
        assert!(open_attachment("/nowhere/a.pdf".into(), false, false).is_err());
    }

    #[test]
    fn rejects_a_file_url() {
        let err = open_external_url("file:///etc/passwd".into()).unwrap_err();
        assert!(err.contains("http"), "unexpected error: {err}");
    }

    #[test]
    fn rejects_a_javascript_url() {
        let err = open_external_url("javascript:alert(1)".into()).unwrap_err();
        assert!(err.contains("http"), "unexpected error: {err}");
    }

    #[test]
    fn rejects_a_bare_string_with_no_scheme() {
        let err = open_external_url("not-a-url".into()).unwrap_err();
        assert!(err.contains("http"), "unexpected error: {err}");
    }
}

// ----------------------------------------------------------------- settings

/// Every stored preference, read once on startup.
///
/// These are the folders the user has chosen — backups, exports, icon library
/// — and nothing else. No secret is stored here: the table is unencrypted and
/// sits in the same database as the projects.
#[tauri::command(async)]
pub fn get_settings(
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> CmdResult<std::collections::HashMap<String, String>> {
    crate::commands::not_another_project(&state, project_id.as_deref().unwrap_or(""))?;
    let conn = state.db.lock().map_err(db_err)?;
    // This computer's preferences, then this project's on top. The
    // two key sets do not overlap — `is_project_key` decides which table a key
    // lives in — so the merge cannot have a winner and a loser.
    let mut all = db::all_settings(&conn).map_err(db_err)?;
    if let Some(id) = project_id.as_deref().filter(|i| !i.is_empty()) {
        all.extend(db::project_settings(&conn, id).map_err(db_err)?);
    }
    Ok(all)
}

/// The preferences the page may store.
pub(crate) const SETTABLE: [&str; 65] = [
    "backupFolder",
    "exportFolder",
    // The company folder every engineer's machine sees, where
    // projects are kept and read back; this computer's. The folder one
    // project is kept in is not here: it is written by keeping a project
    // in the company folder and by bringing one over, never by the page,
    // which could otherwise have a project's files written anywhere.
    "sharedProjectsFolder",
    "iconLibraryDir",
    // What each icon in that folder stands for — a device class per icon id,
    // as one JSON object — chosen in the palette and kept on this computer,
    // never written into the folder.
    "iconClasses",
    "scanSeed",
    "scanSubnets",
    // Which of them have their scan box ticked.
    "scanSweep",
    // Whether Discover everything is ticked.
    "scanFollowAnywhere",
    "scanPort",
    "scanMaxHops",
    // The most devices one run may visit; a number.
    "scanMaxDevices",
    "scanCredentialId",
    // What the run may log in to and how: the kinds of device, the
    // engine, the transport, hopping through, the wait for a second
    // factor. Choices, no addresses and no secrets.
    "scanLoginKinds",
    "scanEngine",
    "scanTransport",
    "scanHopThrough",
    "scanSecondFactor",
    // Whether a device that agrees on none of the newer SSH algorithms is
    // left alone instead of being connected to again with the older ones.
    "scanForbidOlderSsh",
    // The addresses offered the older SSH algorithms at once; the jump
    // server as one JSON string (on, address, port, its saved login by
    // vault id, the addresses reached through it); the API login by vault
    // id. Addresses and ids, never a user name or a password.
    "scanLegacySsh",
    "scanJumpServer",
    "scanApiCredentialId",
    // The collector's options: the platform and the role its devices are
    // given, light commands only, and the FMC's address. Choices and an
    // address, never a secret.
    "scanOsHint",
    "scanRole",
    "scanLightOnly",
    "scanFmcHost",
    // The ping sweep's subnets, comma-separated, and its options as one
    // JSON string: the timeout, how many at once, whether hosts are
    // identified and their ports tried, the port list. The sweep takes no
    // login, so neither holds one.
    "sweepSubnets",
    "sweepOptions",
    // The addresses the terminal's Connect form opened a session to, as
    // one JSON list, at most twenty. Per project; addresses only, never a
    // user name or a password.
    "sshRecentAddresses",
    // How hard a run pushes: devices at once, each device's time, the
    // retries, the gaps between logins and the pause between commands.
    // Numbers only, as one JSON string.
    "scanPace",
    // Several SNMP credentials, so their *shape* is one JSON
    // string rather than four keys. Version, v3 user name and the two
    // algorithm choices only — communities and passphrases are secrets
    // and stay in the vault, referenced here by credential id.
    "scanSnmpRows",
    // The Backups tab's global show commands and paging choice.
    // The user's own list, kept on this machine — never a secret, and
    // never shipped as a default.
    "backupShowCommands",
    "backupPaging",
    // Which of the running and startup configurations the form takes, and
    // whether it runs the show commands: what to take, never a secret.
    "backupKinds",
    "backupShowOn",
    // Whether a backup leaves the device tables out; absent means it files them.
    "backupTables",
    // Named command sets applied by role or tag, as one JSON
    // string. Commands and the words they match on — no secrets, and no
    // set ships built in.
    "backupCommandSets",
    // The capture filename pattern, tokens and literal text only.
    "backupFilePattern",
    // Checks against captured output, as one JSON string — a
    // command, an expectation and a pattern each. No secrets; none ship
    // built in.
    "backupChecks",
    // Ordered collection groups — names and the roles and tags
    // they match. No secrets; none ship built in.
    "backupGroups",
    // How the terminal behaves — a font, a size,
    // whether to colour plain output, how often to say we are still here,
    // whether to log by default, where a plain SSH goes, and the command
    // that opens somebody else's terminal. Preferences about reading and
    // working, so they live on the machine and not in a project. No
    // secrets: the external command carries {user} and {host}, never a
    // password.
    "sshFontFamily",
    "sshFontSize",
    "sshColourise",
    "sshKeepaliveSeconds",
    "sshKeepAwake",
    "sshLogByDefault",
    "sshOpenWith",
    "sshExternalCommand",
    // Clipboard manners in the terminal.
    "sshCopyOnSelect",
    "sshPasteOnRight",
    // The speed a serial console is opened at.
    "consoleBaud",
    // The SFTP server a Cisco device is told to send its configuration
    // to when a backup is asked for over SNMP: host, port and folder,
    // and the saved login by its vault id. Per project, like the
    // backup folder; no secret here.
    "sftpHost",
    "sftpPort",
    "sftpFolder",
    "sftpCredentialId",
    // Links discovery cannot see: a regular expression that reads the far
    // device and port from an interface description, and the links an
    // engineer enters by hand, as one JSON list of device and port pairs.
    // Per project; names and ports only, no secret.
    "linkDescriptionPattern",
    "manualLinks",
    // The devices an engineer says belong on one estate's network, by MAC
    // or maker prefix, as a JSON list of `{ value, note }`. Per project;
    // no secret.
    "knownEndpoints",
    // Whether to ask the update address for a newer release when the app starts.
    // Off until switched on: "1" when it is, absent otherwise. A machine
    // preference, and the only setting that makes the app speak to a
    // host nobody typed in.
    "updateCheckOnStart",
    // Whether the welcome has been seen on this computer, and the last
    // version whose release notes were offered. Markers, written by the
    // page and, for a copy installed before them, by the schema's step.
    db::WELCOME_SEEN_KEY,
    db::LAST_SEEN_VERSION_KEY,
    // Connected devices: whether names are looked up in DNS (on unless
    // `0`) and over NetBIOS/mDNS (off unless `1`).
    crate::connected::DNS_KEY,
    crate::connected::LOCAL_NAMES_KEY,
    // How long a slow device is waited for while signing in; seconds.
    crate::device_wait::KEY,
    // The Windows servers of a project reached over WinRM and not SSH, as
    // one JSON object of addresses, each `https` or `http`. Per project and
    // kept on this computer, so a project brought from elsewhere never
    // arrives with it. Written from the device's inspector only: no tool of
    // the assistant's stores a setting.
    crate::windows::way::SERVERS,
];

/// Stores a preference, or clears it when `value` is absent or empty.
#[tauri::command(async)]
pub fn set_setting(
    state: State<'_, AppState>,
    key: String,
    value: Option<String>,
    project_id: Option<String>,
) -> CmdResult<()> {
    crate::commands::not_another_project(&state, project_id.as_deref().unwrap_or(""))?;
    // A fixed key list rather than an open map: this table is read on startup
    // and fed straight into the UI, and an unbounded key space invites it
    // becoming a dumping ground for things that belong in a typed column.
    //
    // The `scan*` keys are what a discovery run was set up with, so
    // it can be repeated without retyping. **Not one of them is a secret.**
    // Passwords, enable secrets, community strings and v3 passphrases live in
    // the encrypted vault and are referenced from here only by the id of the
    // credential that holds them (`scanCredentialId`, `scanSnmpCredentialId`).
    // This table is plain text in the same database as the projects, and
    // nothing typed into Corelens is ever written where it could leave the
    // machine.
    if !SETTABLE.contains(&key.as_str()) {
        return Err(format!("{key} is not a setting Corelens stores"));
    }
    crate::policy::permit_setting(&key, value.as_deref())?;
    let conn = state.db.lock().map_err(db_err)?;
    // A key that shapes the work belongs to the project doing it.
    // Without a project open there is nothing to write it to, and writing it
    // to the shared table is precisely the bug — so it is refused instead.
    if db::is_project_key(&key) {
        let id = project_id
            .filter(|i| !i.is_empty())
            .ok_or("That setting belongs to a project, and no project is open.")?;
        return db::set_project_setting(&conn, &id, &key, value.as_deref()).map_err(db_err);
    }
    db::set_setting(&conn, &key, value.as_deref()).map_err(db_err)?;
    if key == crate::device_wait::KEY {
        crate::device_wait::apply(value.as_deref());
    }
    Ok(())
}

/// Confirms a chosen folder is usable before it is stored.
///
/// The folder picker returns a path the user selected, but selecting a folder
/// is not the same as being able to write into it — a read-only mount or a
/// removed USB stick both pick cleanly and fail later, at which point the
/// failure looks like the backup feature being broken.
#[tauri::command(async)]
pub fn check_folder_writable(path: String) -> CmdResult<()> {
    let dir = std::path::Path::new(&path);
    if !dir.is_dir() {
        return Err(format!("{path} is not a folder"));
    }
    let probe = dir.join(".corelens-write-test");
    std::fs::write(&probe, b"").map_err(|e| format!("Corelens cannot write into {path}: {e}"))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

// ---------------------------------------------------------------- discovery

/// Starts a ping sweep of one subnet, streaming results as hosts answer.
///
/// Returns as soon as the sweep is scheduled; progress and hits arrive on the
/// `corelens://sweep` event. A /24 takes the better part of a minute even at
/// full concurrency, and a caller blocked on the whole thing could not draw a
/// progress bar or offer a Stop button.
///
/// Starting a sweep cancels any sweep already running. Two at once would fight
/// over the same concurrency budget and report interleaved progress that adds
/// up to nothing sensible.
#[tauri::command]
pub async fn start_sweep(
    app: AppHandle,
    state: State<'_, AppState>,
    subnets: Vec<String>,
    options: SweepOptions,
) -> CmdResult<u32> {
    crate::licence::permit(&state, crate::licence::Action::Sweep)?;
    let epoch = crate::commands::project_epoch();
    state.limiter.allow(crate::ratelimit::Job::Sweep)?;
    // Parsed here, before anything is spawned, so a typo comes back as an
    // error on the button press rather than as a sweep that finds nothing.
    // Named in the message, because with several subnets "invalid subnet" does
    // not say which one.
    let mut cidrs = Vec::new();
    for subnet in subnets.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        cidrs.push(parse_sweepable_cidr(subnet).map_err(|e| format!("{subnet}: {e}"))?);
    }
    if cidrs.is_empty() {
        return Err("Enter at least one subnet to sweep.".into());
    }

    let total: u32 = cidrs.iter().map(|c| c.host_count()).sum();
    // The per-subnet limit is checked above; this catches a set of subnets
    // that are each reasonable and absurd together.
    if total > MAX_SWEEP_HOSTS {
        return Err(format!(
            "Those subnets hold {total} addresses between them; the most that can be swept at once is {MAX_SWEEP_HOSTS}."
        ));
    }

    // One sweep at a time, and a second is refused rather than
    // silently replacing the first.
    let ticket = state.jobs.start(crate::jobs::Kind::Sweep)?;
    let token = ticket.token();
    let progress = ticket.progress();

    let (tx, rx) = tokio::sync::mpsc::channel::<SweepEvent>(1024);
    let emitter = app.clone();
    // Every row as it comes, the count at most ten times a second: one
    // event per address is 65,534 redraws of a bar on a /16.
    tauri::async_runtime::spawn(pace_events(rx, PROGRESS_EVERY, move |event| {
        // The registry hears where the sweep is.
        match &event {
            SweepEvent::Started { total } => progress.set("Sweeping", 0, Some(u64::from(*total))),
            SweepEvent::Progress { done, total } => {
                progress.set("Sweeping", u64::from(*done), Some(u64::from(*total)))
            }
            _ => {}
        }
        emit_in(&emitter, epoch, "corelens://sweep", &event);
    }));

    // The sweep is kept with the project it was started in, written here
    // when it ends so the page never sends a list of hosts to store.
    let project = open_project(&state);
    let swept: Vec<String> = cidrs
        .iter()
        .map(|c| format!("{}/{}", c.network(), c.prefix()))
        .collect();
    let started_at = crate::db::now_ms();
    tauri::async_runtime::spawn(async move {
        let stopped = token.clone();
        let hits = sweep_many(cidrs, options, tx, token).await;
        if let Some(project) = project {
            keep_sweep(
                &app,
                &project,
                started_at,
                &swept,
                total,
                !stopped.is_cancelled(),
                &hits,
            );
        }
        // The slot empties when the sweep does, however it ended.
        drop(ticket);
    });

    Ok(total)
}

/// Keeps a finished sweep with its project. A sweep that cannot be kept
/// (the project was deleted while it ran) is let go; what it found was
/// already shown as it came.
fn keep_sweep(
    app: &AppHandle,
    project: &str,
    taken_at: i64,
    subnets: &[String],
    tried: u32,
    complete: bool,
    hits: &[corelens_probe::sweep::SweepHit],
) {
    use tauri::Manager;
    let state = app.state::<AppState>();
    let Ok(conn) = state.db.lock() else {
        return;
    };
    let id = format!("sweep-{}", Uuid::new_v4());
    let kept = crate::sweep_store::insert(
        &conn,
        &crate::sweep_store::NewSweep {
            id: &id,
            project_id: project,
            taken_at,
            subnets,
            scanned: tried,
            complete,
            hits,
        },
    );
    if let Err(e) = kept {
        crate::applog::warn("sweep", &format!("a finished sweep was not kept: {e}"));
    }
}

/// What changed across every kept crawl, oldest run first, and the
/// newest run's changes counted by field for the landing line.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrawlTimeline {
    pub entries: Vec<crate::timeline::TimelineEntry>,
    pub newest_run: Option<String>,
    pub runs: usize,
    pub since_last: std::collections::BTreeMap<String, usize>,
}

/// A kept run as the timeline reads it: its id, when it was taken, and its devices.
type LoadedRun = (String, i64, Vec<serde_json::Value>);

#[tauri::command(async)]
pub fn crawl_timeline(
    state: State<'_, AppState>,
    project_id: String,
    device: Option<String>,
) -> CmdResult<CrawlTimeline> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    // Newest first from the database; the timeline wants oldest first.
    let mut rows = db::list_crawl_runs(&conn, &project_id).map_err(|e| e.to_string())?;
    rows.reverse();
    let mut loaded: Vec<LoadedRun> = Vec::with_capacity(rows.len());
    for r in &rows {
        // A run still running or aborted is a partial picture; comparing a
        // whole estate against half of one would report half of it gone.
        if r.status != "complete" && r.status != "cancelled" {
            continue;
        }
        let Some(result) =
            db::crawl_run_result(&conn, &r.id, &project_id).map_err(|e| e.to_string())?
        else {
            continue;
        };
        let devices = result
            .get("devices")
            .and_then(|d| d.as_array())
            .cloned()
            .unwrap_or_default();
        loaded.push((r.id.clone(), r.taken_at, devices));
    }
    let runs: Vec<crate::timeline::Run<'_>> = loaded
        .iter()
        .map(|(id, taken_at, devices)| crate::timeline::Run {
            id,
            taken_at: *taken_at,
            devices,
        })
        .collect();
    let entries = crate::timeline::timeline(&runs, device.as_deref());
    let newest_run = loaded.last().map(|(id, _, _)| id.clone());
    let since_last = newest_run
        .as_deref()
        .map(|n| crate::timeline::since_last(&entries, n))
        .unwrap_or_default();
    Ok(CrawlTimeline {
        entries,
        newest_run,
        runs: loaded.len(),
        since_last,
    })
}

/// Every job running or stopping right now.
#[tauri::command]
pub fn job_list(state: State<'_, AppState>) -> CmdResult<Vec<crate::jobs::JobSnapshot>> {
    Ok(state.jobs.list())
}

/// Stops one job by its id. Says whether there was one to stop.
#[tauri::command]
pub fn job_cancel(state: State<'_, AppState>, id: u64) -> CmdResult<bool> {
    Ok(state.jobs.cancel_id(id))
}

/// Stops the running sweep. Harmless when none is running, so the UI can call
/// it without first asking whether there is anything to stop.
#[tauri::command]
pub fn cancel_sweep(state: State<'_, AppState>) -> CmdResult<()> {
    state.jobs.cancel(crate::jobs::Kind::Sweep);
    Ok(())
}

/// This machine's own subnets and default gateway, read from the system
/// and offered as a first seed and a first sweep. Nothing is sent: it is
/// only a starting value, and nothing is dialled until a person presses.
#[tauri::command]
pub async fn local_networks() -> CmdResult<corelens_probe::localnet::LocalNetworks> {
    tauri::async_runtime::spawn_blocking(corelens_probe::localnet::local_networks)
        .await
        .map_err(|e| e.to_string())
}

/// Checks a subnet without starting anything, so the form can say what is
/// wrong — and how many addresses are involved — while it is being typed.
#[tauri::command]
pub fn describe_subnet(subnet: String) -> CmdResult<SubnetInfo> {
    let cidr = parse_sweepable_cidr(&subnet).map_err(|e| e.to_string())?;
    Ok(SubnetInfo {
        network: cidr.network().to_string(),
        broadcast: cidr.broadcast().to_string(),
        prefix: cidr.prefix(),
        hosts: cidr.host_count(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubnetInfo {
    pub network: String,
    pub broadcast: String,
    pub prefix: u8,
    pub hosts: u32,
}

/// Something in the page failed: a render error, an exception nothing
/// caught, a promise nobody handled. Written to the app's log as one
/// `client` line of the error's kind, a short scrubbed message and its
/// frames, no more often than the limit allows. Nothing is sent anywhere.
#[tauri::command(async)]
pub fn log_client_error(
    state: State<'_, AppState>,
    error: crate::applog::ClientError,
) -> Result<(), String> {
    crate::applog::client_error(&state.limiter, &error)
}

/// What a page whose process ended had noted about itself, handed over by
/// the page that started after it: how long it had been up, how much the
/// open project held, what was running and the last thing of weight it
/// did. Numbers and one word of the page's own, written to the app's log
/// as one `window` line, no more often than the limit allows. Nothing is
/// sent anywhere.
#[tauri::command(async)]
pub fn log_page_note(
    state: State<'_, AppState>,
    note: crate::applog::PageNote,
) -> Result<(), String> {
    crate::applog::page_note(&state.limiter, &note)
}

/// Whether the window has the whole screen, by whoever's hand.
///
/// Asked of the system's own window on Linux: the runtime answers there with
/// what the application last asked for, so a window the desktop had taken
/// out of full screen was still said to be in it, and one the desktop had
/// put there was not. Not `async`: a window is asked on the main thread.
#[tauri::command]
pub fn window_full_screen(window: tauri::WebviewWindow) -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::WidgetExt;
        let shown = window.gtk_window().map_err(|e| e.to_string())?.window();
        Ok(shown.is_some_and(|w| w.state().contains(gtk::gdk::WindowState::FULLSCREEN)))
    }
    #[cfg(not(target_os = "linux"))]
    window.is_fullscreen().map_err(|e| e.to_string())
}

/// Closes the dock's own window, when it has one.
///
/// The page closes that window itself where the engine lets it; not every
/// engine does, and one that does not leaves an empty frame on the screen.
/// Takes nothing and returns nothing: it can only ever close a window the
/// application opened for its own dock.
#[tauri::command]
pub fn close_dock_windows(app: tauri::AppHandle) {
    use tauri::Manager;
    for (label, window) in app.webview_windows() {
        if label.starts_with("dock-") {
            let _ = window.close();
        }
    }
}
