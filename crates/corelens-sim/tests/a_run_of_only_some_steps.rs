//! A run told to keep only some of a catalog's steps sends the device
//! those and nothing else of its plan: what one device is asked when a
//! person wants one thing from it, its neighbours here, and not a
//! collection. Driven through the Rust session engine against a simulated
//! switch, with the simulator's own record of what it was sent.

use std::collections::BTreeSet;
use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog, Step};
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target};
use corelens_collect::rust_session::RustStart;
use corelens_collect::session::StartSession;
use corelens_collect::sidecar::Auth;
use corelens_sim::{Network, Simulator};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalogs() -> Vec<Catalog> {
    load_dir(&repo().join("resources/catalog")).unwrap()
}

/// The steps that read who is on the device's ports.
fn neighbours(step: &Step) -> bool {
    step.feeds.iter().any(|f| f == "neighbor")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_steps_kept_are_sent_and_they_read_as_in_a_full_run() {
    let net =
        Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/campus")).unwrap();
    let address = net
        .devices
        .iter()
        .find(|d| d.spec.name == "DIST-1")
        .unwrap()
        .spec
        .address
        .clone();
    let auth = Auth {
        username: net.spec.login.username.clone(),
        password: net.spec.login.password.clone(),
        enable: net.spec.login.enable.clone(),
        private_key: None,
    };
    let catalogs = catalogs();
    let mut rust = RustStart::new(repo().join("resources/templates/ntc"))
        .start()
        .await
        .expect("the Rust engine starts");
    let sent = |sim: &Simulator| -> Vec<String> {
        sim.asked()
            .into_iter()
            .filter(|a| a.device == "DIST-1")
            .map(|a| a.command)
            .collect()
    };

    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let target = Target {
        host: address.clone(),
        port: sim.port(),
        ..Default::default()
    };
    let some = collect_device(
        &mut rust,
        &catalogs,
        &target,
        &auth,
        &RunOptions {
            only: Some(neighbours),
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(some.failure, None, "{:?}", some.log);
    assert_eq!(some.os.as_deref(), Some("cisco_ios"));
    let kept: Vec<&str> = some.results.iter().map(|r| r.step.cmd.as_str()).collect();
    assert!(
        kept.contains(&"show cdp neighbors detail"),
        "the neighbour commands ran: {kept:?}"
    );
    assert!(
        some.results.iter().all(|r| neighbours(&r.step)),
        "a step the filter dropped ran: {kept:?}"
    );
    let asked_of_some = sent(&sim);

    // The same device collected whole, on a simulator of its own so that
    // its record is this run's alone.
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let target = Target {
        host: address,
        port: sim.port(),
        ..Default::default()
    };
    let whole = collect_device(
        &mut rust,
        &catalogs,
        &target,
        &auth,
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(whole.failure, None, "{:?}", whole.log);
    let asked_of_whole = sent(&sim);

    // Every step the whole run sent and the filter drops was not sent,
    // but for what both runs send before any plan: the commands a device
    // is recognised and measured by.
    let before_the_plan: BTreeSet<&str> = asked_of_whole
        .iter()
        .map(String::as_str)
        .take_while(|c| !whole.results.iter().any(|r| r.step.cmd == *c) || *c == "show version")
        .collect();
    let dropped: Vec<&str> = whole
        .results
        .iter()
        .filter(|r| !neighbours(&r.step))
        .map(|r| r.step.cmd.as_str())
        .filter(|c| !before_the_plan.contains(c))
        .collect();
    assert!(
        dropped.len() > 10,
        "the whole run sends much more: {dropped:?}"
    );
    for cmd in &dropped {
        assert!(
            !asked_of_some.iter().any(|a| a == cmd),
            "{cmd} was sent by the run that kept only neighbours: {asked_of_some:?}"
        );
    }
    assert!(
        asked_of_some.len() * 3 < asked_of_whole.len(),
        "{} of {} commands",
        asked_of_some.len(),
        asked_of_whole.len()
    );

    // What the kept steps read is what they read in the whole run.
    for r in &some.results {
        let same = whole
            .results
            .iter()
            .find(|w| w.step.cmd == r.step.cmd)
            .unwrap_or_else(|| panic!("{} is not in the whole run", r.step.cmd));
        assert_eq!(r.outcome.status, same.outcome.status, "{}", r.step.cmd);
        assert_eq!(r.outcome.rows, same.outcome.rows, "{}", r.step.cmd);
    }
}
