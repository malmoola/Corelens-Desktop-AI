//! How often a window's page is loaded again after its process ended, and
//! what the person is asked when that stops.
//!
//! The system ends a page's process that crashes or takes more memory than
//! it allows, and the window's page is then loaded again (`reload_ended_page`
//! in `main.rs`). A page whose process ends every time it starts would be
//! loaded again without end: a graphics driver the system's web view cannot
//! draw with, a process that fails as it is launched. About once a second,
//! the window flickering, a line in the log and a thread for each. So the
//! loading again has a bound: a few times in a short while, and then the
//! window is left as it is, the log says so once, and the person is asked
//! whether to start the application again.
//!
//! The same question is asked where loading again cannot help at all: on
//! Windows, when the whole of the system's web view has ended and not one
//! page's process.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A window's page is loaded again at most this many times within `WITHIN`.
pub const MOST: usize = 3;
/// See `MOST`. A page that lives longer than this between endings is one
/// that works, and is loaded again each time.
pub const WITHIN: Duration = Duration::from_secs(30);

/// What to do with a window whose page has just ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Load its page again.
    LoadAgain,
    /// Leave it: its page was loaded again `MOST` times within `WITHIN`
    /// and has ended once more.
    Leave,
}

/// When each window's page was last loaded again after an ending, for as
/// long as that matters.
#[derive(Debug, Default)]
pub struct Endings {
    loaded_again: HashMap<String, VecDeque<Instant>>,
}

impl Endings {
    /// A window's page has ended at `now`: what to do with it. Counted for
    /// each window apart.
    pub fn ended(&mut self, window: &str, now: Instant) -> Next {
        // Only windows loaded again a moment ago are kept, so the list is
        // as long as the windows that are ending now, whatever their names.
        self.loaded_again.retain(|label, times| {
            while times
                .front()
                .is_some_and(|then| now.saturating_duration_since(*then) >= WITHIN)
            {
                times.pop_front();
            }
            !times.is_empty() || label == window
        });
        let times = self.loaded_again.entry(window.to_string()).or_default();
        if times.len() >= MOST {
            return Next::Leave;
        }
        times.push_back(now);
        Next::LoadAgain
    }
}

fn endings() -> &'static Mutex<Endings> {
    static E: OnceLock<Mutex<Endings>> = OnceLock::new();
    E.get_or_init(|| Mutex::new(Endings::default()))
}

/// A window's page has ended now: whether to load it again.
///
/// Never waits and never fails: where the list cannot be had, the page is
/// loaded again, which is what happened before there was a bound.
pub fn next(window: &str) -> Next {
    match endings().try_lock() {
        Ok(mut list) => list.ended(window, Instant::now()),
        Err(_) => Next::LoadAgain,
    }
}

/// Why the person is asked whether to start the application again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Why {
    /// A window's page ended each time it was loaded again.
    PageKeepsEnding,
    /// The whole of the system's web view ended, and every window with it.
    WebViewGone,
}

impl Why {
    /// What the person is told, ending in the question.
    pub fn said(self) -> String {
        let what = match self {
            Why::PageKeepsEnding => format!(
                "This window's page ended each time it was loaded again, {MOST} times in {} seconds, so it has been left as it is.",
                WITHIN.as_secs()
            ),
            Why::WebViewGone => "The part of the system that draws this application's windows has stopped, and they stay as they are until the application is started again.".to_string(),
        };
        format!("{what}\n\nStart Corelens Desktop AI again? What was saved is kept. The application's log on this computer says what happened.")
    }
}

/// Whether the question is on the screen now.
static ASKING: AtomicBool = AtomicBool::new(false);

/// Asks the person, in a message box of the system's own, whether to start
/// the application again, and does if they say so. The window's page cannot
/// ask: it is what ended.
///
/// One question at a time, however many windows report the same thing in
/// the same moment. Never waits: the box is put up from the event loop's
/// own turn and answered on a thread of its own.
pub fn offer_to_start_again(webview: &tauri::Webview, why: Why) {
    use tauri::Manager;
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = webview.app_handle().clone();
    app.dialog()
        .message(why.said())
        .title("Corelens Desktop AI")
        .kind(MessageDialogKind::Warning)
        .parent(&webview.window())
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Start again".to_string(),
            "Not now".to_string(),
        ))
        .show(move |start_again| {
            ASKING.store(false, Ordering::SeqCst);
            if start_again {
                crate::applog::info(
                    "window",
                    "the application is started again, as asked for in the message about its window",
                );
                app.restart();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn a_page_that_ends_is_loaded_again() {
        let mut list = Endings::default();
        assert_eq!(list.ended("main", Instant::now()), Next::LoadAgain);
    }

    #[test]
    fn a_page_that_ends_each_time_it_is_loaded_again_is_left_after_three_times() {
        let mut list = Endings::default();
        let start = Instant::now();
        // One ending a second, as a page that cannot be drawn gives.
        assert_eq!(list.ended("main", at(start, 0)), Next::LoadAgain);
        assert_eq!(list.ended("main", at(start, 1)), Next::LoadAgain);
        assert_eq!(list.ended("main", at(start, 2)), Next::LoadAgain);
        assert_eq!(list.ended("main", at(start, 3)), Next::Leave);
        // And it stays left for as long as the three are recent, were
        // something else to load it again.
        assert_eq!(list.ended("main", at(start, 4)), Next::Leave);
        assert_eq!(list.ended("main", at(start, 29)), Next::Leave);
    }

    #[test]
    fn a_window_left_alone_for_a_while_is_loaded_again_the_next_time() {
        let mut list = Endings::default();
        let start = Instant::now();
        for second in 0..3 {
            assert_eq!(list.ended("main", at(start, second)), Next::LoadAgain);
        }
        assert_eq!(list.ended("main", at(start, 3)), Next::Leave);
        // Thirty seconds after the first of the three, that one no longer
        // counts.
        assert_eq!(list.ended("main", at(start, 30)), Next::LoadAgain);
        // The other two still do, with this one: three again.
        assert_eq!(list.ended("main", at(start, 30)), Next::Leave);
        // Long after, all is forgotten.
        assert_eq!(list.ended("main", at(start, 600)), Next::LoadAgain);
    }

    #[test]
    fn a_page_that_lives_between_endings_is_loaded_again_every_time() {
        // The system ending a page that grew too large, again and again,
        // minutes apart: each is its own event.
        let mut list = Endings::default();
        let start = Instant::now();
        for ending in 0..50 {
            assert_eq!(
                list.ended("main", at(start, ending * WITHIN.as_secs())),
                Next::LoadAgain,
                "ending {ending}"
            );
        }
    }

    #[test]
    fn each_window_is_counted_apart() {
        let mut list = Endings::default();
        let start = Instant::now();
        for second in 0..3 {
            assert_eq!(list.ended("main", at(start, second)), Next::LoadAgain);
        }
        assert_eq!(list.ended("main", at(start, 3)), Next::Leave);
        // A dock's window whose page ends in the same moment is its own.
        assert_eq!(list.ended("dock-1", at(start, 3)), Next::LoadAgain);
        assert_eq!(list.ended("main", at(start, 4)), Next::Leave);
    }

    #[test]
    fn the_list_is_no_longer_than_the_windows_ending_now() {
        let mut list = Endings::default();
        let start = Instant::now();
        for window in 0..500 {
            list.ended(&format!("dock-{window}"), at(start, window));
        }
        // Thirty seconds of windows, one a second, are remembered; the 470
        // before them are not.
        assert!(
            list.loaded_again.len() <= WITHIN.as_secs() as usize,
            "{}",
            list.loaded_again.len()
        );
        assert_eq!(list.ended("main", at(start, 10_000)), Next::LoadAgain);
        assert_eq!(list.loaded_again.len(), 1);
    }

    #[test]
    fn a_clock_that_reads_earlier_does_not_fail() {
        let mut list = Endings::default();
        let start = Instant::now() + Duration::from_secs(100);
        assert_eq!(list.ended("main", start), Next::LoadAgain);
        assert_eq!(
            list.ended("main", start - Duration::from_secs(50)),
            Next::LoadAgain
        );
    }

    #[test]
    fn the_person_is_told_what_happened_and_asked_one_thing() {
        for why in [Why::PageKeepsEnding, Why::WebViewGone] {
            let said = why.said();
            assert!(
                said.ends_with("The application's log on this computer says what happened."),
                "{said}"
            );
            assert_eq!(said.matches('?').count(), 1, "{said}");
            assert!(said.contains("Start Corelens Desktop AI again?"), "{said}");
            assert!(said.contains("What was saved is kept."), "{said}");
        }
        // The bound is said in the numbers it is kept in.
        let said = Why::PageKeepsEnding.said();
        assert!(said.contains("3 times in 30 seconds"), "{said}");
    }
}
