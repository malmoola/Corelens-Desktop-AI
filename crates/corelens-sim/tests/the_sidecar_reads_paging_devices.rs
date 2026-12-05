//! Every simulated network collected through the real Python sidecar twice:
//! once as the network is, once with every device paging as its platform
//! does by default (`Network::paging_on`). The session turns paging off
//! where the platform lets it and answers the pager where it does not, so
//! both collections give the same steps, the same outcomes and the same
//! row counts.
//!
//! Needs the development sidecar (`sidecar/.venv`, or
//! `CORELENS_SIDECAR_PYTHON`); without one it says so and passes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::sidecar::{Auth, Sidecar, SidecarLocation};
use corelens_sim::{Network, Simulator};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dev_sidecar() -> Option<SidecarLocation> {
    let templates = repo().join("resources/templates/ntc");
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR").map(PathBuf::from).unwrap_or_else(|_| repo().join("sidecar"));
        return Some(SidecarLocation { python: PathBuf::from(python), cwd, templates_dir: templates });
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    venv.exists().then(|| SidecarLocation { python: venv, cwd: repo().join("sidecar"), templates_dir: templates })
}

fn networks() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&root).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.join("network.yaml").is_file()).collect();
    out.sort();
    out
}

/// What a collection must give the same way twice: whether it failed, the
/// OS, and per step its command, context, outcome and number of rows.
fn shape(run: &DeviceRun) -> (Option<String>, Option<String>, Vec<String>) {
    let steps = run
        .results
        .iter()
        .map(|r| format!("{} [{}] {} {} rows", r.step.cmd, r.step.context.as_ref().map(|(k, n)| format!("{k} {n}")).unwrap_or_default(), r.outcome.status, r.outcome.rows.len()))
        .collect();
    (run.failure.clone(), run.os.clone(), steps)
}

async fn collect_all(location: &SidecarLocation, catalogs: &[Catalog], net: &Network) -> (BTreeMap<String, DeviceRun>, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let mut sidecar = Sidecar::spawn(location).await.expect("the sidecar starts");
    let mut runs = BTreeMap::new();
    for d in &net.devices {
        let target = Target { host: d.spec.address.clone(), port: sim.port(), os_hint: None, role_override: None, known_host_key: None, transport: Default::default(), via: Vec::new() };
        let auth = Auth { username: d.login.username.clone(), password: d.login.password.clone(), enable: d.login.enable.clone(), private_key: None };
        runs.insert(d.spec.name.clone(), collect_device(&mut sidecar, catalogs, &target, &auth, &RunOptions::default(), &Quiet).await);
    }
    sidecar.quit().await;
    (runs, sim)
}

/// FortiOS's `config vdom`, `edit <a VDOM it listed>` and `config global`:
/// the session entering a context, the only configuration words a reading
/// session types.
fn entering(net: &Network, device: &str, command: &str) -> bool {
    let contexts = net.device(device).map(|d| d.spec.contexts.clone()).unwrap_or_default();
    command == "config vdom" || command == "config global" || command.strip_prefix("edit ").is_some_and(|c| contexts.iter().any(|x| x == c))
}

/// Every command that enters or changes configuration the simulator was
/// asked, per device, sorted, leaving out a context being entered.
fn configuring(net: &Network, sim: &Simulator) -> Vec<String> {
    let mut out: Vec<String> = sim
        .asked()
        .iter()
        .filter(|a| a.command.starts_with("conf") || a.command.starts_with("edit ") || (a.command.starts_with("set ") && !a.command.starts_with("set system setting target-vsys ")))
        .filter(|a| !entering(net, &a.device, &a.command))
        .map(|a| format!("{}: {}", a.device, a.command))
        .collect();
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_network_collects_the_same_rows_with_paging_on() {
    let Some(location) = dev_sidecar() else {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    };
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut pages = 0;
    let mut report = Vec::new();
    for path in networks() {
        let net = Network::load(&path).unwrap();
        let paging_net = net.paging_on();
        let (plain, plain_sim) = collect_all(&location, &catalogs, &net).await;
        let (paging, sim) = collect_all(&location, &catalogs, &paging_net).await;
        for (name, run) in &plain {
            let paged = &paging[name];
            assert_eq!(run.failure, None, "{}/{name} failed without paging: {:?}", net.spec.name, run.log);
            assert_eq!(shape(paged), shape(run), "{}/{name}: paging changed the collection: {:?}", net.spec.name, paged.log);
        }
        // Paging makes a reading session type nothing more, and no session
        // types a configuration line.
        assert_eq!(configuring(&paging_net, &sim), configuring(&net, &plain_sim), "{}: paging changed what was typed", net.spec.name);
        for s in [&plain_sim, &sim] {
            let lines: Vec<(String, Vec<String>)> = s
                .configured()
                .into_iter()
                .map(|(d, lines)| {
                    let kept = lines.into_iter().filter(|l| !entering(&net, &d, l) && l != "end" && l != "next").collect();
                    (d, kept)
                })
                .filter(|(_, l): &(String, Vec<String>)| !l.is_empty())
                .collect();
            assert!(lines.is_empty(), "{}: a reading session typed configuration: {lines:?}", net.spec.name);
        }
        let stopped = sim.paged();
        pages += stopped.len();
        report.push(format!("{:18} {} devices, {} replies stopped at the pager", net.spec.name, plain.len(), stopped.len()));
    }
    eprintln!("{}", report.join("\n"));
    assert!(pages > 0, "no reply stopped at a pager: the paging collections paged nothing");
}
