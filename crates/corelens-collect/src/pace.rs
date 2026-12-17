//! The pace a run keeps with the devices it logs in to: a least gap
//! between two logins to one device, a least gap between two sessions
//! begun through one jump host, and a pause between the commands sent to a
//! device. All of it is kept here, above the session engines, so the
//! Python sidecar and the Rust session engine keep the same pace: neither
//! is told about it, each is simply called later.
//!
//! Gaps are kept start to start. A login's start is reserved under a lock
//! before it waits, so two devices that reach the same jump host together
//! are spaced however their tasks are scheduled.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_catalog::Catalog;
use tokio::time::Instant;

use crate::run::ViaHop;

/// How a run spaces its logins and commands. The default is no spacing at
/// all, which is how every run went before these were settable.
#[derive(Clone, Default)]
pub struct Pace {
    /// The least time between the starts of two logins to one device:
    /// its identification and its session, a session opened again, a
    /// further login after a refusal, a login that timed out and is tried
    /// again.
    pub login_gap: Duration,
    /// The least time between the starts of two sessions through one
    /// jump host: a jump server's tunnels, or the device a hop is typed on.
    pub jump_gap: Duration,
    /// The pause before each command after the first of a session, for
    /// devices that throttle a command line driven quickly. A catalog may
    /// ask for a longer one for its OS (`command_pause_for`).
    pub command_pause: Duration,
    /// When the last login to each device and through each jump host
    /// began, shared by every device of the run.
    clock: LoginClock,
}

impl std::fmt::Debug for Pace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pace")
            .field("login_gap", &self.login_gap)
            .field("jump_gap", &self.jump_gap)
            .field("command_pause", &self.command_pause)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Default)]
struct LoginClock(Arc<Mutex<HashMap<String, Instant>>>);

impl Pace {
    /// A pace with these gaps and pause, its clock new.
    pub fn new(login_gap: Duration, jump_gap: Duration, command_pause: Duration) -> Pace {
        Pace {
            login_gap,
            jump_gap,
            command_pause,
            clock: LoginClock::default(),
        }
    }

    /// Wait, where the gaps ask for it, before a login to `host` reached
    /// through `via`, and note that it begins. What was waited is returned,
    /// for the device's log.
    pub async fn before_login(&self, host: &str, via: &[ViaHop]) -> Duration {
        if self.login_gap.is_zero() && self.jump_gap.is_zero() {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let device = format!("device:{}", host.trim());
        let through = via
            .first()
            .map(|v| format!("via:{}:{}", v.host.trim(), v.port));
        let at = {
            let mut clock = self.clock.0.lock().unwrap_or_else(|e| e.into_inner());
            let mut at = now;
            if !self.login_gap.is_zero() {
                if let Some(last) = clock.get(&device) {
                    at = at.max(*last + self.login_gap);
                }
            }
            if let (false, Some(key)) = (self.jump_gap.is_zero(), &through) {
                if let Some(last) = clock.get(key) {
                    at = at.max(*last + self.jump_gap);
                }
            }
            if !self.login_gap.is_zero() {
                clock.insert(device, at);
            }
            if let (false, Some(key)) = (self.jump_gap.is_zero(), through) {
                clock.insert(key, at);
            }
            at
        };
        if at > now {
            tokio::time::sleep_until(at).await;
        }
        at - now
    }
}

/// The pause between one device's commands: the run's, or the longer one
/// its catalog's session block asks for with `command_pause_ms`.
pub fn command_pause_for(catalog: &Catalog, pace: &Pace) -> Duration {
    let own = catalog
        .session
        .rest
        .get("command_pause_ms")
        .and_then(|v| v.as_u64())
        .map(Duration::from_millis)
        .unwrap_or_default();
    pace.command_pause.max(own)
}

/// Keeps one session's commands apart by `pause`: the first goes at once,
/// each after it no sooner than `pause` after the one before was sent.
#[derive(Debug, Default)]
pub struct CommandSpacing {
    pause: Duration,
    last: Option<Instant>,
}

impl CommandSpacing {
    pub fn new(pause: Duration) -> CommandSpacing {
        CommandSpacing { pause, last: None }
    }

    /// A new session: its first command goes at once.
    pub fn session_opened(&mut self) {
        self.last = None;
    }

    /// Wait out the pause, if one is due, and note that a command goes now.
    pub async fn before_command(&mut self) {
        if let (false, Some(last)) = (self.pause.is_zero(), self.last) {
            tokio::time::sleep_until(last + self.pause).await;
        }
        self.last = Some(Instant::now());
    }
}

/// How long to wait before the `attempt`th retry of a login or command
/// that timed out: 2 s, 4 s, 6 s, as a silent port is dialled again.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(2 * u64::from(attempt.max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jump(host: &str) -> ViaHop {
        ViaHop {
            host: host.into(),
            port: 22,
            known_host_key: None,
            hop_command: String::new(),
            jump_login: None,
        }
    }

    /// Two logins to one device are kept apart by the login gap, two
    /// sessions through one jump host by the jump gap, and logins to
    /// other devices by other ways are not held back at all.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn gaps_are_kept_start_to_start_per_device_and_per_jump_host() {
        let pace = Pace::new(
            Duration::from_secs(3),
            Duration::from_secs(1),
            Duration::ZERO,
        );
        let t0 = Instant::now();
        assert_eq!(pace.before_login("192.0.2.1", &[]).await, Duration::ZERO);
        assert_eq!(
            pace.before_login("192.0.2.1", &[]).await,
            Duration::from_secs(3)
        );
        assert_eq!(t0.elapsed(), Duration::from_secs(3));
        // Another device, directly: not held.
        assert_eq!(pace.before_login("192.0.2.2", &[]).await, Duration::ZERO);
        // Through one jump host: one second apart.
        let via = [jump("192.0.2.254")];
        assert_eq!(pace.before_login("192.0.2.3", &via).await, Duration::ZERO);
        assert_eq!(
            pace.before_login("192.0.2.4", &via).await,
            Duration::from_secs(1)
        );
        // A clone shares the clock: every device of a run keeps one pace.
        let shared = pace.clone();
        assert_eq!(
            shared.before_login("192.0.2.5", &via).await,
            Duration::from_secs(1)
        );
    }

    /// No gaps, no waiting and nothing noted.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn the_default_pace_never_waits() {
        let pace = Pace::default();
        for _ in 0..3 {
            assert_eq!(
                pace.before_login("192.0.2.1", &[jump("192.0.2.254")]).await,
                Duration::ZERO
            );
        }
    }

    /// A catalog's own pause wins only where it is the longer.
    #[test]
    fn a_catalog_may_ask_for_a_longer_pause_for_its_os() {
        let catalog = corelens_catalog::load_str(
            "vendor: Test\nos: test_os\nname: Test OS\nphase: 1\nsession: { command_pause_ms: 400 }\ncommands: []\n",
        )
        .unwrap();
        let plain = corelens_catalog::load_str(
            "vendor: Test\nos: test_os\nname: Test OS\nphase: 1\nsession: {}\ncommands: []\n",
        )
        .unwrap();
        let none = Pace::default();
        let more = Pace::new(Duration::ZERO, Duration::ZERO, Duration::from_secs(1));
        assert_eq!(
            command_pause_for(&catalog, &none),
            Duration::from_millis(400)
        );
        assert_eq!(command_pause_for(&catalog, &more), Duration::from_secs(1));
        assert_eq!(command_pause_for(&plain, &none), Duration::ZERO);
    }
}
