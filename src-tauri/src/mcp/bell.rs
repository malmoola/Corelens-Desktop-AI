//! A worker's bell: the worker sleeps on it while it has nothing to do,
//! with no timer and no look at the database, and the code that gives it
//! something to do rings it. Stopping it ends the worker at its next wait.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Ring {
    rung: bool,
    stopped: bool,
    /// In a wait with no time limit.
    sleeping: bool,
}

#[derive(Default)]
pub struct Bell {
    ring: Mutex<Ring>,
    cv: Condvar,
}

impl Bell {
    pub const fn new() -> Bell {
        Bell {
            ring: Mutex::new(Ring {
                rung: false,
                stopped: false,
                sleeping: false,
            }),
            cv: Condvar::new(),
        }
    }

    /// Wakes the worker, or makes its next wait return at once.
    pub fn ring(&self) {
        let mut r = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        r.rung = true;
        self.cv.notify_all();
    }

    /// Ends the worker: its wait returns false, now and from now on.
    pub fn stop(&self) {
        let mut r = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        r.stopped = true;
        self.cv.notify_all();
    }

    /// Waits until rung, or until `within` has passed if it is given;
    /// without it, for as long as nobody rings. A ring is taken by the
    /// wait that sees it. Returns false once the bell is stopped.
    pub fn wait(&self, within: Option<Duration>) -> bool {
        let deadline = within.map(|w| Instant::now() + w);
        let mut r = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if r.stopped {
                return false;
            }
            if r.rung {
                r.rung = false;
                return true;
            }
            match deadline {
                None => {
                    r.sleeping = true;
                    r = self.cv.wait(r).unwrap_or_else(|e| e.into_inner());
                    r.sleeping = false;
                }
                Some(at) => {
                    let now = Instant::now();
                    if now >= at {
                        return true;
                    }
                    r = self
                        .cv
                        .wait_timeout(r, at - now)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
            }
        }
    }
}

#[cfg(test)]
impl Bell {
    /// Whether the worker sleeps in a wait with no time limit, and nothing
    /// has rung since: it makes no pass until something does.
    pub fn asleep(&self) -> bool {
        let r = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        r.sleeping && !r.rung && !r.stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_ring_before_the_wait_is_not_lost_and_is_taken_once() {
        let b = Bell::new();
        b.ring();
        assert!(b.wait(None));
        // Taken: a timed wait now runs to its end.
        let t = Instant::now();
        assert!(b.wait(Some(Duration::from_millis(30))));
        assert!(t.elapsed() >= Duration::from_millis(30));
    }

    #[test]
    fn stopping_ends_an_untimed_wait_and_every_later_one() {
        let b = Arc::new(Bell::new());
        let waiter = {
            let b = Arc::clone(&b);
            std::thread::spawn(move || b.wait(None))
        };
        b.stop();
        assert!(!waiter.join().unwrap());
        assert!(!b.asleep());
        b.ring();
        assert!(!b.wait(None));
    }
}
