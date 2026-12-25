//! Several devices collected at once. A session engine answers one session
//! at a time, so each device in flight has a slot of its own (an engine); the
//! coordinator alone picks the next device and takes in each finished one,
//! so the frontier, the logins rules are judged on and the hop chains stay
//! in one place, and a device found by another is never started before the
//! one that found it has finished. The in-flight devices run in this task,
//! so they may borrow what the run shares.

use std::future::Future;

use futures_util::stream::{FuturesUnordered, StreamExt};

/// What the coordinator wants next.
pub enum Next<J> {
    /// Collect this one.
    Job(J),
    /// Nothing to start now: wait for one in flight to finish, or end the
    /// run if none is.
    Wait,
    /// End the run: start nothing more, let what is in flight finish.
    Stop,
}

/// The coordinator: the one place a device is chosen and a finished one is
/// taken in.
pub trait Coordinator {
    type Job;
    type Done;
    fn next(&mut self) -> Next<Self::Job>;
    /// A finished device. `false` ends the run (cancelled, or the session
    /// engine cannot be started again): nothing more is started.
    fn done(&mut self, done: Self::Done) -> bool;
}

/// Runs the coordinator's devices on the slots, one device per slot at a
/// time, until it has nothing left and nothing is in flight, or it stops.
/// Every slot is handed back, so each can be closed.
pub async fn drive<C, S, F, Fut>(coordinator: &mut C, slots: Vec<S>, visit: F) -> Vec<S>
where
    C: Coordinator,
    F: Fn(C::Job, S) -> Fut,
    Fut: Future<Output = (S, C::Done)>,
{
    let mut free = slots;
    let mut flying = FuturesUnordered::new();
    let mut stopping = false;
    loop {
        while !stopping && !free.is_empty() {
            match coordinator.next() {
                Next::Job(job) => {
                    let slot = free.pop().expect("a free slot");
                    flying.push(visit(job, slot));
                }
                Next::Wait => break,
                Next::Stop => stopping = true,
            }
        }
        let Some((slot, done)) = flying.next().await else {
            break;
        };
        free.push(slot);
        if !coordinator.done(done) {
            stopping = true;
        }
    }
    free
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::time::Duration;

    /// A network as neighbour lists: each device collected tells the
    /// coordinator the ones it found, as a neighbour table would.
    struct Crawl {
        network: BTreeMap<&'static str, Vec<&'static str>>,
        queue: Vec<&'static str>,
        seen: Vec<&'static str>,
        finished: Vec<&'static str>,
        stop_after: Option<usize>,
    }

    impl Coordinator for Crawl {
        type Job = &'static str;
        type Done = &'static str;
        fn next(&mut self) -> Next<&'static str> {
            if self.stop_after.is_some_and(|n| self.finished.len() >= n) {
                return Next::Stop;
            }
            match self.queue.pop() {
                Some(d) => Next::Job(d),
                None => Next::Wait,
            }
        }
        fn done(&mut self, d: &'static str) -> bool {
            self.finished.push(d);
            for n in &self.network[d] {
                if !self.seen.contains(n) {
                    self.seen.push(n);
                    self.queue.insert(0, n);
                }
            }
            !self.stop_after.is_some_and(|n| self.finished.len() >= n)
        }
    }

    fn campus() -> Crawl {
        let network: BTreeMap<&str, Vec<&str>> = [
            ("core", vec!["dist-1", "dist-2"]),
            ("dist-1", vec!["core", "acc-1", "acc-2", "acc-3"]),
            ("dist-2", vec!["core", "acc-4", "acc-5"]),
            ("acc-1", vec!["dist-1"]),
            ("acc-2", vec!["dist-1"]),
            ("acc-3", vec!["dist-1"]),
            ("acc-4", vec!["dist-2"]),
            ("acc-5", vec!["dist-2"]),
        ]
        .into_iter()
        .collect();
        Crawl {
            network,
            queue: vec!["core"],
            seen: vec!["core"],
            finished: Vec::new(),
            stop_after: None,
        }
    }

    /// Every device is collected once, never more than the slots at a time,
    /// several at once where the network allows, and each after the device
    /// that found it.
    #[tokio::test(flavor = "current_thread")]
    async fn devices_run_side_by_side_up_to_the_slots_and_after_their_finder() {
        let mut crawl = campus();
        let flying = Cell::new(0usize);
        let most = Cell::new(0usize);
        // What had landed when each device started.
        let landed: RefCell<Vec<&str>> = RefCell::new(Vec::new());
        let before: RefCell<BTreeMap<&str, Vec<&str>>> = RefCell::new(BTreeMap::new());
        let slots = drive(&mut crawl, vec![1, 2, 3], |d, slot| {
            let (flying, most, landed, before) = (&flying, &most, &landed, &before);
            async move {
                before.borrow_mut().insert(d, landed.borrow().clone());
                flying.set(flying.get() + 1);
                most.set(most.get().max(flying.get()));
                // The access switches are slow, so the others overtake them.
                tokio::time::sleep(Duration::from_millis(if d.starts_with("acc") {
                    30
                } else {
                    5
                }))
                .await;
                flying.set(flying.get() - 1);
                landed.borrow_mut().push(d);
                (slot, d)
            }
        })
        .await;
        let mut finished = crawl.finished.clone();
        finished.sort();
        assert_eq!(
            finished,
            vec!["acc-1", "acc-2", "acc-3", "acc-4", "acc-5", "core", "dist-1", "dist-2"]
        );
        assert_eq!(most.get(), 3, "three slots, three at once");
        let mut back = slots;
        back.sort();
        assert_eq!(back, vec![1, 2, 3], "every slot comes back");
        let before = before.into_inner();
        for (d, finder) in [
            ("dist-1", "core"),
            ("dist-2", "core"),
            ("acc-1", "dist-1"),
            ("acc-3", "dist-1"),
            ("acc-5", "dist-2"),
        ] {
            assert!(
                before[d].contains(&finder),
                "{d} started before {finder}, which found it, had finished: {before:?}"
            );
        }
    }

    /// One slot is the old way: one device after another, in the order the
    /// coordinator gives them.
    #[tokio::test(flavor = "current_thread")]
    async fn one_slot_is_one_device_at_a_time() {
        let mut crawl = campus();
        let order: RefCell<Vec<&str>> = RefCell::new(Vec::new());
        drive(&mut crawl, vec![()], |d, slot| {
            let order = &order;
            async move {
                order.borrow_mut().push(d);
                (slot, d)
            }
        })
        .await;
        assert_eq!(order.into_inner(), crawl.finished);
        assert_eq!(crawl.finished.len(), 8);
    }

    /// A stop starts nothing more, and what is in flight still finishes and
    /// hands its slot back.
    #[tokio::test(flavor = "current_thread")]
    async fn a_stop_starts_nothing_more_and_lets_the_flying_land() {
        let mut crawl = campus();
        crawl.stop_after = Some(2);
        let slots = drive(&mut crawl, vec![1, 2], |d, slot| async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            (slot, d)
        })
        .await;
        assert_eq!(slots.len(), 2);
        assert!(crawl.finished.len() <= 3, "{:?}", crawl.finished);
        assert!(!crawl.queue.is_empty(), "devices were left");
    }
}
