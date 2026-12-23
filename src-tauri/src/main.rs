// Windows: no console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod applog;
mod crashreport;
mod diagbundle;
#[cfg(test)]
mod file_properties;
mod icons;
#[cfg(test)]
mod ipc_contract;
mod jobs;
mod keychain;
mod lean;
mod metafile;
mod pdf;
mod ratelimit;
mod shapeconv;
#[cfg(test)]
mod source_scan;
mod spreadsheet;
mod stencil_manifest;
mod tabular;
#[cfg(test)]
mod test_wait;
mod timeline;
mod visio;
#[cfg(test)]
mod sim_tests {
    mod phase6;
}
mod advisories;
mod ai;
mod asbuilt;
mod baselines;
mod cite;
mod collection;
mod collection_db;
mod commands;
mod connected;
mod db;
mod device_ledger;
mod diagnose;
mod discovery;
mod edition;
mod endpoint_history;
mod folder_access;
mod incident;
mod intent;
mod library;
mod licence;
mod managers;
mod mcp;
mod meraki;
mod meraki_scope;
mod migrate;
mod neighbours;
mod policy;
mod query;
mod samples;
#[cfg(feature = "sandbox-check")]
mod sandbox_check;
mod session_shadow;
mod shared;
mod sweep_store;
mod terminal;
mod timetravel;
mod updater;
mod vault_commands;
mod whatif;
mod workspace_settings;
mod workspace_transfer;
mod workspaces;

use std::sync::{Arc, Mutex};

use commands::AppState;
use corelens_probe::{Engine, DEFAULT_MAX_CONCURRENCY};
use tauri::{Manager, RunEvent, WindowEvent};

/// Sizes the window to the screen it opens on.
///
/// A fixed default cannot fit every display: 1600x1000 is comfortable on a
/// desktop and larger than the whole screen on a 1366x768 laptop, where the
/// window opens with its edges off the display and its buttons unreachable.
/// Scaled displays make it worse — 1920x1080 at 150% is 1280x720 of usable
/// space, and nothing about the reported resolution says so.
///
/// So the window is asked for a proportion of whatever it actually opens on,
/// capped at a size beyond which more pixels stop helping, and floored at the
/// smallest layout that still works. Failure is silent and harmless: the
/// window keeps the size from the config, which is what happened before.
/// The main window's label; the capability file names it too.
const MAIN_WINDOW: &str = "main";

/// The page the dock's own window shows; `public/dock.html`.
const DOCK_PAGE: &str = "dock.html";

/// Opens the main window from the configuration, with one thing the
/// configuration cannot say: what happens when the page asks for a second
/// window.
///
/// The dock can be moved into a window of its own. The page does that with
/// `window.open` on `dock.html` — an empty page of this application, which
/// runs nothing — and then draws the dock into it itself, so the new window
/// is a second frame of the same running page rather than a second copy of
/// the application. It is given no capability, so nothing in it can call a
/// command. A request for any other address is refused.
fn open_main_window(app: &tauri::App) -> tauri::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tauri::webview::NewWindowResponse;
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN_WINDOW)
        .cloned()
        .ok_or(tauri::Error::WindowNotFound)?;
    let handle = app.handle().clone();
    let opened = AtomicUsize::new(0);
    WebviewWindowBuilder::from_config(app, &config)?
        .on_new_window(move |url, features| {
            // The application's own origin, whatever it is on this platform,
            // and that one page of it.
            let ours = handle
                .get_webview_window(MAIN_WINDOW)
                .and_then(|main| main.url().ok())
                .is_some_and(|main| {
                    main.scheme() == url.scheme()
                        && main.host_str() == url.host_str()
                        && main.port() == url.port()
                });
            if !ours || url.path() != format!("/{DOCK_PAGE}") {
                return NewWindowResponse::Deny;
            }
            // One dock, one window: a second request while one is open is
            // answered with nothing.
            if handle
                .webview_windows()
                .keys()
                .any(|label| label.starts_with("dock-"))
            {
                return NewWindowResponse::Deny;
            }
            let label = format!("dock-{}", opened.fetch_add(1, Ordering::Relaxed));
            let built =
                WebviewWindowBuilder::new(&handle, label, WebviewUrl::App(DOCK_PAGE.into()))
                    .inner_size(1040.0, 760.0)
                    .min_inner_size(480.0, 320.0)
                    .window_features(features)
                    .title("Corelens Desktop")
                    .theme(Some(tauri::Theme::Dark))
                    // The page names the window after the project.
                    .on_document_title_changed(|window, title| {
                        let _ = window.set_title(&title);
                    })
                    .build();
            match built {
                Ok(window) => NewWindowResponse::Create { window },
                Err(e) => {
                    eprintln!("could not open the dock's window: {e}");
                    NewWindowResponse::Deny
                }
            }
        })
        .build()?;
    Ok(())
}

/// A window whose web content process ended: one line in the log, and its
/// page loaded again.
///
/// The lock is only tried, never waited for: this runs on the main thread,
/// and a line saying less is better than a window that stays empty. The
/// reload is asked for from another thread for the same reason: it then
/// reaches the window as any other request does, in the event loop's own
/// turn, instead of from inside whatever the loop was doing when the
/// system reported the process gone.
///
/// Only macOS reports this, so only that build registers it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn reload_ended_page(webview: &tauri::Webview) {
    let project_open = webview.try_state::<AppState>().is_some_and(|state| {
        state
            .open_project
            .try_lock()
            .is_ok_and(|open| open.is_some())
    });
    applog::web_content_ended(webview.label(), project_open);
    let webview = webview.clone();
    std::thread::spawn(move || {
        if let Err(e) = webview.reload() {
            applog::warn(
                "window",
                &format!("the page could not be loaded again: {e}"),
            );
        }
    });
}

fn fit_to_screen(app: &tauri::App) {
    use tauri::{LogicalSize, Manager};

    const MAX_W: f64 = 1600.0;
    const MAX_H: f64 = 1000.0;
    const MIN_W: f64 = 900.0;
    const MIN_H: f64 = 600.0;
    // Leaves room for a taskbar, dock or panel, which no API reliably reports.
    const OF_SCREEN: f64 = 0.9;

    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };

    let scale = monitor.scale_factor();
    let size = monitor.size().to_logical::<f64>(scale);

    let width = (size.width * OF_SCREEN).clamp(MIN_W, MAX_W);
    let height = (size.height * OF_SCREEN).clamp(MIN_H, MAX_H);

    let _ = window.set_size(LogicalSize::new(width, height));

    // Positioned explicitly rather than with center(). That reads the window's
    // current size to work out where the middle is, and the resize above has
    // not necessarily been applied by the time it looks — so it centred a
    // window it believed had no size and put the top-left at the middle of the
    // screen, leaving more than half the window off the display. Computing the
    // position from the size just asked for has no such race.
    let x = ((size.width - width) / 2.0).max(0.0);
    let y = ((size.height - height) / 2.0).max(0.0);
    let _ = window.set_position(tauri::LogicalPosition::new(x, y));
}

/// How an SNMP uptime check reads a device. The probe names a saved
/// credential by id; the vault is opened here, in Rust, when the check runs, and
/// the secret goes no further than the SNMP request.
fn register_snmp_uptime(handle: tauri::AppHandle) {
    corelens_probe::snmpcheck::register(Box::new(move |cfg| {
        let handle = handle.clone();
        Box::pin(async move {
            let id = cfg.snmp_credential_id.clone().unwrap_or_default();
            let auth = {
                let state = handle.state::<AppState>();
                // No credential to ask with is a check not made, not a
                // device that did not answer.
                let auth = vault_commands::snmp_credentials(&state, &id)
                    .map_err(corelens_probe::snmpcheck::UptimeError::NotRun)?;
                vault_commands::note_use(
                    &state,
                    None,
                    &id,
                    vault_commands::SNMP_UPTIME_CHECK,
                    &cfg.target,
                );
                auth
            };
            let timeout = std::time::Duration::from_millis(cfg.timeout_ms.max(500));
            let found = corelens_discover::snmp::identify(&cfg.target, 161, &auth, timeout)
                .await
                .map_err(|e| corelens_probe::snmpcheck::UptimeError::NoAnswer(e.to_string()))?;
            found.uptime_ticks.ok_or_else(|| {
                corelens_probe::snmpcheck::UptimeError::NoAnswer(format!(
                    "{} answered SNMP but gave no uptime",
                    cfg.target
                ))
            })
        })
    }));
}

/// The window of the copy already running, put in front of whoever just
/// started the application again: shown if it was hidden, restored if it
/// was minimised, and given the keyboard.
fn bring_forward(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

/// What the process before this one left unfinished, swept up at start: a
/// crawl it died under is kept with what it had found and says so, a
/// proposal it left open has no one waiting for it, and the AI record and
/// chat transcript are kept inside their retention.
///
/// Run once this is known to be the only copy running, and not before: a
/// second start used to do this to the first copy's crawl while it was
/// still running, and to the proposals it had open.
fn after_the_last_process(conn: &rusqlite::Connection) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let _ = mcp::audit::prune(conn, now_ms);
    let _ = ai::transcript::prune(conn, now_ms);
    match mcp::changes::store::close_interrupted(conn) {
        Ok(0) => {}
        Ok(n) => applog::info(
            "change",
            &format!("{n} change(s) open when the app last closed were marked interrupted"),
        ),
        Err(e) => applog::warn(
            "change",
            &format!("could not close interrupted changes: {e}"),
        ),
    }
    match mcp::changes::api::store::close_interrupted(conn) {
        Ok(0) => {}
        Ok(n) => applog::info(
            "change",
            &format!("{n} API change(s) running when the app last closed were marked interrupted"),
        ),
        Err(e) => applog::warn(
            "change",
            &format!("could not close interrupted API changes: {e}"),
        ),
    }
    match db::mark_abandoned_runs(conn) {
        Ok(0) => {}
        Ok(n) => applog::info(
            "db",
            &format!(
                "{n} crawl run(s) were still running when the app last closed; kept as aborted"
            ),
        ),
        Err(e) => applog::warn("db", &format!("could not mark abandoned crawl runs: {e}")),
    }
    match collection_db::mark_abandoned_runs(conn) {
        Ok(0) => {}
        Ok(n) => applog::info(
            "db",
            &format!(
                "{n} collection run(s) were still running when the app last closed; kept as aborted"
            ),
        ),
        Err(e) => applog::warn(
            "db",
            &format!("could not mark abandoned collection runs: {e}"),
        ),
    }
}

/// A release build on Windows is a windowed program and has no console of
/// its own, so what it prints would go nowhere. Where its output was not
/// sent to a file or a pipe already, it is written to the console of the
/// prompt it was started from. The prompt does not wait for a windowed
/// program unless asked to (`start /wait`), which is what the page says.
#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> *mut core::ffi::c_void;
        fn AttachConsole(process: u32) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: both calls take plain integers and touch no memory of ours.
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        if out.is_null() || out as isize == -1 {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() {
    // Started by an MCP client: speak MCP on stdin/stdout and forward each
    // call to the window already running. No window, no database, nothing
    // carried over from an earlier install, nothing but MCP on stdout.
    if std::env::args().skip(1).any(|a| a == "--mcp") {
        if let Err(e) = corelens_mcp::run_stdio(&db::data_dir_as_it_is()) {
            eprintln!("corelens-desktop-ai --mcp: {e}");
            std::process::exit(1);
        }
        return;
    }
    // An exported ledger checked against a pinned key, on its own: no
    // window, no database. The report goes to standard output and the exit
    // code says whether every chain held.
    {
        let args = std::env::args().collect::<Vec<_>>();
        if mcp::ledger_file::requested(&args) {
            let (code, report) = mcp::ledger_file::run_cli(&args);
            #[cfg(windows)]
            attach_parent_console();
            print!("{report}");
            std::process::exit(code);
        }
    }
    #[cfg(feature = "sandbox-check")]
    {
        let args = std::env::args().collect::<Vec<_>>();
        if let Some(seconds) = sandbox_check::bridge_requested(&args) {
            std::process::exit(sandbox_check::hold_bridge(seconds));
        }
        if let Some(beyond) = sandbox_check::requested(&args) {
            std::process::exit(sandbox_check::run(beyond));
        }
    }
    // Before the window exists, or it opens on an empty profile.
    db::adopt_webview_data();
    let data_dir = db::data_dir();
    applog::init(&data_dir);
    let db_path = data_dir.join(db::DB_FILE);
    let conn = db::open(&db_path).expect("could not open the local Corelens database");
    // Verbose AI logging, if it was on and has not yet run out.
    if let Some(until) = db::all_settings(&conn).ok().and_then(|s| {
        s.get(applog::VERBOSE_SETTING)
            .and_then(|v| v.parse::<i64>().ok())
    }) {
        applog::set_verbose_until(until);
    }
    // Sweep up anything a project deleted before the cascade existed left
    // behind — its event timeline carries device names and the addresses they
    // were checked at, which is exactly what deleting a project is for.
    match db::purge_orphans(&conn) {
        Ok(0) => {}
        Ok(n) => applog::info(
            "db",
            &format!("removed {n} rows belonging to projects that no longer exist"),
        ),
        // Not fatal: a start that refuses to happen is worse than one that
        // leaves the sweeping until next time.
        Err(e) => applog::warn(
            "db",
            &format!("could not sweep up after deleted projects: {e}"),
        ),
    }
    // The Mac App Store's build: the folders picked before, opened again
    // for this run (the sandbox forgets them when the app quits).
    // Which folders is not written down: a folder's path can name whose
    // network it is, and the log is something a person passes on.
    let unopened = folder_access::reopen_all(&conn, edition::STORE).len();
    if unopened > 0 {
        applog::warn(
            "folders",
            &format!("{unopened} kept folder(s) could not be opened again"),
        );
    }
    // The licence and the trial, worked out before the window opens; the
    // keychain's marker is read once it is up (see `licence::watch`).
    let licensing = Arc::new(licence::Licensing::for_this_build(data_dir.clone()));
    licensing.check_conn(&conn, None, std::time::Instant::now());
    // What the last process left unfinished is swept up in `setup`, once
    // this is known to be the only copy running: see `after_the_last_process`.
    let (engine, rx) = Engine::new(DEFAULT_MAX_CONCURRENCY);
    let engine_for_exit = Arc::clone(&engine);

    let builder = tauri::Builder::default()
        // First, so that a second start ends here: it brings the window
        // of the copy already running forward and goes no further. Two
        // copies on one database each saved whole projects over the other.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            bring_forward(app)
        }))
        .plugin(tauri_plugin_dialog::init());
    // Asks the update address for a newer release only when told to; see updater.rs.
    // Not in the Mac App Store's build, which the store updates.
    #[cfg(feature = "updater")]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    // The system ends a web content process that crashes or takes too much
    // memory. Said in the log, and the page loaded again, which is all the
    // runtime does when nothing is registered here; the page that starts
    // asks which project was open and opens it again.
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(reload_ended_page);
    builder
        .manage(updater::Pending::default())
        .manage(mcp::McpState::default())
        .manage(mcp::changes::ChangeHub::default())
        .manage(mcp::changes::api::ApiHub::default())
        .manage(diagnose::DiagnoseHub::default())
        .manage(ai::AiState::default())
        .manage(AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(jobs::Jobs::default()),
            vault_key: Mutex::new(None),
            limiter: ratelimit::RateLimiter::default(),
            sessions: std::sync::Arc::new(terminal::Sessions::default()),
            export_targets: commands::ExportTargets::default(),
            open_project: Mutex::new(None),
            open_workspace: Mutex::new(None),
            ledger_keys: mcp::ledger_sign::SigningKeys::keychain(),
            licence: licensing,
            drafts: Default::default(),
        })
        .setup(move |app| {
            // An administrator's policy, before anything it governs starts.
            policy::load();
            // Only the copy that stays gets this far.
            if let Ok(conn) = app.state::<AppState>().db.lock() {
                after_the_last_process(&conn);
            }
            // The ledger is pruned to its retention only where each anchor
            // can be signed, which needs the vault: at start it is locked,
            // so this waits for the next unlock.
            mcp::ledger_sign::prune_logged(&app.state::<AppState>(), db::now_ms());
            // A checkpoint of every chain of the ledger; the vault is not
            // open yet at start, so a chain with records since its last
            // checkpoint says one is owed, signed at the next unlock.
            mcp::ledger_sign::checkpoint_all(&app.state::<AppState>(), "start");
            // Every change to a running job reaches the window on
            // one event, whichever panel started it.
            let jobs_window = app.handle().clone();
            app.state::<AppState>().jobs.report_to(move |snapshot| {
                use tauri::Emitter;
                let _ = jobs_window.emit("corelens://job", &snapshot);
            });
            // Every change to an investigation or the live session reaches
            // the window, whoever made it, and their clocks run here.
            let investigations_window = app.handle().clone();
            app.state::<mcp::changes::ChangeHub>()
                .investigations
                .report_to(move |c| {
                    use tauri::Emitter;
                    let _ = investigations_window.emit(mcp::investigations::EVENT, c);
                });
            // The discovery runs the AI proposed reach the window the same way.
            let discoveries_window = app.handle().clone();
            app.state::<mcp::changes::ChangeHub>()
                .discoveries
                .report_to(move |list| {
                    use tauri::Emitter;
                    let _ = discoveries_window.emit(mcp::discovery::EVENT, list);
                });
            // So do the Meraki live-tool runs it asked for.
            let meraki_live_window = app.handle().clone();
            app.state::<mcp::changes::ChangeHub>()
                .meraki_live
                .report_to(move |list| {
                    use tauri::Emitter;
                    let _ = meraki_live_window.emit(mcp::meraki_tools::EVENT, list);
                });
            // What an assistant asks the window to draw reaches it here.
            let diagrams_window = app.handle().clone();
            app.state::<mcp::changes::ChangeHub>()
                .diagrams
                .report_to(move |list| {
                    use tauri::Emitter;
                    let _ = diagrams_window.emit(mcp::diagram::EVENT, list);
                });
            mcp::investigations::keep_time(app.handle().clone());
            commands::pump_events(app.handle().clone(), rx);
            register_snmp_uptime(app.handle().clone());
            open_main_window(app)?;
            fit_to_screen(app);
            mcp::on_startup(app.handle());
            licence::watch(app.handle().clone());
            // Off for every project until a person turns it on; the worker
            // only looks.
            mcp::forward::start(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // The dock's own window is a second frame of the same page: it
            // comes and goes without touching the probes.
            if window.label() != MAIN_WINDOW {
                return;
            }
            match event {
                // Closing the window must stop probing before the process exits.
                WindowEvent::CloseRequested { .. } => {
                    let state = window.state::<AppState>();
                    let engine = Arc::clone(&state.engine);
                    tauri::async_runtime::block_on(async move { engine.stop().await });
                }
                // …and takes the dock's window with it, which on its own
                // would be an empty frame keeping the process alive.
                WindowEvent::Destroyed => {
                    for (label, other) in window.app_handle().webview_windows() {
                        if label != MAIN_WINDOW {
                            let _ = other.close();
                        }
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_projects,
            commands::set_open_project,
            commands::get_open_project,
            vault_commands::delete_unowned_credentials,
            commands::save_project,
            commands::load_project,
            commands::delete_project,
            commands::set_project_archived,
            commands::list_project_folders,
            commands::create_project_folder,
            commands::rename_project_folder,
            commands::move_project_folder,
            commands::delete_project_folder,
            commands::move_project_to_folder,
            commands::list_workspaces,
            commands::create_workspace,
            commands::rename_workspace,
            commands::delete_workspace,
            commands::move_project_to_workspace,
            commands::get_workspace_settings,
            vault_commands::workspace_login_count,
            commands::set_workspace_setting,
            commands::test_probe_now,
            commands::validate_target,
            commands::traceroute_now,
            commands::open_external_url,
            commands::open_attachment,
            commands::start_validation,
            commands::stop_validation,
            commands::update_validation,
            commands::session_status,
            commands::probe_snapshot,
            commands::probe_history,
            commands::list_sessions,
            commands::session_summary,
            commands::list_crawl_runs,
            commands::crawl_run_result,
            sweep_store::list_sweep_runs,
            sweep_store::sweep_run_hosts,
            commands::job_list,
            commands::job_cancel,
            commands::crawl_timeline,
            commands::list_events,
            commands::record_event,
            commands::app_info,
            licence::licence_status,
            licence::licence_load,
            licence::licence_save_request,
            commands::close_dock_windows,
            commands::log_client_error,
            updater::check_for_update,
            policy::admin_policy,
            mcp::mcp_status,
            mcp::mcp_set_enabled,
            mcp::mcp_allowed_notice_dismiss,
            mcp::mcp_activity,
            mcp::mcp_clear_activity,
            mcp::mcp_change_record,
            mcp::mcp_activity_export,
            mcp::audit_verify,
            mcp::audit_export,
            mcp::audit_export_workspace,
            mcp::audit_records,
            mcp::audit_records_csv,
            mcp::forward::forward_status,
            mcp::forward::forward_set,
            applog::app_log_info,
            ai::ai_settings,
            ai::ai_setting_set,
            ai::ai_key_import,
            ai::ai_key_forget,
            advisories::advisories_settings,
            advisories::advisories_setting_set,
            advisories::advisories_key_import,
            advisories::advisories_key_forget,
            advisories::advisories_plan,
            advisories::advisories_decline,
            advisories::advisories_check,
            ai::ai_models,
            ai::ai_test_connection,
            ai::ai_context_check,
            ai::ai_chat_history,
            ai::ai_chat_clear,
            ai::ai_chat_export,
            ai::ai_chat_send,
            ai::ai_chat_stop,
            ai::ai_chat_resume,
            ai::ai_last_request,
            library::library_status,
            library::library_folder_set,
            library::library_attach,
            library::library_detach,
            library::runbook_step_set,
            applog::app_log_verbose,
            diagbundle::diagnostic_bundle_preview,
            diagbundle::diagnostic_bundle_save,
            diagbundle::crash_report_pending,
            diagbundle::crash_report_preview,
            diagbundle::crash_report_delete,
            diagbundle::crash_report_dismiss,
            diagbundle::problem_report_preview,
            diagbundle::text_report_save,
            diagbundle::open_log_folder,
            mcp::changes::change_list,
            mcp::changes::decide::change_decide,
            mcp::changes::change_plan_rollback,
            mcp::changes::decide::change_read_back,
            mcp::changes::change_export,
            mcp::changes::record::change_record_export,
            mcp::changes::api::api_change_list,
            mcp::changes::api::api_change_decide,
            mcp::changes::api::api_change_rollback,
            mcp::changes::api::api_change_preflight,
            mcp::changes::api::proposal_download,
            diagnose::diagnose_start,
            diagnose::meraki::diagnose_meraki_start,
            diagnose::meraki::diagnose_meraki_proposal,
            diagnose::diagnose_preview,
            diagnose::diagnose_specialists,
            mcp::investigation_list,
            mcp::investigation_decide,
            mcp::investigation_close,
            mcp::live_session_start,
            mcp::live_session_stop,
            diagnose::diagnose_pattern_save,
            diagnose::diagnose_patterns,
            diagnose::diagnose_pattern_delete,
            diagnose::diagnose_cancel,
            diagnose::diagnose_list,
            diagnose::diagnose_get,
            diagnose::diagnose_export_md,
            diagnose::diagnose_export_pdf,
            diagnose::diagnose_propose,
            diagnose::diagnose_clear,
            updater::install_update,
            folder_access::keep_folder_access,
            commands::list_icon_library,
            commands::list_bundled_icons,
            commands::list_stencil_packs,
            commands::remove_stencil_pack,
            commands::diagram_pdf,
            commands::diagram_vsdx,
            commands::save_export,
            commands::pick_export_target,
            commands::pick_export_folder,
            commands::read_import,
            commands::read_spreadsheet,
            commands::save_project_folder,
            commands::save_projects,
            shared::list_shared_projects,
            shared::link_project_folder,
            shared::unlink_project_folder,
            shared::adopt_shared_project,
            workspace_transfer::project_workspace_stamp,
            workspace_transfer::place_imported_project,
            shared::kept_project_status,
            shared::note_kept_seen,
            shared::read_kept_project,
            shared::keep_project,
            shared::keep_project_lock,
            shared::release_project_lock,
            commands::ipc_refused,
            terminal::ssh_open,
            terminal::telnet_open,
            terminal::console_ports,
            terminal::console_open,
            terminal::console_break,
            terminal::ssh_send,
            terminal::terminal_clipboard_text,
            terminal::ssh_resize,
            terminal::ssh_close,
            terminal::ssh_close_all,
            terminal::ssh_sessions,
            terminal::terminal_excerpt,
            terminal::ssh_log_start,
            terminal::ssh_log_stop,
            terminal::ssh_keepalive,
            terminal::ssh_external,
            terminal::ssh_test_credential,
            vault_commands::list_credential_use,
            vault_commands::clear_credential_use,
            vault_commands::export_credential_use,
            vault_commands::remember_vault_key,
            vault_commands::forget_vault_key,
            vault_commands::unlock_vault_from_keychain,
            commands::import_visio,
            commands::import_drawio,
            commands::diagram_pdf_pages,
            commands::get_settings,
            commands::set_setting,
            commands::check_folder_writable,
            commands::start_sweep,
            commands::cancel_sweep,
            commands::describe_subnet,
            commands::local_networks,
            discovery::start_crawl,
            collection::start_collection,
            collection::cancel_collection,
            collection::list_collection_runs,
            collection::collection_run,
            collection::collection_table,
            collection::shadow_report,
            session_shadow::session_engines,
            session_shadow::session_engine_set,
            session_shadow::session_engine_set_many,
            session_shadow::session_engine_switch,
            session_shadow::session_engine_switch_set,
            session_shadow::session_shadow_report,
            session_shadow::session_shadow_export,
            session_shadow::session_shadow_clear,
            collection::collection_topology,
            collection::collection_path,
            collection::collection_diff,
            collection::collection_live,
            collection::collection_raw,
            collection::import_captures,
            cite::cite_resolve,
            cite::cite_coverage,
            timetravel::run_diff,
            timetravel::run_mark_set,
            timetravel::run_timeline,
            timetravel::what_changed,
            whatif::whatif_failure,
            whatif::whatif_change,
            migrate::migrate_sources,
            migrate::migrate_translate,
            asbuilt::asbuilt_data,
            intent::intent_evaluate,
            intent::intent_drafts,
            intent::intent_draft_discard,
            asbuilt::asbuilt_summary,
            incident::incident_report,
            incident::incident_summary,
            query::query_run,
            endpoint_history::endpoint_history,
            endpoint_history::unused_ports,
            connected::connected_devices,
            connected::connected_devices_workbook,
            connected::connected_device_note_set,
            mcp::discovery::discovery_proposals,
            mcp::discovery::discovery_decide,
            mcp::diagram::diagram_requests,
            mcp::diagram::diagram_done,
            mcp::meraki_tools::meraki_live_proposals,
            mcp::meraki_tools::meraki_live_decide,
            discovery::cancel_crawl,
            discovery::ping_from_device,
            discovery::get_device_info,
            discovery::get_device_links,
            neighbours::device_neighbours,
            neighbours::device_neighbours_live,
            discovery::traceroute_from_device,
            discovery::ecmp_leg_from_device,
            discovery::read_snmp_walk,
            discovery::read_nmap_xml,
            discovery::start_backup,
            discovery::cancel_backup,
            discovery::list_backup_devices,
            discovery::list_device_captures,
            discovery::device_capture_history,
            discovery::read_capture,
            discovery::search_backups,
            baselines::list_baselines,
            baselines::save_baseline,
            baselines::delete_baseline,
            baselines::baseline_from_capture,
            baselines::judge_baselines,
            discovery::diff_captures,
            discovery::list_backup_runs,
            discovery::compare_backup_runs,
            discovery::run_backup_checks,
            discovery::read_gateway_arp,
            discovery::identify_sweep_hosts,
            discovery::list_host_keys,
            discovery::clear_host_keys,
            discovery::forget_host_key,
            vault_commands::vault_status,
            vault_commands::create_vault,
            vault_commands::unlock_vault,
            vault_commands::lock_vault,
            vault_commands::discard_vault,
            vault_commands::save_credential,
            meraki::meraki_organizations,
            meraki::meraki_app_key,
            meraki::meraki_app_key_save,
            meraki::meraki_app_key_forget,
            meraki::meraki_networks,
            meraki::meraki_profiles,
            managers::manager_connections,
            managers::manager_connection_save,
            managers::manager_connection_delete,
            managers::manager_connection_forget_pin,
            managers::manager_connection_test,
            managers::manager_connections_before,
            managers::manager_connection_adopt,
            managers::manager_connection_delete_before,
            meraki::meraki_backup,
            meraki::meraki_health_check,
            meraki::meraki_discover,
            meraki_scope::meraki_scope,
            meraki_scope::meraki_scope_set,
            meraki_scope::meraki_scope_clear,
            meraki_scope::meraki_scope_networks,
            meraki_scope::meraki_scope_asked,
            meraki_scope::meraki_scope_allow,
            vault_commands::list_credentials,
            vault_commands::export_vault,
            vault_commands::import_vault,
            vault_commands::export_workspace_vault,
            vault_commands::import_workspace_vault,
            vault_commands::delete_credential,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Corelens")
        .run(move |app, event| {
            if let RunEvent::Exit = event {
                let engine = Arc::clone(&engine_for_exit);
                tauri::async_runtime::block_on(async move { engine.stop().await });
                // The ledger's chains signed as they are left, or, with the
                // vault locked, each saying a checkpoint is owed.
                mcp::ledger_sign::checkpoint_all(&app.state::<AppState>(), "close");
            }
        });
}
