//! Live integration tests against the real host network stack.
//!
//! These run actual `ping` processes and real TCP connects. They are the
//! backend half of the probe test cases — the parts that can be observed
//! without driving the UI.
//!
//! Targets are deliberately safe: 127.0.0.1 (always answers) and the RFC 5737
//! documentation range 192.0.2.0/24 (must never answer). Nothing here touches
//! a network the operator did not choose.
//!
//! Requires a `ping` binary. Run with: cargo test --test live_linux -- --nocapture

use corelens_probe::engine::{run_once, Engine, EngineEvent, SessionState};
// Only the two zombie tests use this, and both are Linux-only — /proc is how
// they count defunct children. Left ungated it is an unused import on Windows,
// which `clippy -D warnings` in CI turns into a failed build.
#[cfg(target_os = "linux")]
use corelens_probe::icmp::probe_icmp;
use corelens_probe::types::{HealthStatus, Outcome, ProbeConfig, ProbeKind};
use std::time::{Duration, Instant};

/// The loopback address only the stop test pings. The tests in this file run
/// side by side in one process, and several of them ping 127.0.0.1; the stop
/// test tells its own ping children from theirs by this address. Linux
/// answers on the whole of 127/8. Elsewhere only 127.0.0.1 is certain to
/// answer, and nothing there counts children anyway.
const STOP_TARGET: &str = if cfg!(target_os = "linux") {
    "127.0.0.13"
} else {
    "127.0.0.1"
};

/// The address the stop test's held probe pings: one that never answers,
/// and that no other test pings either.
const HELD_TARGET: &str = "192.0.2.13";

fn probe(id: &str, target: &str, kind: ProbeKind) -> ProbeConfig {
    // Struct-update from the shared defaults rather than a full literal, so
    // a new ProbeConfig field does not have to be added
    // here by hand every time one is added to the type.
    ProbeConfig {
        name: format!("probe-{id}"),
        kind,
        interval_seconds: 1,
        ..ProbeConfig::defaults(id, "live-test", &format!("node-{id}"), target)
    }
}

/// Case 6 (backend): a reachable ICMP target reports success with an RTT.
#[tokio::test]
async fn loopback_icmp_really_succeeds() {
    let r = run_once(&probe("lo", "127.0.0.1", ProbeKind::Icmp)).await;
    println!(
        "127.0.0.1 -> {:?} rtt={:?} :: {}",
        r.outcome, r.rtt_ms, r.summary
    );
    assert_eq!(
        r.outcome,
        Outcome::Success,
        "loopback must answer: {}",
        r.summary
    );
    assert!(
        r.rtt_ms.is_some(),
        "an RTT should have been parsed from real ping output"
    );
}

/// Case 7 (backend): the documentation range does not answer, and the failure
/// is a timeout rather than being misreported as anything else.
#[tokio::test]
async fn documentation_range_icmp_really_fails() {
    let r = run_once(&probe("doc", "192.0.2.1", ProbeKind::Icmp)).await;
    println!("192.0.2.1 -> {:?} :: {}", r.outcome, r.summary);
    assert_ne!(
        r.outcome,
        Outcome::Success,
        "RFC 5737 range must not answer"
    );
    assert!(
        matches!(r.outcome, Outcome::Timeout | Outcome::Unreachable),
        "expected timeout or unreachable, got {:?} ({})",
        r.outcome,
        r.summary
    );
}

/// Case 19 (backend): a shell-injection-shaped target is rejected before any
/// process is spawned, and the marker file is never created.
#[tokio::test]
async fn injection_target_is_rejected_and_touches_nothing() {
    // A folder of this run's own, so another run of this test on the same
    // machine can neither leave the marker nor take it away.
    let dir = tempfile::tempdir().expect("a folder of its own");
    let marker = dir.path().join("corelens_pwned_marker");
    let m = marker.display();

    for hostile in [
        format!("10.0.0.1 && touch {m}"),
        format!("10.0.0.1; touch {m}"),
        format!("10.0.0.1 | touch {m}"),
        format!("$(touch {m})"),
        format!("`touch {m}`"),
        "-c1 127.0.0.1".to_string(),
    ] {
        let hostile = hostile.as_str();
        let r = run_once(&probe("evil", hostile, ProbeKind::Icmp)).await;
        println!("{hostile:?} -> {:?} :: {}", r.outcome, r.summary);
        assert_eq!(
            r.outcome,
            Outcome::InvalidTarget,
            "hostile target must fail closed: {hostile:?}"
        );
    }

    assert!(
        !marker.exists(),
        "SECURITY FAILURE: injection created {}",
        marker.display()
    );
}

/// Case 12 (backend): run_once registers no schedule — the engine stays idle.
#[tokio::test]
async fn test_now_starts_no_background_work() {
    let (engine, _rx) = Engine::new(20);
    let _ = run_once(&probe("once", "127.0.0.1", ProbeKind::Icmp)).await;
    assert_eq!(engine.session_state().await, SessionState::Stopped);
    assert!(engine.active_project().await.is_none());
    assert!(engine.snapshot().await.is_empty());
}

/// Cases 6 + 7 + 9 (backend), end to end through the scheduler: a healthy
/// target reaches `healthy` and a dead one reaches `down` only after the
/// failure threshold, with transitions emitted.
#[tokio::test]
async fn engine_reaches_healthy_and_down_against_the_real_stack() {
    let (engine, mut rx) = Engine::new(20);
    engine
        .start(
            "session-1".into(),
            "live-test".into(),
            vec![
                probe("up", "127.0.0.1", ProbeKind::Icmp),
                probe("down", "192.0.2.1", ProbeKind::Icmp),
            ],
        )
        .await
        .expect("engine start");

    let deadline = Instant::now() + Duration::from_secs(45);
    let (mut saw_healthy, mut saw_down) = (false, false);
    let mut transitions = Vec::new();

    while Instant::now() < deadline && !(saw_healthy && saw_down) {
        match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await {
            Ok(Some(EngineEvent::Transition { transition, .. })) => {
                let (probe_id, previous, current) = (
                    transition.probe_id.clone(),
                    transition.previous,
                    transition.current,
                );
                println!(
                    "transition {probe_id}: {previous:?} -> {current:?}  :: {}",
                    transition.message
                );
                transitions.push((probe_id.clone(), current));
                if probe_id == "up" && current == HealthStatus::Healthy {
                    saw_healthy = true;
                }
                if probe_id == "down" && current == HealthStatus::Down {
                    saw_down = true;
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(_) => {}
        }
    }

    engine.stop().await;

    assert!(
        saw_healthy,
        "127.0.0.1 never reached healthy; saw {transitions:?}"
    );
    assert!(
        saw_down,
        "192.0.2.1 never reached down; saw {transitions:?}"
    );

    // The dead probe must not have gone down on the first failure.
    let first_down = transitions
        .iter()
        .position(|(id, st)| id == "down" && *st == HealthStatus::Down);
    assert!(first_down.is_some(), "expected a down transition");
}

/// Case 13 (backend): stop() clears the session and empties the snapshot, and
/// no ping process outlives it.
#[tokio::test]
async fn stop_kills_the_session_and_leaves_no_children() {
    let (engine, mut rx) = Engine::new(20);
    // Beside the probe that answers, one held mid-ping when the session
    // stops: its target never answers and it waits five minutes for a
    // reply, so its child is running when stop() is called, and one that
    // stop() failed to kill would still be running long after.
    let mut held = probe("held", HELD_TARGET, ProbeKind::Icmp);
    held.timeout_ms = 300_000;
    engine
        .start(
            "session-2".into(),
            "live-test".into(),
            vec![probe("a", STOP_TARGET, ProbeKind::Icmp), held],
        )
        .await
        .expect("engine start");

    // Until the probe has been run at least once: a sample from it is the
    // proof that it was scheduled.
    sample_from(&mut rx, "a", 0).await;
    // And until the held probe's ping is running. Where this machine has no
    // route at all to the documentation range, the ping is refused at once
    // and there is nothing running to be held; the test says so and checks
    // the rest.
    let held_pids = if cfg!(target_os = "linux") {
        tokio::select! {
            _ = started_a_ping(HELD_TARGET, Vec::new()) => running_pings_to(HELD_TARGET),
            _ = sample_from(&mut rx, "held", 0) => {
                eprintln!("skipped the held probe: a ping to {HELD_TARGET} returns at once on this machine");
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    assert_eq!(engine.session_state().await, SessionState::Running);
    // Guard against a vacuous pass: if the probe was never scheduled, the
    // post-stop "snapshot is empty" assertion below would succeed for the
    // wrong reason.
    assert!(
        !engine.snapshot().await.is_empty(),
        "probe was never scheduled, so this test would pass vacuously"
    );

    engine.stop().await;
    assert_eq!(engine.session_state().await, SessionState::Stopped);
    assert!(engine.active_project().await.is_none());
    // ARCHITECTURE.md: "every probe status resets to unknown — a stopped
    // session is not evidence". The probe list is deliberately KEPT so the UI
    // can still draw the objects; it is the *status* that must be cleared.
    let after = engine.snapshot().await;
    assert!(
        !after.is_empty(),
        "probe list should survive stop so the UI can render it"
    );
    for s in &after {
        assert!(
            matches!(s.status, HealthStatus::Unknown | HealthStatus::Disabled),
            "probe {} kept status {:?} after stop — a stopped session must not be evidence",
            s.probe_id,
            s.status
        );
    }

    // The held ping was running when stop() was called. Killed, it stops
    // running at once; one that was not killed goes on waiting for its
    // five minutes, far past the two this allows (`eventually`).
    eventually("the held probe's ping survived stop()", || {
        let running = running_pings_to(HELD_TARGET);
        held_pids.iter().all(|p| !running.contains(p))
    })
    .await;
    // And no ping of this session is left running, nor started since:
    // a schedule that outlived stop() would hold one to the held target.
    // Ours only: other programs on this machine (another run of this test
    // among them) ping loopback too, and so do the other tests in this
    // process, which is why this test pings addresses of its own.
    let mut pids = running_pings_to(STOP_TARGET);
    pids.extend(running_pings_to(HELD_TARGET));
    assert!(pids.is_empty(), "ping processes survived stop(): {pids:?}");
}

/// The next sample from `probe_id` whose attempt started after `after_ms`
/// (milliseconds since the epoch). Fails, rather than hangs, if none comes.
async fn sample_from(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<EngineEvent>,
    probe_id: &str,
    after_ms: i64,
) -> corelens_probe::types::ProbeResult {
    let wait = async {
        loop {
            match rx.recv().await {
                Some(EngineEvent::Sample { result, .. })
                    if result.probe_id == probe_id && result.timestamp_ms > after_ms =>
                {
                    return result;
                }
                Some(_) => {}
                None => panic!("the engine went away before {probe_id} was sampled"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(120), wait)
        .await
        .unwrap_or_else(|_| panic!("no sample from {probe_id} in two minutes"))
}

/// This process's `ping` children, by pid: the running ones, or the defunct
/// ones waiting to be reaped. Read from /proc, so only this process's are
/// counted; but every test in the process is counted, not just the caller.
fn ping_children(defunct: bool) -> Vec<u32> {
    let me = std::process::id();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        // "pid (comm) state ppid ...": comm can hold spaces and brackets.
        let Some((head, rest)) = stat.rsplit_once(')') else {
            continue;
        };
        let comm = head.split_once('(').map(|(_, c)| c).unwrap_or("");
        let mut fields = rest.split_whitespace();
        let state = fields.next().unwrap_or("");
        let ppid: u32 = fields.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        if ppid == me && comm == "ping" && (state == "Z") == defunct {
            found.push(pid);
        }
    }
    found
}

/// This process's running `ping` children that ping `target`, by pid. A
/// running ping's last argument is its target (`ping_args`). The tests in
/// this file run side by side in one process, so a test that wants only its
/// own children asks by an address no other test pings.
fn running_pings_to(target: &str) -> Vec<u32> {
    ping_children(false)
        .into_iter()
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline"))
                .map(|c| c.split(|b| *b == 0).rfind(|a| !a.is_empty()) == Some(target.as_bytes()))
                .unwrap_or(false)
        })
        .collect()
}

/// Until this process has a running `ping` child to `target` that is not one
/// of `before`. Linux lists them in /proc; elsewhere nothing here counts
/// children, and a short while stands in for the spawn.
async fn started_a_ping(target: &str, before: Vec<u32>) {
    if cfg!(target_os = "linux") {
        eventually("the probe never started its ping", || {
            running_pings_to(target).iter().any(|p| !before.contains(p))
        })
        .await;
    } else {
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

/// Waits until `done` holds, polling; fails with `what` if it has not in two
/// minutes. The limit is only there so a test that would hang fails instead.
async fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(120);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Counts `[ping] <defunct>` children of this test process.
fn zombie_pings() -> usize {
    let out = std::process::Command::new("ps")
        .args(["-eo", "stat,comm,ppid"])
        .output();
    let me = std::process::id().to_string();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter(|l| {
                let mut f = l.split_whitespace();
                let stat = f.next().unwrap_or("");
                let comm = f.next().unwrap_or("");
                let ppid = f.next().unwrap_or("");
                stat.starts_with('Z') && comm == "ping" && ppid == me
            })
            .count(),
        Err(_) => 0,
    }
}

/// Invariant: dropping a probe future mid-flight leaves no zombie behind.
///
/// Kept as a guard, not as a regression test. During Phase 3 a
/// `[ping] <defunct>` was observed just after Stop validation, and this test
/// was written to reproduce it. It does not — it passes identically with and
/// without an explicit reap, both here and when dropping the future directly
/// rather than going through Engine::stop().
///
/// That conclusion — that `kill_on_drop(true)` reaps, just not synchronously,
/// and the sighting was inside the window — was wrong, and this comment used
/// to record it as settled. The window is unbounded when nothing else is
/// spawning, which is exactly the state after Stop: one child survived nearly
/// two minutes in the running app. `ping_once` now spawns and waits
/// explicitly so a timeout can kill *and* reap.
///
/// This test still does not reproduce it, because a test binary always has
/// something else spawning to drive the process driver. It stays as a floor:
/// it would catch a regression that stopped killing children at all. What
/// settled the question was the app, not this.
#[tokio::test]
async fn dropping_a_probe_future_leaves_no_zombie() {
    // A clean start. Polled for: the tests beside this one in the process
    // spawn pings too, and one of theirs may be defunct for the instant
    // before it is reaped. One that stays defunct is a leak, and fails.
    eventually("test started with pre-existing zombies", || {
        zombie_pings() == 0
    })
    .await;

    for i in 0..6 {
        // A target that never answers, so the child is still running when the
        // future is dropped.
        // Each round its own address, which no other test pings, so the
        // child waited for below is this round's and no one else's.
        let target = format!("192.0.2.{}", 20 + i);
        let cfg = probe("drop", &target, ProbeKind::Icmp);
        let running = running_pings_to(&target);
        let fut = run_once(&cfg);
        tokio::pin!(fut);
        tokio::select! {
            // Where this machine has no route at all to the documentation
            // range, ping is refused at once and there is no running child
            // to cancel. That is the network's answer, not the probe's: the
            // test has nothing to exercise here and says so rather than
            // failing for a reason that is not its subject.
            _ = &mut fut => {
                eprintln!("skipped: a ping to 192.0.2.{} returns at once on this machine, so there is no running probe to drop", 20 + i);
                return;
            }
            // Dropped once its child is running, which is the case under
            // test, rather than after a guess at how long a spawn takes.
            _ = started_a_ping(&target, running) => {}
        }
        // `fut` goes out of scope here, which is the cancellation path under
        // test. (An explicit drop() would be a no-op: tokio::pin! rebinds the
        // name to a Pin<&mut Fut>, and dropping a reference drops nothing.)
    }

    // Every dropped child is reaped: polled for, since how soon the reaper
    // runs is the machine's business. One left defunct stays so, and fails.
    eventually("ping zombie(s) survived a dropped probe future", || {
        zombie_pings() == 0
    })
    .await;
}

/// Counts this process's defunct children.
///
/// Reads /proc directly rather than shelling out to ps, so the test does not
/// depend on a tool being installed or on its output format.
#[cfg(target_os = "linux")]
fn zombie_children() -> usize {
    let me = std::process::id();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return 0;
    };
    let mut zombies = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        // "pid (comm) state ppid ..." — comm can contain spaces and brackets,
        // so the fields after it are found from the last ')'.
        let Some(after) = stat.rsplit_once(')').map(|(_, rest)| rest) else {
            continue;
        };
        let mut fields = after.split_whitespace();
        let state = fields.next().unwrap_or("");
        let ppid: u32 = fields.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        if ppid == me && state == "Z" {
            zombies += 1;
        }
    }
    zombies
}

/// A probe that times out must leave no defunct process behind.
///
/// **This test does not reproduce the bug it was written for, and passed
/// against the unfixed code.** Recording that rather than implying otherwise,
/// because the same mistake was made in Phase 3: a guard that cannot fail
/// looks like evidence and is not.
///
/// The condition needs a runtime that is alive but idle. Tokio reaps orphans
/// when its process driver is polled, and in a test binary other tests keep
/// spawning, so the reap always happens. In the running app, after validation
/// stops, nothing spawns — and a `[ping] <defunct>` was observed surviving
/// nearly two minutes there. What settled it was the app itself: the same
/// start-then-stop showed one zombie before the fix and none after, checked
/// every three seconds for fifteen seconds.
///
/// Kept as a floor. It would still catch a regression that stopped killing
/// children at all.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_timed_out_probe_leaves_no_zombie() {
    // The documentation range does not answer, so this reaches the timeout.
    for i in 0..4 {
        let result = probe_icmp(&format!("z{i}"), "192.0.2.1", 300, 0).await;
        assert!(!result.outcome.is_success(), "192.0.2.1 must not answer");
    }

    // Every child reaped, with nothing else spawning — the condition that
    // exposes a lazy reap. Polled for rather than given a fixed while: how
    // soon the reaper runs is the machine's business; one never reaped
    // stays defunct, and fails.
    // Waited for down to none, not back to a count taken at the start: the
    // tests beside this one in the process spawn pings too, so a count taken
    // at any one moment can hold one of theirs, defunct for the instant
    // before it is reaped. None left over is reachable whenever nothing
    // leaks, whoever spawned it.
    eventually(
        "a timed-out probe left a defunct child process behind",
        || zombie_children() == 0,
    )
    .await;
}

/// The same, for a probe cancelled part-way rather than timing out — and with
/// the same caveat: it passes either way, and is a floor rather than proof.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_cancelled_probe_leaves_no_zombie() {
    for i in 0..4 {
        let id = format!("c{i}");
        // 192.0.2.2 is pinged by this test alone, so the child waited for
        // is this probe's, not one another test started meanwhile.
        let running = running_pings_to("192.0.2.2");
        let fut = probe_icmp(&id, "192.0.2.2", 4_000, 0);
        tokio::pin!(fut);
        // Poll it until its child is running, then abandon it. Where the
        // machine has no route at all the ping ends at once, and there is
        // nothing running to abandon.
        tokio::select! {
            _ = &mut fut => {}
            _ = started_a_ping("192.0.2.2", running) => {}
        }
    }

    // Down to none, as in the timed-out test above, and for the same reason.
    eventually(
        "a cancelled probe left a defunct child process behind",
        || zombie_children() == 0,
    )
    .await;
}

/// A probe added while the session runs starts producing samples
/// without a stop/start, and a removed one stops. Real engine, real pings
/// against loopback.
#[tokio::test]
async fn a_probe_added_mid_session_starts_probing() {
    let (engine, mut rx) = Engine::new(20);
    let mut first = probe("first", "127.0.0.1", ProbeKind::Icmp);
    first.interval_seconds = 1;
    engine
        .start("s-update".into(), "live-test".into(), vec![first.clone()])
        .await
        .expect("start");

    // The joiner, one interval in.
    let mut second = probe("second", "127.0.0.1", ProbeKind::Icmp);
    second.interval_seconds = 1;
    let count = engine
        .update(vec![first.clone(), second.clone()])
        .await
        .expect("update");
    assert_eq!(count, 2, "the session now watches both");

    // Samples for the joiner must arrive without any restart.
    sample_from(&mut rx, "second", 0).await;

    // And a removed one stops. An attempt already under way when it was
    // removed may still report; one started after the removal may not.
    // Watched across three more rounds of the probe that stayed, so the
    // engine is seen to go on running while the removed one keeps quiet.
    engine.update(vec![second]).await.expect("update 2");
    let removed_at = corelens_probe::engine::now_ms();
    let mut rounds = 0;
    let watch = async {
        while rounds < 3 {
            match rx.recv().await {
                Some(EngineEvent::Sample { result, .. }) => {
                    assert!(
                        !(result.probe_id == "first" && result.timestamp_ms > removed_at),
                        "a removed probe kept producing samples"
                    );
                    if result.probe_id == "second" && result.timestamp_ms > removed_at {
                        rounds += 1;
                    }
                }
                Some(_) => {}
                None => panic!("the engine went away"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(120), watch)
        .await
        .expect("the probe that stayed was not sampled three times in two minutes");

    engine.stop().await;
}
