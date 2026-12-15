//! What a person sets for a collection run, held to it with a scripted
//! engine and no network: logins one at a time behind a push factor, a
//! device's time budget, retries of a port that did not answer, and never
//! two sessions on one device or through one jump host at once.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::follow::{Frontier, InFlight, Limits};
use corelens_collect::pool::{drive, Coordinator, Next};
use corelens_collect::run::{
    collect_device, Dialer, Dialled, RunEvent, RunOptions, RunSink, Target, Transport, ViaHop,
};
use corelens_collect::session::{Allowed, CollectorSession, Reply, SessionError};
use corelens_collect::sidecar::Auth;
use serde_json::{json, Value};

fn catalogs() -> Vec<Catalog> {
    load_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog")).unwrap()
}

fn auth() -> Auth {
    Auth {
        username: "reader".into(),
        password: "not-a-real-password-fixture".into(),
        enable: None,
        private_key: None,
    }
}

fn target(host: &str) -> Target {
    Target {
        host: host.into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        ..Default::default()
    }
}

/// How many of something are under way now, and the most there ever were.
#[derive(Default, Clone)]
struct Gauge {
    now: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

impl Gauge {
    fn up(&self) {
        let n = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(n, Ordering::SeqCst);
    }
    fn down(&self) {
        self.now.fetch_sub(1, Ordering::SeqCst);
    }
    fn most(&self) -> usize {
        self.most.load(Ordering::SeqCst)
    }
}

/// An engine that takes its time: every open and every command waits, and
/// the gauges, shared by every engine of a run, count how many are under
/// way at once.
#[derive(Clone)]
struct Slow {
    open_ms: u64,
    run_ms: u64,
    /// The status every open answers.
    open_status: &'static str,
    opens: Gauge,
    runs: Gauge,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Slow {
    fn new(open_ms: u64, run_ms: u64) -> Slow {
        Slow {
            open_ms,
            run_ms,
            open_status: "ok",
            opens: Gauge::default(),
            runs: Gauge::default(),
            calls: Arc::default(),
        }
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn count(&self, prefix: &str) -> usize {
        self.calls()
            .iter()
            .filter(|c| c.starts_with(prefix))
            .count()
    }
}

impl CollectorSession for Slow {
    async fn open(
        &mut self,
        session: &str,
        host: &str,
        _port: u16,
        _os: &str,
        _auth: &Auth,
        _spec: &Value,
        _connect_ms: u64,
        _auth_ms: u64,
        _known: Option<&str>,
        transport: &str,
        _via: &[ViaHop],
    ) -> Result<Reply, SessionError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("open {transport} {host}"));
        self.opens.up();
        tokio::time::sleep(Duration::from_millis(self.open_ms)).await;
        self.opens.down();
        Ok(Reply {
            status: self.open_status.into(),
            session: Some(session.into()),
            error: (self.open_status != "ok").then(|| format!("fixture {}", self.open_status)),
            extra: [("prompt".to_string(), json!("FIXTURE#"))].into(),
            ..Default::default()
        })
    }
    async fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        _parser: &str,
        _also: &[String],
        _timeout_ms: u64,
    ) -> Result<Reply, SessionError> {
        let cmd = cmd.as_str().to_string();
        self.calls.lock().unwrap().push(format!("run {cmd}"));
        self.runs.up();
        tokio::time::sleep(Duration::from_millis(self.run_ms)).await;
        self.runs.down();
        let raw = if cmd == "show version" {
            "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E7"
        } else {
            ""
        };
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            cmd: Some(cmd),
            raw: raw.into(),
            ..Default::default()
        })
    }
    async fn switch(
        &mut self,
        session: &str,
        _kind: &str,
        _name: Option<&str>,
    ) -> Result<Reply, SessionError> {
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            ..Default::default()
        })
    }
    async fn close(&mut self, session: &str) -> Result<Reply, SessionError> {
        self.calls.lock().unwrap().push("close".into());
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            ..Default::default()
        })
    }
    async fn quit(self) {}
}

/// The run's devices, in order, one per job.
struct Queue(VecDeque<Target>);

impl Coordinator for Queue {
    type Job = Target;
    type Done = ();
    fn next(&mut self) -> Next<Target> {
        match self.0.pop_front() {
            Some(t) => Next::Job(t),
            None => Next::Wait,
        }
    }
    fn done(&mut self, _: ()) -> bool {
        true
    }
}

/// Four devices on four slots, every one's engine sharing the gauges.
async fn four_at_once(options: &RunOptions) -> Slow {
    let catalogs = catalogs();
    let engine = Slow::new(50, 5);
    let mut queue = Queue(
        ["192.0.2.11", "192.0.2.12", "192.0.2.13", "192.0.2.14"]
            .into_iter()
            .map(target)
            .collect(),
    );
    let slots = vec![
        engine.clone(),
        engine.clone(),
        engine.clone(),
        engine.clone(),
    ];
    drive(&mut queue, slots, |t, mut slot| {
        let (catalogs, options) = (&catalogs, options);
        async move {
            let run = collect_device(
                &mut slot,
                catalogs,
                &t,
                &auth(),
                &RunOptions {
                    light_only: true,
                    ..options.clone()
                },
                &corelens_collect::run::Quiet,
            )
            .await;
            assert_eq!(run.failure, None, "{}: {:?}", t.host, run.log);
            (slot, ())
        }
    })
    .await;
    engine
}

/// With a push factor, one login is under way at a time across every slot,
/// while the devices' commands still run side by side; without it, the
/// four logins go together.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn logins_wait_their_turn_behind_a_push_factor() {
    let gated = four_at_once(&RunOptions {
        login_gate: Some(Arc::new(tokio::sync::Mutex::new(()))),
        ..Default::default()
    })
    .await;
    assert_eq!(gated.count("open "), 4, "{:?}", gated.calls());
    assert_eq!(gated.opens.most(), 1, "one login at a time");
    assert!(
        gated.runs.most() > 1,
        "commands still overlap: at most {} at once",
        gated.runs.most()
    );

    let free = four_at_once(&RunOptions::default()).await;
    assert_eq!(
        free.opens.most(),
        4,
        "without the tick the logins go together"
    );
}

/// Every event a run sends, as words.
#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl RunSink for Heard {
    fn event(&self, ev: RunEvent<'_>) {
        let said = match ev {
            RunEvent::Retrying { attempt } => format!("retrying {attempt}"),
            RunEvent::Step(s) => format!("step {}", s.step.cmd),
            _ => return,
        };
        self.0.lock().unwrap().push(said);
    }
}

/// A device that answers every command slowly is given up on once its time
/// is spent: before the next command, with what it answered kept, its
/// session closed as usual, and the step it stopped at named.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_device_out_of_time_keeps_what_it_answered() {
    let catalogs = catalogs();
    let engine = Slow::new(10, 300);
    let mut slot = engine.clone();
    let started = tokio::time::Instant::now();
    let run = collect_device(
        &mut slot,
        &catalogs,
        &target("192.0.2.21"),
        &auth(),
        &RunOptions {
            device_budget: Some(Duration::from_secs(2)),
            ..Default::default()
        },
        &corelens_collect::run::Quiet,
    )
    .await;
    let took = started.elapsed();
    assert_eq!(run.failure.as_deref(), Some("budget"), "{:?}", run.log);
    assert!(
        took < Duration::from_secs(3),
        "the device took {took:?} on a 2 s budget"
    );
    assert!(!run.results.is_empty(), "what was answered is kept");
    assert_eq!(engine.calls().last().map(String::as_str), Some("close"));
    assert!(
        run.log
            .iter()
            .any(|l| l.starts_with("out of time after 2 s, before `")),
        "{:?}",
        run.log
    );
    // Without a budget the same device answers its whole plan.
    let mut slot = Slow::new(10, 300);
    let whole = collect_device(
        &mut slot,
        &catalogs,
        &target("192.0.2.21"),
        &auth(),
        &RunOptions::default(),
        &corelens_collect::run::Quiet,
    )
    .await;
    assert_eq!(whole.failure, None, "{:?}", whole.log);
    assert!(whole.results.len() > run.results.len());
}

/// A dialler that answers as scripted, one answer per dial, and counts them.
fn scripted_dial(answers: Vec<Dialled>) -> (Dialer, Arc<AtomicUsize>) {
    let dials = Arc::new(AtomicUsize::new(0));
    let counted = dials.clone();
    let answers = Arc::new(Mutex::new(VecDeque::from(answers)));
    let dial: Dialer = Arc::new(move |_host: String, _port: u16, _timeout: Duration| {
        counted.fetch_add(1, Ordering::SeqCst);
        let next = answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Dialled::Answered);
        Box::pin(async move { next })
    });
    (dial, dials)
}

fn silent() -> Dialled {
    Dialled::Silent("no answer within 8000 ms".into())
}

/// A login port that does not answer is dialled again, 2 s then 4 s later,
/// and the login is sent once, after it answered; a refused port and a
/// login that timed out after the port answered are not tried again; and
/// a port that never answers ends the device with nothing sent.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_silent_port_is_tried_again_and_a_login_is_sent_once() {
    let catalogs = catalogs();
    let collect = |engine: Slow, options: RunOptions, t: Target| {
        let catalogs = catalogs.clone();
        async move {
            let heard = Heard::default();
            let mut slot = engine.clone();
            let started = tokio::time::Instant::now();
            let run = collect_device(
                &mut slot,
                &catalogs,
                &t,
                &auth(),
                &RunOptions {
                    light_only: true,
                    ..options
                },
                &heard,
            )
            .await;
            (run, heard.0.into_inner().unwrap(), started.elapsed())
        }
    };

    // Twice silent, then it answers.
    let (dial, dials) = scripted_dial(vec![silent(), silent(), Dialled::Answered]);
    let engine = Slow::new(10, 1);
    let (run, heard, took) = collect(
        engine.clone(),
        RunOptions {
            retries: 2,
            dial,
            ..Default::default()
        },
        target("192.0.2.31"),
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(dials.load(Ordering::SeqCst), 3);
    assert_eq!(engine.count("open "), 1, "one login: {:?}", engine.calls());
    assert_eq!(
        heard
            .iter()
            .filter(|h| h.starts_with("retrying"))
            .collect::<Vec<_>>(),
        ["retrying 1", "retrying 2"]
    );
    let retried: Vec<&String> = run
        .log
        .iter()
        .filter(|l| l.contains("trying again"))
        .collect();
    assert_eq!(retried.len(), 2, "{:?}", run.log);
    assert!(retried[0].contains("in 2 s") && retried[1].contains("in 4 s"));
    assert!(took >= Duration::from_secs(6), "waited {took:?}");

    // Refused: the device is there; the open says the rest, once.
    let (dial, dials) = scripted_dial(vec![Dialled::Refused]);
    let mut engine = Slow::new(10, 1);
    engine.open_status = "error";
    let (run, heard, _) = collect(
        engine.clone(),
        RunOptions {
            retries: 3,
            dial,
            ..Default::default()
        },
        target("192.0.2.32"),
    )
    .await;
    assert_eq!(dials.load(Ordering::SeqCst), 1);
    assert_eq!(engine.count("open "), 1);
    assert!(
        heard.iter().all(|h| !h.starts_with("retrying")),
        "{heard:?}"
    );
    assert_eq!(run.failure.as_deref(), Some("error"));

    // The port answered and the login timed out: a login may have been
    // sent, so it is not sent again.
    let (dial, dials) = scripted_dial(vec![Dialled::Answered]);
    let mut engine = Slow::new(10, 1);
    engine.open_status = "timeout";
    let (run, _, _) = collect(
        engine.clone(),
        RunOptions {
            retries: 3,
            dial,
            ..Default::default()
        },
        target("192.0.2.33"),
    )
    .await;
    assert_eq!(dials.load(Ordering::SeqCst), 1);
    assert_eq!(engine.count("open "), 1);
    assert_eq!(run.failure.as_deref(), Some("timeout"));

    // Never answers, over SSH alone: no login is sent at all.
    let (dial, dials) = scripted_dial(vec![silent(), silent(), silent()]);
    let engine = Slow::new(10, 1);
    let (run, _, _) = collect(
        engine.clone(),
        RunOptions {
            retries: 2,
            dial,
            ..Default::default()
        },
        target("192.0.2.34"),
    )
    .await;
    assert_eq!(dials.load(Ordering::SeqCst), 3);
    assert_eq!(engine.count("open "), 0, "{:?}", engine.calls());
    assert_eq!(run.failure.as_deref(), Some("timeout"));

    // Never answers on SSH, telnet allowed: the open goes on as it always
    // has, SSH then telnet.
    let (dial, _) = scripted_dial(vec![silent(), silent()]);
    let mut engine = Slow::new(10, 1);
    engine.open_status = "timeout";
    let (_, _, _) = collect(
        engine.clone(),
        RunOptions {
            retries: 1,
            dial,
            ..Default::default()
        },
        Target {
            transport: Transport::SshThenTelnet,
            ..target("192.0.2.35")
        },
    )
    .await;
    assert_eq!(
        engine
            .calls()
            .iter()
            .filter(|c| c.starts_with("open "))
            .cloned()
            .collect::<Vec<_>>(),
        ["open ssh 192.0.2.35", "open telnet 192.0.2.35"]
    );

    // Through another device: the port is not this machine's to dial.
    let (dial, dials) = scripted_dial(vec![silent()]);
    let engine = Slow::new(10, 1);
    let (_, _, _) = collect(
        engine.clone(),
        RunOptions {
            retries: 3,
            dial,
            ..Default::default()
        },
        Target {
            via: vec![ViaHop {
                host: "192.0.2.1".into(),
                port: 22,
                known_host_key: None,
                hop_command: "ssh -l reader 192.0.2.36".into(),
                jump_login: None,
            }],
            ..target("192.0.2.36")
        },
    )
    .await;
    assert_eq!(dials.load(Ordering::SeqCst), 0);
}

/// A device whose time ran out while its port was dialled again is not
/// logged in to at all, not even to find out what it is: a login that
/// cannot be used is not sent, and behind a push factor not asked of a
/// person.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn no_login_is_sent_once_the_time_is_spent() {
    let catalogs = catalogs();
    // Silent at once, then answering only after two seconds more: the
    // three-second budget is spent by the time the port answers.
    let dials = Arc::new(AtomicUsize::new(0));
    let counted = dials.clone();
    let dial: Dialer = Arc::new(move |_host: String, _port: u16, _timeout: Duration| {
        let nth = counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            if nth == 0 {
                silent()
            } else {
                tokio::time::sleep(Duration::from_secs(2)).await;
                Dialled::Answered
            }
        })
    });
    let engine = Slow::new(10, 1);
    let mut slot = engine.clone();
    // No OS hint: the first login would be the fingerprint's.
    let run = collect_device(
        &mut slot,
        &catalogs,
        &Target {
            os_hint: None,
            ..target("192.0.2.41")
        },
        &auth(),
        &RunOptions {
            retries: 1,
            dial,
            device_budget: Some(Duration::from_secs(3)),
            ..Default::default()
        },
        &corelens_collect::run::Quiet,
    )
    .await;
    assert_eq!(dials.load(Ordering::SeqCst), 2);
    assert_eq!(
        engine.count("open "),
        0,
        "a login sent with no time left: {:?}",
        engine.calls()
    );
    assert_eq!(run.failure.as_deref(), Some("budget"), "{:?}", run.log);
    assert!(
        run.log
            .iter()
            .any(|l| l.starts_with("out of time after 3 s")),
        "{:?}",
        run.log
    );
}

/// A crawl as the collection's coordinator runs it: devices from the
/// frontier, a device's neighbours learned when it finishes, each followed
/// device reached through the one that found it, and the name a neighbour
/// gave an address known before it is dialled.
struct Crawl {
    frontier: Frontier,
    in_flight: InFlight,
    /// Neighbours by device.
    network: BTreeMap<&'static str, Vec<&'static str>>,
    /// What a neighbour said each address is called.
    said: HashMap<String, String>,
    found_by: HashMap<String, String>,
}

struct Job {
    host: String,
    via: Vec<String>,
    hold: corelens_collect::follow::Hold,
}

impl Crawl {
    fn via(&self, host: &str) -> Vec<String> {
        self.found_by.get(host).cloned().into_iter().collect()
    }
}

impl Coordinator for Crawl {
    type Job = Job;
    type Done = Job;
    fn next(&mut self) -> Next<Job> {
        let (in_flight, said, found_by) = (&self.in_flight, &self.said, &self.found_by);
        let pick = self.frontier.next_device_where(|h, same_device| {
            let via: Vec<String> = found_by.get(h).cloned().into_iter().collect();
            in_flight.is_free(
                &InFlight::hold_for(h, said.get(h).map(String::as_str), &via)
                    .with_addresses(same_device),
            )
        });
        let Some((host, _)) = pick else {
            return Next::Wait;
        };
        let via = self.via(&host);
        let hold = self.in_flight.take(InFlight::hold_for(
            &host,
            self.said.get(&host).map(String::as_str),
            &via,
        ));
        Next::Job(Job { host, via, hold })
    }
    fn done(&mut self, job: Job) -> bool {
        self.in_flight.release(&job.hold);
        let next: Vec<String> = self.network[job.host.as_str()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        for n in &next {
            self.found_by
                .entry(n.clone())
                .or_insert_with(|| job.host.clone());
        }
        self.frontier
            .learn(0, std::slice::from_ref(&job.host), &next);
        true
    }
}

/// Two seeds that a neighbour named as one device are never logged in to at
/// once, nor are three devices reached through one parent; the run still
/// collects every one of them, four slots or not.
#[tokio::test(flavor = "current_thread")]
async fn never_two_sessions_on_one_device_or_through_one_jump_host() {
    let seeds: Vec<String> = ["192.0.2.1", "192.0.2.2", "192.0.2.3"]
        .map(String::from)
        .to_vec();
    let mut crawl = Crawl {
        frontier: Frontier::new(
            &seeds,
            Limits {
                max_hops: 1,
                max_devices: 50,
                subnets: vec![corelens_collect::follow::parse_subnet("192.0.2.0/24").unwrap()],
                ..Default::default()
            },
        ),
        in_flight: InFlight::default(),
        network: [
            ("192.0.2.1", vec![]),
            ("192.0.2.2", vec![]),
            ("192.0.2.3", vec!["192.0.2.31", "192.0.2.32", "192.0.2.33"]),
            ("192.0.2.31", vec![]),
            ("192.0.2.32", vec![]),
            ("192.0.2.33", vec![]),
        ]
        .into_iter()
        .collect(),
        // One device under two addresses, its name given with and
        // without its domain by two neighbours.
        said: [
            ("192.0.2.1".to_string(), "CORE-A".to_string()),
            ("192.0.2.2".to_string(), "core-a.example.net".to_string()),
        ]
        .into_iter()
        .collect(),
        found_by: HashMap::new(),
    };
    let named = crawl.said.clone();
    // Sessions now on each device, by its name where one was given, and
    // the most there ever were.
    let on: Mutex<BTreeMap<String, (usize, usize)>> = Mutex::default();
    let key = |h: &str| {
        named
            .get(h)
            .map(|n| n.split('.').next().unwrap().to_ascii_lowercase())
            .unwrap_or_else(|| h.to_string())
    };
    let collected: Mutex<Vec<String>> = Mutex::default();
    drive(&mut crawl, vec![1, 2, 3, 4], |job, slot| {
        let (on, collected, key) = (&on, &collected, &key);
        async move {
            let places: Vec<String> = std::iter::once(key(&job.host))
                .chain(job.via.iter().map(|v| key(v)))
                .collect();
            for p in &places {
                let mut on = on.lock().unwrap();
                let e = on.entry(p.clone()).or_default();
                e.0 += 1;
                e.1 = e.1.max(e.0);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            for p in &places {
                on.lock().unwrap().get_mut(p).unwrap().0 -= 1;
            }
            collected.lock().unwrap().push(job.host.clone());
            (slot, job)
        }
    })
    .await;
    let on = on.into_inner().unwrap();
    assert_eq!(on["core-a"].1, 1, "two sessions on one device: {on:?}");
    assert_eq!(
        on["192.0.2.3"].1, 1,
        "two sessions through one parent: {on:?}"
    );
    let mut collected = collected.into_inner().unwrap();
    collected.sort();
    assert_eq!(
        collected,
        [
            "192.0.2.1",
            "192.0.2.2",
            "192.0.2.3",
            "192.0.2.31",
            "192.0.2.32",
            "192.0.2.33"
        ]
    );
}
