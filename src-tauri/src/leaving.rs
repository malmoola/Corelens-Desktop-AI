//! Nothing that ends the window ends it over unsaved work.
//!
//! The document that is open lives in the page: what was drawn since the
//! last save is nowhere else. So closing the window, quitting and installing an
//! update each ask the page first
//! ([`EVENT`], answered with [`leaving_answer`]). The page writes its copy
//! for recovery, saves what is not saved, and answers whether the window may
//! go. Where the save fails or does not end, the page asks the person, and
//! the window waits for what they say.
//!
//! A page that says nothing may not hold the window for ever. One with
//! nothing unsaved, by its own last word ([`leaving_note`]), is let go
//! shortly; for one with unsaved work the person is asked in a message box
//! of the system's own, since the page cannot ask.

use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::commands::AppState;

type CmdResult<T> = Result<T, String>;

/// Asks the page whether the window may go: an [`Ask`].
pub const EVENT: &str = "corelens://leaving";

/// How long the terminal's sessions are given to end before the window goes.
const SESSIONS_END: Duration = Duration::from_secs(5);

/// How long a page with unsaved work is given to say anything at all. Its
/// own limit for a save is five seconds, after which it asks the person and
/// says that it is asking.
pub const ANSWER: Duration = Duration::from_secs(10);
/// The same for a page that has said it has nothing unsaved.
pub const NOTHING_UNSAVED: Duration = Duration::from_secs(2);
/// How long the running checks are given to stop before the window goes.
const CHECKS_STOP: Duration = Duration::from_secs(5);

/// The menu item that quits, on a Mac.
const QUIT_ITEM: &str = "corelens-quit";

/// What the window is about to go for.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// The window's own close button.
    Close,
    /// Quitting from the menu or the keyboard.
    Quit,
    /// An update that is about to be installed.
    Update,
}

/// The question as the page gets it. Its answer names the same turn.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub turn: u64,
    pub why: Why,
}

/// What the page says.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Said {
    /// Nothing is unsaved, or the person closes without saving it.
    Go,
    /// The person keeps the window open.
    Stay,
    /// The person is being asked: wait for them.
    Asking,
}

#[derive(Default)]
struct Inner {
    /// What the page last said it has: `None` until a page listens, then
    /// whether it holds unsaved work.
    unsaved: Option<bool>,
    turn: u64,
    answer: Option<watch::Sender<Option<Said>>>,
    /// When the page was first asked without having said anything since: a
    /// close button pressed again does not give a silent page more time.
    silent_since: Option<Instant>,
    /// The system's own message box is up.
    asking_natively: bool,
}

/// One question to the page at a time.
#[derive(Default)]
pub struct Leaving(Mutex<Inner>);

/// A question that was put to the page.
struct Put {
    ask: Ask,
    answer: watch::Receiver<Option<Said>>,
    until: Instant,
    unsaved: bool,
}

impl Leaving {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        // A poisoned lock holds plain values, none of them half written.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The page is listening, and has unsaved work or none.
    pub fn note(&self, unsaved: bool) {
        self.inner().unsaved = Some(unsaved);
    }

    /// The page's answer. One to an earlier question is not an answer to
    /// this one.
    pub fn answered(&self, turn: u64, said: Said) {
        let mut inner = self.inner();
        if inner.turn != turn {
            return;
        }
        inner.silent_since = None;
        if let Some(answer) = &inner.answer {
            let _ = answer.send(Some(said));
        }
    }

    /// The next question. A question before it is over with: whoever waits
    /// for that one hears that the window stays.
    fn put(&self, why: Why) -> Option<Put> {
        let mut inner = self.inner();
        let unsaved = inner.unsaved?;
        inner.turn += 1;
        let (tell, answer) = watch::channel(None);
        inner.answer = Some(tell);
        let since = *inner.silent_since.get_or_insert_with(Instant::now);
        Some(Put {
            ask: Ask {
                turn: inner.turn,
                why,
            },
            answer,
            until: since + if unsaved { ANSWER } else { NOTHING_UNSAVED },
            unsaved,
        })
    }

    fn over(&self) {
        self.inner().silent_since = None;
    }
}

/// Whether the window may go. `ask` puts the question to the page,
/// `natively` to the person, in a message box, where the page is silent.
async fn may_leave_by<F: Future<Output = bool>>(
    leaving: &Leaving,
    why: Why,
    ask: impl FnOnce(Ask),
    natively: impl FnOnce() -> F,
) -> bool {
    if leaving.inner().asking_natively {
        // The person is looking at that question already.
        return false;
    }
    let Some(mut put) = leaving.put(why) else {
        // No page has started yet: there is nothing it could lose.
        return true;
    };
    ask(put.ask);
    let mut limit = Some(put.until);
    loop {
        let heard = match limit {
            Some(until) => match tokio::time::timeout_at(until, put.answer.changed()).await {
                Ok(heard) => heard,
                Err(_) => break,
            },
            None => put.answer.changed().await,
        };
        if heard.is_err() {
            // Another question has taken this one's place.
            return false;
        }
        match *put.answer.borrow_and_update() {
            Some(Said::Go) => return true,
            Some(Said::Stay) => return false,
            // The person's own time, without a limit.
            Some(Said::Asking) => limit = None,
            None => {}
        }
    }
    if !put.unsaved {
        leaving.over();
        return true;
    }
    leaving.inner().asking_natively = true;
    let answer = {
        let person = natively();
        tokio::pin!(person);
        loop {
            tokio::select! {
                go = &mut person => break go,
                heard = put.answer.changed() => {
                    // The page came to itself and saved. Only that is
                    // taken from it: the person is being asked the rest.
                    if heard.is_ok() && *put.answer.borrow_and_update() == Some(Said::Go) {
                        break true;
                    }
                    if heard.is_err() {
                        break (&mut person).await;
                    }
                }
            }
        }
    };
    let mut inner = leaving.inner();
    inner.asking_natively = false;
    inner.silent_since = None;
    answer
}

/// Whether the window may go for `why`: the page has nothing unsaved, or
/// has saved it, or the person goes without saving.
pub async fn may_leave(app: &AppHandle, why: Why) -> bool {
    let leaving = app.state::<Leaving>();
    may_leave_by(
        &leaving,
        why,
        |ask| {
            let _ = app.emit_to(crate::MAIN_WINDOW, EVENT, ask);
        },
        || ask_natively(app.clone()),
    )
    .await
}

/// The question the page did not answer, in a message box of the system's.
async fn ask_natively(app: AppHandle) -> bool {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    crate::applog::warn(
        "window",
        "the page did not answer whether the window may close; the person is asked",
    );
    let (tell, told) = tokio::sync::oneshot::channel();
    let mut question = app
        .dialog()
        .message(
            "The window does not answer, so what was changed last could not be saved.\n\nWhat Corelens kept of it is offered when the project is next opened.",
        )
        .title("Corelens Desktop AI")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Close without saving".to_string(),
            "Keep open".to_string(),
        ));
    if let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) {
        question = question.parent(&window);
    }
    question.show(move |go| {
        let _ = tell.send(go);
    });
    told.await.unwrap_or(false)
}

/// Runs `work` on a thread and a clock of its own.
///
/// The threads the commands share can all be held, by files on a server that
/// has stopped answering or by anything else, and what waits its turn there
/// is then never begun. The limits a silent page is held to are worth
/// nothing if they are counted on one of those.
fn on_a_thread_of_its_own(work: impl Future<Output = ()> + Send + 'static) {
    let begun = std::thread::Builder::new()
        .name("leaving".into())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
            {
                Ok(clock) => clock.block_on(work),
                Err(e) => crate::applog::warn("window", &format!("the window was not let go: {e}")),
            }
        });
    if let Err(e) = begun {
        crate::applog::warn("window", &format!("the window was not let go: {e}"));
    }
}

/// Closes the window, or quits, once the page has let it go.
pub fn leave(app: &AppHandle, why: Why) {
    let app = app.clone();
    on_a_thread_of_its_own(async move {
        if !may_leave(&app, why).await {
            return;
        }
        // Checking stops before the process ends.
        let engine = std::sync::Arc::clone(&app.state::<AppState>().engine);
        let _ = tokio::time::timeout(CHECKS_STOP, engine.stop()).await;
        // The terminal's sessions are ended where they are, not dropped.
        let sessions = std::sync::Arc::clone(&app.state::<AppState>().sessions);
        let left = sessions.end_all(SESSIONS_END).await;
        if left > 0 {
            crate::applog::warn(
                "window",
                &format!("{left} terminal session(s) had not ended when the window went"),
            );
        }
        // A script still running on a Windows server is ended there: its
        // server would keep it running with nothing waiting for it.
        let left = crate::windows::end_all(SESSIONS_END).await;
        if left > 0 {
            crate::applog::warn(
                "window",
                &format!("{left} script(s) on a Windows server had not been ended there when the window went"),
            );
        }
        match app.get_webview_window(crate::MAIN_WINDOW) {
            // Its going takes the dock's window with it, and with the last
            // window the application ends.
            Some(window) if why == Why::Close => {
                if let Err(e) = window.destroy() {
                    crate::applog::warn("window", &format!("the window did not close: {e}"));
                    app.exit(0);
                }
            }
            _ => app.exit(0),
        }
    });
}

/// The menu a Mac shows, with a Quit of this application's own.
///
/// The system's Quit item ends the process from inside the system's code,
/// past the page and whatever is unsaved in it. This one, with the same
/// words and Cmd+Q, asks first as the close button does.
pub fn menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem};
    let menu = Menu::default(app)?;
    if let Some(own) = menu
        .items()?
        .first()
        .and_then(|item| item.as_submenu().cloned())
    {
        // The last item of the application's own menu is the system's Quit.
        if let Some(last) = own.items()?.len().checked_sub(1) {
            own.remove_at(last)?;
        }
        let name = &app.package_info().name;
        own.append(&MenuItem::with_id(
            app,
            QUIT_ITEM,
            format!("Quit {name}"),
            true,
            Some("CmdOrCtrl+Q"),
        )?)?;
    }
    Ok(menu)
}

/// A press on [`menu`].
pub fn menu_pressed(app: &AppHandle, event: tauri::menu::MenuEvent) {
    if event.id().as_ref() == QUIT_ITEM {
        leave(app, Why::Quit);
    }
}

/// The page listens for [`EVENT`], and has unsaved work or none.
#[tauri::command]
pub fn leaving_note(leaving: State<'_, Leaving>, unsaved: bool) -> CmdResult<()> {
    leaving.note(unsaved);
    Ok(())
}

/// The page's answer to [`EVENT`].
#[tauri::command]
pub fn leaving_answer(leaving: State<'_, Leaving>, turn: u64, said: Said) -> CmdResult<()> {
    leaving.answered(turn, said);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// The person is not to be asked in this test.
    async fn nobody() -> bool {
        panic!("the person was asked in a message box")
    }

    /// One question to a page that answers with `says`, each after a wait.
    async fn asked(unsaved: bool, says: &[(u64, Said)], person: Option<bool>) -> (bool, Duration) {
        let leaving = Arc::new(Leaving::default());
        leaving.note(unsaved);
        let start = Instant::now();
        let says = says.to_vec();
        let page = Arc::clone(&leaving);
        let go = may_leave_by(
            &leaving,
            Why::Close,
            move |ask| {
                tokio::spawn(async move {
                    for (after, said) in says {
                        tokio::time::sleep(Duration::from_secs(after)).await;
                        page.answered(ask.turn, said);
                    }
                });
            },
            || async move { person.expect("the person was asked in a message box") },
        )
        .await;
        (go, start.elapsed())
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn the_window_goes_once_the_page_has_saved_and_stays_when_told_to() {
        let (go, took) = asked(true, &[(3, Said::Go)], None).await;
        assert!(go && took == Duration::from_secs(3), "{go} {took:?}");
        assert!(!asked(true, &[(1, Said::Stay)], None).await.0);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_person_who_is_being_asked_has_all_the_time_they_want() {
        let day = 24 * 60 * 60;
        let (go, took) = asked(true, &[(5, Said::Asking), (day, Said::Go)], None).await;
        assert!(go && took >= Duration::from_secs(day), "{go} {took:?}");
        let (go, _) = asked(true, &[(5, Said::Asking), (day, Said::Stay)], None).await;
        assert!(!go);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_page_that_never_answers_does_not_hold_the_window_for_ever() {
        // Nothing unsaved by its own word: gone shortly, nobody asked.
        assert_eq!(asked(false, &[], None).await, (true, NOTHING_UNSAVED));
        // Unsaved work in it: the person says, and is heard.
        assert_eq!(asked(true, &[], Some(true)).await, (true, ANSWER));
        assert_eq!(asked(true, &[], Some(false)).await, (false, ANSWER));
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_window_whose_page_has_not_started_closes_at_once() {
        let leaving = Leaving::default();
        assert!(may_leave_by(&leaving, Why::Close, |_| panic!("asked"), nobody).await);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_second_press_asks_anew_and_gives_a_silent_page_no_more_time() {
        let leaving = Arc::new(Leaving::default());
        leaving.note(true);
        let start = Instant::now();
        let first = {
            let leaving = Arc::clone(&leaving);
            tokio::spawn(async move { may_leave_by(&leaving, Why::Update, |_| (), nobody).await })
        };
        tokio::time::sleep(Duration::from_secs(4)).await;
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let go = may_leave_by(
            &leaving,
            Why::Close,
            |ask| assert_eq!(ask.turn, 2),
            || async move {
                count.fetch_add(1, Ordering::SeqCst);
                true
            },
        )
        .await;
        assert!(go);
        assert_eq!(
            start.elapsed(),
            ANSWER,
            "the silence is counted from the first press"
        );
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert!(!first.await.unwrap(), "the question before is over with");
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn an_answer_to_an_earlier_question_answers_nothing() {
        let leaving = Arc::new(Leaving::default());
        leaving.note(true);
        let _ = leaving.put(Why::Update);
        let page = Arc::clone(&leaving);
        let go = may_leave_by(
            &leaving,
            Why::Close,
            move |ask| {
                page.answered(ask.turn - 1, Said::Go);
                page.answered(ask.turn, Said::Stay);
            },
            nobody,
        )
        .await;
        assert!(!go);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_page_that_comes_to_itself_and_saves_lets_the_window_go() {
        let leaving = Arc::new(Leaving::default());
        leaving.note(true);
        let page = Arc::clone(&leaving);
        let go = may_leave_by(
            &leaving,
            Why::Close,
            move |ask| {
                tokio::spawn(async move {
                    tokio::time::sleep(ANSWER + Duration::from_secs(5)).await;
                    page.answered(ask.turn, Said::Asking);
                    page.answered(ask.turn, Said::Go);
                });
            },
            std::future::pending::<bool>,
        )
        .await;
        assert!(go);
        // And the next question starts with its own time.
        assert!(!leaving.inner().asking_natively);
        assert!(leaving.inner().silent_since.is_none());
    }

    /// Every thread the commands share is held by something that does not
    /// end; the page is silent. The limit runs out all the same, and the
    /// window goes.
    #[test]
    fn the_limits_hold_with_every_shared_thread_held() {
        let shared = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let (begun, holds) = std::sync::mpsc::channel();
        shared.spawn(async move {
            begun.send(()).unwrap();
            let _ = held.recv();
        });
        holds.recv().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let _in_the_shared_one = shared.enter();
        on_a_thread_of_its_own(async move {
            let leaving = Leaving::default();
            leaving.note(false);
            let _ = tell.send(may_leave_by(&leaving, Why::Close, |_| (), nobody).await);
        });
        let went = told.recv_timeout(NOTHING_UNSAVED * 10);
        let_go.send(()).unwrap();
        assert_eq!(went, Ok(true));
        // The close button and Quit go that way.
        let source = include_str!("leaving.rs");
        let leave = &source[source.find("pub fn leave(").unwrap()..];
        let leave = &leave[..leave.find("\n}\n").unwrap()];
        assert!(leave.contains("on_a_thread_of_its_own(") && !leave.contains("async_runtime"));
    }

    /// Whatever ends the window or replaces the application asks the page
    /// first, and before the step that cannot be taken back.
    #[test]
    fn everything_that_ends_the_window_asks_the_page_first() {
        let body = |file: &'static str, head: &str| {
            let rest = &file[file.find(head).unwrap_or_else(|| panic!("{head}"))..];
            &rest[..rest.find("\n}\n").unwrap_or(rest.len())]
        };
        let update = body(include_str!("updater.rs"), "pub async fn install_update(");
        let asks = update
            .find("may_leave(")
            .expect("installing an update asks nobody");
        let step = update.find(".install(").expect("the install");
        assert!(asks < step, "installing an update asks after it installs");
        let main = include_str!("main.rs");
        let close = &main[main
            .find("WindowEvent::CloseRequested")
            .expect("the close button")..];
        let close = &close[..close.find("WindowEvent::Destroyed").expect("its end")];
        assert!(
            close.contains("prevent_close()") && close.contains("leaving::leave("),
            "{close}"
        );
    }
}
