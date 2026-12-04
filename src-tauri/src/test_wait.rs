//! Waiting in tests for what another task does: for as long as it takes,
//! never for a length of time. On a busy machine everything is slower, and
//! a test that gave up after a fixed wait failed there for no fault of the
//! code. A wait here ends when its condition is met, or when the call it
//! runs beside ends first, which is what would otherwise leave it waiting
//! for ever.

use std::fmt::Debug;
use std::future::Future;
use std::time::Duration;

/// How often a condition is looked at again.
const EVERY: Duration = Duration::from_millis(10);

/// Looks at `check` until it gives a value.
pub async fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    loop {
        if let Some(found) = check() {
            return found;
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// Looks at `check` while `call` runs and gives its value, the call still
/// running; the call ending first fails the test, saying `what` was
/// waited for and what the call gave back.
pub async fn while_running<F, T>(call: &mut F, what: &str, check: impl FnMut() -> Option<T>) -> T
where
    F: Future + Unpin,
    F::Output: Debug,
{
    tokio::select! {
        out = call => panic!("the call ended while waiting for {what}: {out:?}"),
        found = until(check) => found,
    }
}
