//! An FTD and an Arista EOS switch (`networks/site-ftd-eos`) collected
//! through the real Python sidecar, as the app runs it. The FTD answers the
//! ASA catalog's fingerprint and is opened with the catalog's FTD session,
//! its bare `>` prompt with no `enable` and its pager answered, whether the
//! run recognises it, starts from a hint, or asks it again live; a command
//! it refuses is stored as refused. Every command the FTD is sent is a read.
//!
//! Needs the development sidecar (`sidecar/.venv`, or
//! `CORELENS_SIDECAR_PYTHON`); without one each test says so and passes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::sidecar::{Auth, Sidecar, SidecarLocation};
use corelens_sim::{Network, Simulator};

const FTD: &str = "FTD-1";
const EOS: &str = "CORE-SW";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dev_sidecar() -> Option<SidecarLocation> {
    let templates = repo().join("resources/templates/ntc");
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo().join("sidecar"));
        return Some(SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates,
        });
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    let found = venv.exists().then(|| SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates,
    });
    if found.is_none() {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
    }
    found
}

fn network() -> Network {
    Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/site-ftd-eos")).unwrap()
}

fn catalogs() -> Vec<Catalog> {
    load_dir(&repo().join("resources/catalog")).unwrap()
}

fn auth_of(net: &Network, name: &str) -> Auth {
    let d = net.device(name).unwrap();
    Auth {
        username: d.login.username.clone(),
        password: d.login.password.clone(),
        enable: d.login.enable.clone(),
        private_key: None,
    }
}

fn target(net: &Network, sim: &Simulator, name: &str, os_hint: Option<&str>) -> Target {
    let d = net.device(name).unwrap();
    Target {
        host: d.spec.address.clone(),
        port: sim.port(),
        os_hint: os_hint.map(str::to_string),
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    }
}

/// Each device of `net` collected in turn, `hint` given to the FTD.
async fn collect_all(
    location: &SidecarLocation,
    net: &Network,
    hint: Option<&str>,
) -> (BTreeMap<String, DeviceRun>, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let catalogs = catalogs();
    let mut sidecar = Sidecar::spawn(location).await.expect("the sidecar starts");
    let mut runs = BTreeMap::new();
    for d in &net.devices {
        let t = target(
            net,
            &sim,
            &d.spec.name,
            if d.spec.name == FTD { hint } else { None },
        );
        let run = collect_device(
            &mut sidecar,
            &catalogs,
            &t,
            &auth_of(net, &d.spec.name),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        runs.insert(d.spec.name.clone(), run);
    }
    sidecar.quit().await;
    (runs, sim)
}

/// What a collection must give the same way twice: whether it failed, the
/// OS, and per step its command, outcome and number of rows.
fn shape(run: &DeviceRun) -> (Option<String>, Option<String>, Vec<String>) {
    let steps = run
        .results
        .iter()
        .map(|r| {
            format!(
                "{} {} {} rows",
                r.step.cmd,
                r.outcome.status,
                r.outcome.rows.len()
            )
        })
        .collect();
    (run.failure.clone(), run.os.clone(), steps)
}

fn step<'a>(run: &'a DeviceRun, cmd: &str) -> &'a corelens_collect::run::StepResult {
    run.results
        .iter()
        .find(|r| r.step.cmd == cmd)
        .unwrap_or_else(|| {
            panic!(
                "`{cmd}` was not run: {:?}",
                run.results.iter().map(|r| &r.step.cmd).collect::<Vec<_>>()
            )
        })
}

/// Everything the FTD was sent is a read: no `enable`, no `configure`, no
/// `system support` or `expert`, no paging command an FTD does not have.
fn assert_ftd_only_read(sim: &Simulator) {
    let sent: Vec<String> = sim
        .asked()
        .into_iter()
        .filter(|a| a.device == FTD)
        .map(|a| a.command)
        .collect();
    assert!(!sent.is_empty(), "the FTD was never asked anything");
    for c in &sent {
        let first = c.split_whitespace().next().unwrap_or_default();
        assert!(
            !matches!(
                first,
                "enable" | "configure" | "conf" | "system" | "expert" | "terminal"
            ) || c == "terminal length 0",
            "the FTD was sent `{c}`"
        );
        assert!(
            c == "terminal length 0"
                || corelens_catalog::verdict(c) == corelens_catalog::Verdict::Ok,
            "`{c}` is not a read"
        );
    }
}

/// The FTD, recognised with no hint, its pager on: opened as an FTD, every
/// paged reply read whole, rows for its catalog's steps, and the same
/// steps, outcomes and row counts as with no pager. The EOS switch beside
/// it collects too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ftd_with_its_pager_on_is_collected_as_an_ftd() {
    let Some(location) = dev_sidecar() else {
        return;
    };
    let net = network();
    let paging = net.paging_on();
    let (plain, _) = collect_all(&location, &net, None).await;
    let (paged, sim) = collect_all(&location, &paging, None).await;
    let run = &paged[FTD];
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_asa"));
    assert!(
        run.log.iter().any(|l| l.contains("opened as cisco_ftd")),
        "{:?}",
        run.log
    );
    assert_eq!(run.prompt.trim(), ">");
    let stopped: Vec<String> = sim
        .paged()
        .into_iter()
        .filter(|a| a.device == FTD)
        .map(|a| a.command)
        .collect();
    assert!(
        stopped.iter().any(|c| c == "show running-config") && stopped.len() >= 5,
        "the FTD's long replies stopped at its pager: {stopped:?}"
    );
    for cmd in [
        "show interface ip brief",
        "show nameif",
        "show route",
        "show arp",
        "show nat",
        "show running-config access-list",
        "show running-config object network",
        "show crypto ipsec sa",
        "show interface",
    ] {
        let s = step(run, cmd);
        assert_eq!(s.outcome.status, "ok", "`{cmd}`: {:?}", s.outcome.error);
        assert!(!s.outcome.rows.is_empty(), "`{cmd}` gave no rows");
    }
    let nameif = &step(run, "show nameif").outcome.rows;
    assert!(
        nameif.iter().any(|r| r.to_string().contains("outside"))
            && nameif.iter().any(|r| r.to_string().contains("inside")),
        "{nameif:?}"
    );
    // Nothing of the pager is left in what was stored.
    for r in &run.results {
        let text = serde_json::to_string(&r.outcome.rows).unwrap();
        assert!(
            !text.contains("More --") && !text.contains("<---"),
            "`{}` kept the pager: {text}",
            r.step.cmd
        );
    }
    let answered = run
        .results
        .iter()
        .filter(|r| r.outcome.status == "ok")
        .count();
    assert!(
        answered * 10 >= run.results.len() * 7,
        "{answered} of {} answered: {:?}",
        run.results.len(),
        run.results
            .iter()
            .map(|r| format!("{} {}", r.step.cmd, r.outcome.status))
            .collect::<Vec<_>>()
    );
    for (name, r) in &plain {
        assert_eq!(r.failure, None, "{name} failed without paging: {:?}", r.log);
        assert_eq!(
            shape(&paged[name]),
            shape(r),
            "{name}: paging changed the collection"
        );
    }
    assert_ftd_only_read(&sim);
    let eos = &paged[EOS];
    assert_eq!(eos.os.as_deref(), Some("arista_eos"));
}

/// The EOS switch is recognised and read, its JSON forms among them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_eos_switch_beside_it_is_collected() {
    let Some(location) = dev_sidecar() else {
        return;
    };
    let net = network();
    let (runs, _) = collect_all(&location, &net, None).await;
    let run = &runs[EOS];
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("arista_eos"));
    let ok: Vec<&str> = run
        .results
        .iter()
        .filter(|r| r.outcome.status == "ok" && !r.outcome.rows.is_empty())
        .map(|r| r.step.cmd.as_str())
        .collect();
    assert!(ok.len() >= 15, "{} steps gave rows: {ok:?}", ok.len());
    let answered = run
        .results
        .iter()
        .filter(|r| r.outcome.status == "ok")
        .count();
    assert!(
        answered * 10 >= run.results.len() * 8,
        "{answered} of {} answered: {:?}",
        run.results.len(),
        run.results
            .iter()
            .map(|r| format!("{} {}", r.step.cmd, r.outcome.status))
            .collect::<Vec<_>>()
    );
}

/// A command the FTD refuses (CLISH's `Invalid command:`) is stored as
/// refused, not as an answer: one it has no reply to, and one it has a
/// reply for that it is made to refuse.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_the_ftd_refuses_is_stored_as_refused() {
    let Some(location) = dev_sidecar() else {
        return;
    };
    let mut net = network();
    let ftd = net.devices.iter_mut().find(|d| d.spec.name == FTD).unwrap();
    ftd.spec.refuse.push("show arp".into());
    assert!(ftd.replies.remove("show-vpn-sessiondb-summary").is_some());
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut sidecar = Sidecar::spawn(&location).await.expect("the sidecar starts");
    let run = collect_device(
        &mut sidecar,
        &catalogs(),
        &target(&net, &sim, FTD, None),
        &auth_of(&net, FTD),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    sidecar.quit().await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    for cmd in ["show arp", "show vpn-sessiondb summary"] {
        let s = step(&run, cmd);
        assert_eq!(s.outcome.status, "unsupported", "`{cmd}`: {:?}", s.outcome);
        assert!(s.outcome.rows.is_empty(), "`{cmd}`: {:?}", s.outcome.rows);
    }
    let refused: Vec<String> = sim
        .asked()
        .into_iter()
        .filter(|a| a.device == FTD && !a.answered)
        .map(|a| a.command)
        .collect();
    assert!(
        refused.iter().any(|c| c == "show arp")
            && refused.iter().any(|c| c == "show vpn-sessiondb summary"),
        "{refused:?}"
    );
    assert_ftd_only_read(&sim);
}

/// A run that starts from a hint opens the FTD as an FTD, whether the hint
/// names the catalog's OS or the FTD itself: the catalog's fingerprint
/// probe alone is read first, on a session of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hint_opens_the_ftd_as_an_ftd() {
    let Some(location) = dev_sidecar() else {
        return;
    };
    let net = network().paging_on();
    for hint in ["cisco_asa", "cisco_ftd"] {
        let (runs, sim) = collect_all(&location, &net, Some(hint)).await;
        let run = &runs[FTD];
        assert_eq!(run.failure, None, "hint {hint}: {:?}", run.log);
        assert_eq!(run.os.as_deref(), Some("cisco_asa"), "hint {hint}");
        assert!(
            run.log.iter().any(|l| l.contains("opened as cisco_ftd")),
            "hint {hint}: {:?}",
            run.log
        );
        let s = step(run, "show interface ip brief");
        assert_eq!(s.outcome.status, "ok", "hint {hint}: {:?}", s.outcome.error);
        assert!(!s.outcome.rows.is_empty(), "hint {hint}");
        let versions = sim
            .asked()
            .into_iter()
            .filter(|a| a.device == FTD && a.command == "show version")
            .count();
        assert!(
            versions >= 1,
            "hint {hint}: the fingerprint probe was not read"
        );
        assert_ftd_only_read(&sim);
    }
}

/// A path's FTD asked again live is opened as an FTD and answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ftd_asked_again_live_is_opened_as_an_ftd() {
    let Some(location) = dev_sidecar() else {
        return;
    };
    let mut net = network().paging_on();
    let ftd = net.devices.iter_mut().find(|d| d.spec.name == FTD).unwrap();
    ftd.spec
        .aliases
        .insert("show route 10.50.10.25".into(), "show route".into());
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let catalogs = catalogs();
    let asa = catalogs.iter().find(|c| c.os == "cisco_asa").unwrap();
    let mut sidecar = Sidecar::spawn(&location).await.expect("the sidecar starts");
    let vars: BTreeMap<String, String> = [("dst".to_string(), "10.50.10.25".to_string())]
        .into_iter()
        .collect();
    let live = corelens_collect::live::ask(
        &mut sidecar,
        asa,
        &target(&net, &sim, FTD, Some("cisco_asa")),
        &auth_of(&net, FTD),
        &RunOptions::default(),
        &vars,
        None,
    )
    .await;
    sidecar.quit().await;
    assert_eq!(live.failure, None, "{:?}", live.log);
    let route = live
        .answers
        .iter()
        .find(|a| a.id == "show_route_dst")
        .unwrap_or_else(|| panic!("{:?}", live.answers));
    assert_eq!(
        (route.command.as_str(), route.status.as_str()),
        ("show route 10.50.10.25", "ok"),
        "{route:?}"
    );
    assert!(!route.rows.is_empty(), "{route:?}");
    assert!(live.host_key.is_some());
    assert_ftd_only_read(&sim);
}
