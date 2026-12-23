//! Probe results on their way from the engine to the database.
//!
//! Every result is kept for the history sparklines. A write to the database
//! is synced to disk and is done under the one database lock, which saving,
//! undo history, crawl rows and everything else wait for. With many checks
//! running, a write for each result is a sync for each result; here the
//! results that arrive close together are gathered and written in one
//! transaction, and each probe's history is cut back to its cap a little at
//! a time in the same one.
//!
//! The window still hears of every event, one by one and in order, once the
//! batch that holds it is written.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use corelens_probe::EngineEvent;
use rusqlite::Connection;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::db;

/// The most events one batch holds.
pub const BATCH_MOST: usize = 256;

/// How long a batch waits for more results after its first. The page
/// gathers results for about half as long before it draws them, so the
/// wait is not seen; a change of status or of the session is not held back
/// by it at all.
pub const BATCH_WAIT: Duration = Duration::from_millis(250);

fn is_sample(event: &EngineEvent) -> bool {
    matches!(event, EngineEvent::Sample { .. })
}

/// Whether a batch holds anything to write.
pub fn any(batch: &[EngineEvent]) -> bool {
    batch.iter().any(is_sample)
}

/// Waits for the engine's next events and gathers them into `batch`, in
/// the order they were sent: everything already waiting, and what arrives
/// within [`BATCH_WAIT`] of the first, up to [`BATCH_MOST`]. Only results
/// are waited for: once the batch holds anything else, a status that
/// changed or a session that started or ended, it is handed over at once.
///
/// `false` when the engine is gone and nothing is left.
pub async fn next_batch(
    rx: &mut UnboundedReceiver<EngineEvent>,
    batch: &mut Vec<EngineEvent>,
) -> bool {
    if rx.recv_many(batch, BATCH_MOST).await == 0 {
        return false;
    }
    let until = tokio::time::Instant::now() + BATCH_WAIT;
    let mut looked = 0;
    while batch.len() < BATCH_MOST && batch[looked..].iter().all(is_sample) {
        looked = batch.len();
        let room = BATCH_MOST - batch.len();
        match tokio::time::timeout_at(until, rx.recv_many(batch, room)).await {
            // The wait is over, or the engine is gone.
            Err(_) | Ok(0) => break,
            Ok(_) => {}
        }
    }
    true
}

/// Which probes' histories are cut back to the cap, and when.
///
/// A probe's turn comes at its first result since the application started,
/// because its history may have grown past the cap before, and then after
/// every `every` results of its own. Counting per probe is the point: a
/// count kept over all probes together reached its mark on the same few
/// probes each time, and the rest were never cut back.
///
/// At most `per_batch` probes are cut back with one batch, and each by at
/// most `at_once` rows, so the database lock is never held for long; a
/// probe with more than that to lose keeps its turn.
pub struct Pruning {
    /// Results written for a probe since it was last cut back.
    since: HashMap<String, u32>,
    /// The probes whose turn has come, the longest waiting first.
    due: VecDeque<String>,
    keep: i64,
    every: u32,
    at_once: i64,
    per_batch: usize,
}

impl Default for Pruning {
    fn default() -> Self {
        Self::with(db::SAMPLES_PER_PROBE, 500, db::SAMPLES_PRUNED_AT_ONCE, 1)
    }
}

impl Pruning {
    /// Keeps a probe's newest `keep` results, looking again after every
    /// `every` of them, removing at most `at_once` rows of at most
    /// `per_batch` probes with each batch.
    pub fn with(keep: i64, every: u32, at_once: i64, per_batch: usize) -> Self {
        Self {
            since: HashMap::new(),
            due: VecDeque::new(),
            keep,
            every: every.max(1),
            at_once,
            per_batch,
        }
    }

    /// A result of `probe_id` was written.
    fn wrote(&mut self, probe_id: &str) {
        match self.since.get_mut(probe_id) {
            Some(n) => {
                *n = n.saturating_add(1);
                // Exactly at the mark, so a probe waits in the line once.
                if *n == self.every {
                    self.due.push_back(probe_id.to_string());
                }
            }
            None => {
                self.since.insert(probe_id.to_string(), self.every);
                self.due.push_back(probe_id.to_string());
            }
        }
    }

    /// Cuts back the probes whose turn it is.
    fn prune(&mut self, conn: &Connection) {
        for _ in 0..self.per_batch.min(self.due.len()) {
            let Some(probe_id) = self.due.pop_front() else {
                break;
            };
            match db::prune_samples(conn, &probe_id, self.keep, self.at_once) {
                // As many as one pass may remove: there may be more, and
                // the probe keeps its turn, behind the others waiting.
                Ok(removed) if removed as i64 >= self.at_once => self.due.push_back(probe_id),
                // Done, or not possible now: counted from nothing again.
                _ => {
                    self.since.insert(probe_id, 0);
                }
            }
        }
    }
}

/// A status or an outcome as the one word it is serialised as.
fn word<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Writes a batch's results, and cuts back the histories whose turn it is,
/// in one transaction: one sync to disk for the lot. A result that cannot
/// be stored is passed over and the rest are still written. Says how many
/// were.
pub fn keep(
    conn: &Connection,
    batch: &[EngineEvent],
    pruning: &mut Pruning,
) -> rusqlite::Result<usize> {
    if !any(batch) {
        return Ok(0);
    }
    let tx = conn.unchecked_transaction()?;
    let mut written = 0;
    for event in batch {
        let EngineEvent::Sample {
            session_id,
            result,
            status,
        } = event
        else {
            continue;
        };
        let stored = db::insert_sample(
            &tx,
            &db::NewSample {
                session_id,
                probe_id: &result.probe_id,
                timestamp_ms: result.timestamp_ms,
                status: &word(status),
                outcome: &word(&result.outcome),
                rtt_ms: result.rtt_ms,
                summary: &result.summary,
            },
        );
        if stored.is_ok() {
            written += 1;
            pruning.wrote(&result.probe_id);
        }
    }
    pruning.prune(&tx);
    tx.commit()?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_probe::{HealthStatus, Outcome, ProbeResult};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn database() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        db::open_session(&conn, "s1", "p1", "").unwrap();
        conn
    }

    fn sample(probe_id: &str, timestamp_ms: i64) -> EngineEvent {
        EngineEvent::Sample {
            session_id: "s1".into(),
            result: ProbeResult {
                probe_id: probe_id.into(),
                timestamp_ms,
                outcome: Outcome::Success,
                rtt_ms: Some(1.5),
                resolved: Vec::new(),
                summary: "Reply, 2 ms".into(),
                error_message: None,
            },
            status: HealthStatus::Healthy,
        }
    }

    fn session_ended() -> EngineEvent {
        EngineEvent::SessionState {
            session_id: "s1".into(),
            project_id: "p1".into(),
            state: corelens_probe::SessionState::Stopped,
        }
    }

    fn stored(conn: &Connection, probe_id: &str) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM probe_samples WHERE probe_id = ?1",
            [probe_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// The probe a result is of, or what else the event is.
    fn named(batch: &[EngineEvent]) -> Vec<String> {
        batch
            .iter()
            .map(|e| match e {
                EngineEvent::Sample { result, .. } => result.probe_id.clone(),
                EngineEvent::Transition { .. } => "transition".into(),
                EngineEvent::SessionState { .. } => "session".into(),
            })
            .collect()
    }

    /// Thirty results that arrived together, as 150 checks at five seconds
    /// give every second, are one commit and so one sync to disk, not
    /// thirty; and every one of them is stored as it was before.
    #[test]
    fn results_that_arrive_together_are_written_in_one_commit() {
        let mut conn = database();
        let commits = Arc::new(AtomicUsize::new(0));
        let counted = commits.clone();
        conn.commit_hook(Some(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            false
        }))
        .unwrap();
        let batch: Vec<EngineEvent> = (0..30)
            .map(|i| sample(&format!("probe-{i}"), 1_000 + i))
            .collect();
        let mut pruning = Pruning::default();
        assert_eq!(keep(&conn, &batch, &mut pruning).unwrap(), 30);
        assert_eq!(
            commits.load(Ordering::SeqCst),
            1,
            "one commit for the batch"
        );
        let (count, status, outcome, rtt, summary): (i64, String, String, f64, String) = conn
            .query_row(
                "SELECT COUNT(*), MIN(status), MIN(outcome), MIN(rtt_ms), MIN(summary)
                 FROM probe_samples WHERE session_id = 's1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(
            (
                count,
                status.as_str(),
                outcome.as_str(),
                rtt,
                summary.as_str()
            ),
            (30, "healthy", "success", 1.5, "Reply, 2 ms")
        );
        // A batch with no result in it writes nothing at all.
        assert_eq!(keep(&conn, &[session_ended()], &mut pruning).unwrap(), 0);
        assert_eq!(commits.load(Ordering::SeqCst), 1);
    }

    /// One result that cannot be stored does not take the others with it.
    #[test]
    fn a_result_that_cannot_be_stored_is_passed_over() {
        let conn = database();
        conn.execute_batch(
            "CREATE TRIGGER refuse_one BEFORE INSERT ON probe_samples
             WHEN NEW.probe_id = 'refused'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
        let batch = vec![sample("a", 1), sample("refused", 2), sample("b", 3)];
        assert_eq!(keep(&conn, &batch, &mut Pruning::default()).unwrap(), 2);
        assert_eq!(
            (
                stored(&conn, "a"),
                stored(&conn, "refused"),
                stored(&conn, "b")
            ),
            (1, 0, 1)
        );
    }

    /// What is waiting is taken together and in order, a full batch at a
    /// time, and the pump ends when the engine has gone.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn what_is_waiting_is_gathered_in_order_a_full_batch_at_a_time() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for i in 0..300 {
            tx.send(sample(&format!("probe-{i}"), i)).unwrap();
        }
        drop(tx);
        let mut batch = Vec::new();
        assert!(next_batch(&mut rx, &mut batch).await);
        assert_eq!(batch.len(), BATCH_MOST);
        assert_eq!(named(&batch)[0], "probe-0");
        assert_eq!(named(&batch)[BATCH_MOST - 1], "probe-255");
        batch.clear();
        assert!(next_batch(&mut rx, &mut batch).await);
        assert_eq!(batch.len(), 300 - BATCH_MOST);
        assert_eq!(named(&batch)[0], "probe-256");
        assert_eq!(named(&batch).last().unwrap(), "probe-299");
        batch.clear();
        assert!(!next_batch(&mut rx, &mut batch).await);
        assert!(batch.is_empty());
    }

    /// Results that come one after another within the wait are one batch,
    /// handed over when the wait that began with the first is over.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn results_that_come_within_the_wait_are_one_batch() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sender = tokio::spawn(async move {
            for i in 0..6 {
                tx.send(sample(&format!("probe-{i}"), i)).unwrap();
                tokio::time::sleep(BATCH_WAIT / 10).await;
            }
            // Well after the wait: the next batch's.
            tokio::time::sleep(BATCH_WAIT * 4).await;
            tx.send(sample("late", 99)).unwrap();
            tx
        });
        let began = tokio::time::Instant::now();
        let mut batch = Vec::new();
        assert!(next_batch(&mut rx, &mut batch).await);
        assert_eq!(
            named(&batch),
            ["probe-0", "probe-1", "probe-2", "probe-3", "probe-4", "probe-5"]
        );
        assert_eq!(began.elapsed().as_millis(), BATCH_WAIT.as_millis());
        batch.clear();
        assert!(next_batch(&mut rx, &mut batch).await);
        assert_eq!(named(&batch), ["late"]);
        drop(sender.await.unwrap());
    }

    /// A session that ended, or a status that changed, is not kept waiting
    /// for more results: the batch is handed over with it, in order.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_change_of_state_is_handed_over_at_once() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tx.send(sample("a", 1)).unwrap();
        tx.send(sample("b", 2)).unwrap();
        tx.send(session_ended()).unwrap();
        let began = tokio::time::Instant::now();
        let mut batch = Vec::new();
        assert!(next_batch(&mut rx, &mut batch).await);
        assert_eq!(named(&batch), ["a", "b", "session"]);
        assert_eq!(began.elapsed().as_millis(), 0);

        // The same when it arrives while results are being waited for.
        batch.clear();
        let sender = tokio::spawn(async move {
            tx.send(sample("c", 3)).unwrap();
            tokio::time::sleep(BATCH_WAIT / 5).await;
            tx.send(session_ended()).unwrap();
            tx
        });
        let began = tokio::time::Instant::now();
        assert!(next_batch(&mut rx, &mut batch).await);
        assert_eq!(named(&batch), ["c", "session"]);
        assert_eq!(began.elapsed().as_millis(), (BATCH_WAIT / 5).as_millis());
        drop(sender.await.unwrap());
    }

    /// Seven checks reporting in a steady order, each well past the cap:
    /// every one of them is cut back, none is left to grow, and none loses
    /// what the cap lets it keep.
    #[test]
    fn every_probe_is_cut_back_to_its_cap_not_the_few_a_count_lands_on() {
        let conn = database();
        let (keep_newest, every, probes, rounds) = (50, 20, 7, 300);
        let mut pruning = Pruning::with(keep_newest, every, 1_000, 1);
        for round in 0..rounds {
            let batch: Vec<EngineEvent> = (0..probes)
                .map(|p| sample(&format!("probe-{p}"), 1_000 + round * 5_000 + p))
                .collect();
            keep(&conn, &batch, &mut pruning).unwrap();
        }
        // A probe is looked at again after `every` results of its own, and
        // then waits behind the others whose turn came with it.
        let most = keep_newest + every as i64 + probes;
        for p in 0..probes {
            let id = format!("probe-{p}");
            let count = stored(&conn, &id);
            assert!(
                (keep_newest..=most).contains(&count),
                "{id} holds {count} results; the cap is {keep_newest} and {most} is the most it may reach between two looks"
            );
            let newest: i64 = conn
                .query_row(
                    "SELECT MAX(timestamp_ms) FROM probe_samples WHERE probe_id = ?1",
                    [&id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                newest,
                1_000 + (rounds - 1) * 5_000 + p,
                "the newest are the ones kept"
            );
        }
    }

    /// A history that grew far past the cap before is worked down a pass
    /// at a time, starting with the probe's first result, and the probe
    /// keeps its turn until it is done.
    #[test]
    fn a_history_far_past_the_cap_is_worked_down_in_passes() {
        let conn = database();
        for i in 0..100 {
            db::insert_sample(
                &conn,
                &db::NewSample {
                    session_id: "s1",
                    probe_id: "grown",
                    timestamp_ms: i,
                    status: "healthy",
                    outcome: "success",
                    rtt_ms: None,
                    summary: "",
                },
            )
            .unwrap();
        }
        let mut pruning = Pruning::with(10, 1_000, 25, 1);
        let mut counts = Vec::new();
        for i in 0..6 {
            keep(&conn, &[sample("grown", 1_000 + i)], &mut pruning).unwrap();
            counts.push(stored(&conn, "grown"));
        }
        // 101 less 25, then one more and 25 fewer each time, down to the
        // cap; after that it is the next look's turn, 1,000 results on.
        assert_eq!(counts, [76, 52, 28, 10, 11, 12]);
    }

    /// Other probes' turns are not held up by one that has a lot to lose.
    #[test]
    fn a_probe_with_a_lot_to_lose_goes_to_the_back_of_the_line() {
        let conn = database();
        for i in 0..60 {
            db::insert_sample(
                &conn,
                &db::NewSample {
                    session_id: "s1",
                    probe_id: "grown",
                    timestamp_ms: i,
                    status: "healthy",
                    outcome: "success",
                    rtt_ms: None,
                    summary: "",
                },
            )
            .unwrap();
            db::insert_sample(
                &conn,
                &db::NewSample {
                    session_id: "s1",
                    probe_id: "other",
                    timestamp_ms: i,
                    status: "healthy",
                    outcome: "success",
                    rtt_ms: None,
                    summary: "",
                },
            )
            .unwrap();
        }
        let mut pruning = Pruning::with(10, 1_000, 20, 1);
        keep(
            &conn,
            &[sample("grown", 1_000), sample("other", 1_000)],
            &mut pruning,
        )
        .unwrap();
        assert_eq!((stored(&conn, "grown"), stored(&conn, "other")), (41, 61));
        keep(&conn, &[sample("grown", 1_001)], &mut pruning).unwrap();
        assert_eq!(
            (stored(&conn, "grown"), stored(&conn, "other")),
            (42, 41),
            "the other probe's turn came before the first one's second pass"
        );
    }
}
