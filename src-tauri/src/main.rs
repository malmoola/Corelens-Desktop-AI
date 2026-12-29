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
mod page_endings;
mod pdf;
mod ratelimit;
mod shapeconv;
#[cfg(test)]
mod source_scan;
mod spreadsheet;
mod stencil_cache;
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
mod device_port;
mod device_wait;
mod diagnose;
mod discovery;
mod endpoint_history;
mod folder_access;
mod goback;
mod incident;
mod intent;
mod kept;
mod leaving;
mod library;
mod licence;
mod live_compare;
mod managers;
mod mcp;
mod memory;
mod meraki;
mod meraki_scope;
mod migrate;
mod neighbours;
mod plan;
mod policy;
mod query;
mod samples;
mod shared;
mod sweep_store;
mod terminal;
mod timetravel;
mod updater;
mod vault_commands;
mod whatif;
mod windows;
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
                    .title("Corelens Desktop AI")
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
/// page loaded again. Not without end: a page that has ended each time it
/// was loaded again, a few times in a short while, is left as it is, the
/// line says so, and the person is asked whether to start the application
/// again (`page_endings`).
///
/// The lock is only tried, never waited for: this runs on the main thread,
/// and a line saying less is better than a window that stays empty. The
/// reload is asked for from another thread for the same reason: it then
/// reaches the window as any other request does, in the event loop's own
/// turn, instead of from inside whatever the loop was doing when the
/// system reported the process gone.
///
/// The runtime reports this on macOS only. On Linux and Windows the system's
/// own web view is asked instead (`watch_web_content`).
#[cfg_attr(
    not(any(target_os = "macos", target_os = "linux", windows)),
    allow(dead_code)
)]
fn reload_ended_page(webview: &tauri::Webview) {
    // What the application holds itself of what was going on. Each is a
    // short look at a registry; where one cannot be had at once the line
    // says less.
    let page = webview
        .try_state::<AppState>()
        .map(|state| applog::EndedPage {
            project_open: state
                .open_project
                .try_lock()
                .is_ok_and(|open| open.is_some()),
            monitoring: state
                .session_id
                .try_lock()
                .is_ok_and(|session| session.is_some()),
            jobs: state.jobs.count_now(),
            shells: state.sessions.count(),
        })
        .unwrap_or_default();
    let next = page_endings::next(webview.label());
    applog::web_content_ended(webview.label(), page, next == page_endings::Next::LoadAgain);
    if next == page_endings::Next::Leave {
        page_endings::offer_to_start_again(webview, page_endings::Why::PageKeepsEnding);
        return;
    }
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

/// Asks the system's web view to say when a window's web content process
/// ends, where the runtime does not pass that on: WebKitGTK's
/// `web-process-terminated` on Linux and WebView2's `ProcessFailed` on
/// Windows. Each then does what the Mac build does: one line in the log and
/// the page loaded again. Without it a window whose process was ended stayed
/// a still picture of the page on Linux, with nothing in the log. Where
/// loading again cannot help (WebView2 itself gone), the person is asked
/// whether to start the application again.
///
/// Asked for every web view as it is made, the main window's and a dock
/// window's alike.
#[cfg(any(target_os = "linux", windows))]
fn watch_web_content(webview: &tauri::Webview) {
    let page = webview.clone();
    let asked = webview.with_webview(move |platform| {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::WebViewExt;
            // Whatever the reason given (a crash, more memory than WebKit
            // allows a page, ended by request): the page is gone either way.
            platform
                .inner()
                .connect_web_process_terminated(move |_, _| reload_ended_page(&page));
        }
        #[cfg(windows)]
        {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                COREWEBVIEW2_PROCESS_FAILED_KIND,
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
                COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
            };
            let label = page.label().to_string();
            let handler =
                webview2_com::ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    // SAFETY: `args` is the live argument object WebView2
                    // hands this callback, and `kind` outlives the call.
                    unsafe { args.ProcessFailedKind(&mut kind)? };
                    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                        || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED
                    {
                        // The page's own process, or that of the frame every
                        // message to the backend passes: WebView2 starts a
                        // new one and shows its own error page until the
                        // page is loaded again.
                        reload_ended_page(&page);
                    } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                        // The whole of WebView2 is gone and this view with
                        // it: loading again cannot bring it back, and the
                        // window can say nothing. Said in the log, and the
                        // person is asked, in a message box of the system's
                        // own, whether to start the application again.
                        applog::warn(
                            "window",
                            "the system's web view ended altogether: the application has to be started again",
                        );
                        page_endings::offer_to_start_again(
                            &page,
                            page_endings::Why::WebViewGone,
                        );
                    }
                    // Anything else (a page that stopped answering, a helper
                    // process) WebView2 recovers from by itself.
                    Ok(())
                }));
            let mut token = 0_i64;
            // SAFETY: called on the thread that owns the web view, which is
            // where `with_webview` runs this; the controller is the live one
            // of this window and `token` outlives the call.
            let registered = unsafe {
                platform
                    .controller()
                    .CoreWebView2()
                    .and_then(|core| core.add_ProcessFailed(&handler, &mut token))
            };
            if let Err(e) = registered {
                applog::warn(
                    "window",
                    &format!("{label}: a page process that ends will not be noticed: {e}"),
                );
            }
        }
    });
    if let Err(e) = asked {
        applog::warn(
            "window",
            &format!("a page process that ends will not be noticed: {e}"),
        );
    }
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
    if let Err(e) = plan::store::close_interrupted(conn) {
        applog::warn("plan", &format!("could not close interrupted plans: {e}"));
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
    // but MCP on stdout.
    if std::env::args().skip(1).any(|a| a == "--mcp") {
        if let Err(e) = corelens_mcp::run_stdio(&db::data_dir()) {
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
    let data_dir = db::data_dir();
    applog::init(&data_dir);
    let db_path = data_dir.join(db::DB_FILE);
    // The data as another version left it is copied whole before this
    // version's schema steps run on it: what going back to that version
    // can put back.
    //
    // First, what the last run left unfinished there: a going-back whose
    // installer never handed the data to the earlier version has the data
    // it set aside put back, and data set aside that was asked for is made
    // the data again, before anything else opens it. Only by the one copy
    // of the application running: a second start, which goes no further
    // than bringing the first forward, leaves what the first may be in
    // the middle of alone.
    let unfinished = kept::alone(&data_dir)
        .then(|| kept::at_start(&data_dir, &db_path, env!("CARGO_PKG_VERSION"), db::now_ms()))
        .flatten();
    let before = kept::before_opening(&data_dir, &db_path, env!("CARGO_PKG_VERSION"), db::now_ms());
    let conn = db::open(&db_path).expect("could not open the local Corelens database");
    let ledger_keys = mcp::ledger_sign::SigningKeys::keychain();
    if let Some(note) = &unfinished {
        if note.what == kept::What::PutBackAsAsked {
            ledger_keys.other_data();
        }
        applog::warn(
            "kept",
            &format!(
                "at start: {:?}{}",
                note.what,
                note.why
                    .as_deref()
                    .map(|why| format!(" ({why})"))
                    .unwrap_or_default()
            ),
        );
        kept::on_record(&conn, note, env!("CARGO_PKG_VERSION"));
    }
    match &before.outcome {
        kept::Outcome::Nothing => {}
        kept::Outcome::Kept(copy) => applog::info(
            "kept",
            &format!(
                "a copy of the data was kept before this version first opened it ({} bytes, schema {})",
                copy.bytes, copy.schema
            ),
        ),
        // Not fatal: a start that refuses to happen is worse than one
        // with nothing to go back to.
        kept::Outcome::Missed(why) => applog::warn(
            "kept",
            &format!("no copy of the data was kept before this version first opened it: {why}"),
        ),
    }
    if let Err(e) = kept::opened(&conn, env!("CARGO_PKG_VERSION"), before.another) {
        applog::warn(
            "kept",
            &format!("which version opened the data could not be written down: {e}"),
        );
    }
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
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    // The system ends a web content process that crashes or takes too much
    // memory. Said in the log, and the page loaded again, which is all the
    // runtime does when nothing is registered here; the page that starts
    // asks which project was open and opens it again.
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(reload_ended_page);
    // Linux and Windows: the runtime does not report it, so each web view
    // is asked as it is made.
    #[cfg(any(target_os = "linux", windows))]
    let builder = builder.plugin(
        tauri::plugin::Builder::<tauri::Wry>::new("web-content-watch")
            .on_webview_ready(|webview| watch_web_content(&webview))
            .build(),
    );
    // A Mac's Quit goes past every window: it is one of our own there, which
    // asks the page first as the close button does.
    let builder = if cfg!(target_os = "macos") {
        builder
            .menu(leaving::menu)
            .on_menu_event(leaving::menu_pressed)
    } else {
        builder
    };
    builder
        .manage(leaving::Leaving::default())
        .manage(updater::Pending::default())
        .manage(mcp::McpState::default())
        .manage(mcp::changes::ChangeHub::default())
        .manage(mcp::changes::api::ApiHub::default())
        .manage(plan::PlanHub::default())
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
            ledger_keys,
            licence: licensing,
            drafts: Default::default(),
        })
        .setup(move |app| {
            // An administrator's policy, before anything it governs starts.
            policy::load();
            // Only the copy that stays gets this far.
            if let Ok(conn) = app.state::<AppState>().db.lock() {
                after_the_last_process(&conn);
                shared::known_as(&conn);
                device_wait::load(&conn);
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
            // sleeps until then.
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
                // What is not saved yet is only in the page: the page is
                // asked, saves it, and lets the window go. The checks are
                // stopped then, before the process ends.
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    leaving::leave(window.app_handle(), leaving::Why::Close);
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
            commands::traceroute_now,
            commands::open_external_url,
            commands::open_attachment,
            commands::start_validation,
            commands::stop_validation,
            commands::update_validation,
            commands::session_status,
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
            leaving::leaving_note,
            leaving::leaving_answer,
            commands::window_full_screen,
            commands::log_client_error,
            commands::log_page_note,
            updater::check_for_update,
            goback::previous_version_check,
            goback::go_back,
            goback::kept_data,
            goback::kept_copy_delete,
            goback::set_aside_delete,
            goback::go_back_cancel,
            goback::set_aside_put_back,
            goback::set_aside_put_back_cancel,
            goback::kept_note_read,
            policy::admin_policy,
            mcp::mcp_status,
            mcp::mcp_set_enabled,
            mcp::mcp_allowed_notice_dismiss,
            mcp::mcp_activity,
            mcp::mcp_clear_activity,
            mcp::mcp_change_record,
            mcp::mcp_activity_export,
            mcp::audit_verify,
            mcp::audit_sign,
            mcp::audit_sign_from_here,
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
            ai::ai_context_load,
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
            plan::plan_list,
            plan::plan_decide,
            plan::plan_continue,
            plan::plan_stop,
            plan::plan_undo,
            ai::job::job_state_get,
            ai::job::job_state_clear,
            mcp::changes::api::proposal_download,
            diagnose::diagnose_start,
            diagnose::meraki::diagnose_meraki_start,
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
            collection::collection_topology,
            collection::collection_path,
            collection::collection_live,
            collection::collection_raw,
            collection::import_captures,
            cite::cite_resolve,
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
            discovery::device_capture_history,
            discovery::read_capture,
            discovery::search_backups,
            baselines::list_baselines,
            baselines::save_baseline,
            baselines::delete_baseline,
            baselines::baseline_from_capture,
            baselines::judge_baselines,
            discovery::diff_captures,
            live_compare::compare_capture_live,
            live_compare::keep_live_capture,
            live_compare::discard_live_capture,
            discovery::list_backup_runs,
            discovery::compare_backup_runs,
            discovery::run_backup_checks,
            discovery::read_gateway_arp,
            discovery::identify_sweep_hosts,
            device_port::device_run_port,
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
            meraki_scope::meraki_scope_networks,
            meraki_scope::meraki_scope_asked,
            meraki_scope::meraki_scope_allow,
            vault_commands::list_credentials,
            vault_commands::export_vault,
            vault_commands::import_vault,
            vault_commands::check_vault_passphrase,
            vault_commands::export_workspace_vault,
            vault_commands::import_workspace_vault,
            vault_commands::delete_credential,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Corelens")
        .run(move |app, event| {
            if let RunEvent::Exit = event {
                // The background workers end at their next wait.
                mcp::forward::stop();
                app.state::<mcp::changes::ChangeHub>()
                    .investigations
                    .stop_clock();
                let engine = Arc::clone(&engine_for_exit);
                tauri::async_runtime::block_on(async move { engine.stop().await });
                // The ledger's chains signed as they are left, or, with the
                // vault locked, each saying a checkpoint is owed.
                mcp::ledger_sign::checkpoint_all(&app.state::<AppState>(), "close");
            }
        });
}
