//! Every simulated network, every device paging as its platform does by
//! default (`Network::paging_on`), collected through the Rust session
//! engine and through the real Python sidecar: the same recognition, the
//! same steps in the same contexts, the same outcomes and the same rows.
//! Between them these networks carry six of the eight simulated platforms
//! (no network has an EOS or an FTD device), their pagers, their banners
//! and the firewalls' contexts; the per-platform test below covers the two.
//!
//! The Rust half always runs. The comparison needs the development sidecar
//! (`sidecar/.venv`, or `CORELENS_SIDECAR_PYTHON`); without one it says so
//! and checks the Rust engine alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::rust_session::RustStart;
use corelens_collect::session::{CollectorSession, StartSession};
use corelens_collect::sidecar::{Auth, Sidecar, SidecarLocation};
use corelens_sim::{Network, Platform, Simulator};
use serde_json::Value;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates() -> PathBuf {
    repo().join("resources/templates/ntc")
}

fn dev_sidecar() -> Option<SidecarLocation> {
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR").map(PathBuf::from).unwrap_or_else(|_| repo().join("sidecar"));
        return Some(SidecarLocation { python: PathBuf::from(python), cwd, templates_dir: templates() });
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    venv.exists().then(|| SidecarLocation { python: venv, cwd: repo().join("sidecar"), templates_dir: templates() })
}

fn networks() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&root).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.join("network.yaml").is_file()).collect();
    out.sort();
    out
}

/// One step: its command, context, outcome, error and rows.
type Step = (String, String, String, Option<String>, Vec<Value>);

/// What two engines must agree on for one device: whether and how it
/// failed, what it was recognised as and by, and per step its command,
/// context, outcome, error and rows.
fn shape(run: &DeviceRun) -> (Option<String>, Option<String>, Option<String>, Vec<Step>) {
    let steps = run
        .results
        .iter()
        .map(|r| {
            let context = r.step.context.as_ref().map(|(k, n)| format!("{k} {n}")).unwrap_or_default();
            (r.step.cmd.clone(), context, r.outcome.status.clone(), r.outcome.error.clone(), r.outcome.rows.clone())
        })
        .collect();
    (run.failure.clone(), run.os.clone(), run.identified_by.clone(), steps)
}

async fn collect_all<S: CollectorSession>(mut engine: S, catalogs: &[Catalog], net: &Network) -> (BTreeMap<String, DeviceRun>, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let mut runs = BTreeMap::new();
    for d in &net.devices {
        let target = Target { host: d.spec.address.clone(), port: sim.port(), os_hint: None, role_override: None, known_host_key: None, transport: Default::default(), via: Vec::new() };
        let auth = Auth { username: d.login.username.clone(), password: d.login.password.clone(), enable: d.login.enable.clone(), private_key: None };
        runs.insert(d.spec.name.clone(), collect_device(&mut engine, catalogs, &target, &auth, &RunOptions::default(), &Quiet).await);
    }
    engine.quit().await;
    (runs, sim)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_network_with_paging_on_gives_the_sidecar_s_rows_through_the_rust_session() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let sidecar = dev_sidecar();
    if sidecar.is_none() {
        eprintln!("no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON): the Rust engine is checked alone");
    }
    let rust = RustStart::new(templates());
    let mut platforms = BTreeSet::new();
    let mut pages = 0;
    let mut contexts = 0;
    let mut report = Vec::new();
    for path in networks() {
        let net = Network::load(&path).unwrap().paging_on();
        let (by_rust, rust_sim) = collect_all(rust.start().await.unwrap(), &catalogs, &net).await;
        for (name, run) in &by_rust {
            assert_eq!(run.failure, None, "{}/{name} failed through the Rust session: {:?}", net.spec.name, run.log);
            assert!(run.results.iter().any(|r| r.outcome.status == "ok" && !r.outcome.rows.is_empty()), "{}/{name}: no rows through the Rust session: {:?}", net.spec.name, run.log);
            contexts += run.results.iter().filter(|r| r.step.context.is_some()).count();
        }
        platforms.extend(net.devices.iter().map(|d| format!("{:?}", d.spec.platform)));
        pages += rust_sim.paged().len();
        if let Some(location) = &sidecar {
            let (by_sidecar, _) = collect_all(Sidecar::spawn(location).await.expect("the sidecar starts"), &catalogs, &net).await;
            for (name, run) in &by_rust {
                let expected = shape(&by_sidecar[name]);
                let got = shape(run);
                assert_eq!(got.0, expected.0, "{}/{name}: failure", net.spec.name);
                assert_eq!((&got.1, &got.2), (&expected.1, &expected.2), "{}/{name}: recognised differently", net.spec.name);
                assert_eq!(got.3.len(), expected.3.len(), "{}/{name}: other steps\nrust:    {:?}\nsidecar: {:?}", net.spec.name, got.3.iter().map(|s| &s.0).collect::<Vec<_>>(), expected.3.iter().map(|s| &s.0).collect::<Vec<_>>());
                for (r, s) in got.3.iter().zip(&expected.3) {
                    assert_eq!(r, s, "{}/{name}: `{}` differs between the engines", net.spec.name, s.0);
                }
                // The text each step read, the same too.
                for (r, s) in run.results.iter().zip(&by_sidecar[name].results) {
                    assert_eq!(r.outcome.raw, s.outcome.raw, "{}/{name}: `{}`'s text differs between the engines", net.spec.name, s.step.cmd);
                }
            }
        }
        report.push(format!("{:18} {} devices, {} replies stopped at the pager", net.spec.name, by_rust.len(), rust_sim.paged().len()));
    }
    eprintln!("{}", report.join("\n"));
    let all = [Platform::CiscoIos, Platform::CiscoNxos, Platform::CiscoAsa, Platform::CiscoFtd, Platform::Fortios, Platform::Panos, Platform::AristaEos, Platform::Junos];
    let missing: Vec<String> = all.iter().map(|p| format!("{p:?}")).filter(|p| !platforms.contains(p)).collect();
    eprintln!("platforms collected: {platforms:?}; not in any network: {missing:?}");
    assert!(pages > 0, "no reply stopped at a pager: the paging collections paged nothing");
    assert!(contexts > 0, "no step ran inside a context");
}

/// One device of each of the eight simulated platforms, in a network of
/// its own. EOS and FTD have no network: an IOS device stands in for EOS
/// and an ASA for FTD, with that platform's prompt, pager and refusals.
/// The EOS stand-in answers `show version` as EOS does (ntc-templates'
/// own sample), so it is recognised as EOS and its session is opened and
/// run with the EOS catalog rather than the IOS one.
fn one_per_platform() -> BTreeMap<String, Network> {
    let mut chosen: BTreeMap<String, Network> = BTreeMap::new();
    for path in networks() {
        let net = Network::load(&path).unwrap();
        for d in &net.devices {
            let mut platforms = vec![d.spec.platform];
            match d.spec.platform {
                Platform::CiscoIos => platforms.push(Platform::AristaEos),
                Platform::CiscoAsa => platforms.push(Platform::CiscoFtd),
                _ => {}
            }
            for platform in platforms {
                let key = format!("{platform:?}");
                if chosen.contains_key(&key) {
                    continue;
                }
                let mut one = net.clone();
                one.devices.retain(|x| x.spec.name == d.spec.name);
                one.devices[0].spec.platform = platform;
                if platform == Platform::AristaEos {
                    let eos = repo().join("resources/templates/tests/arista_eos/show_version/arista_eos_show_version.raw");
                    one.devices[0].replies.insert(corelens_sim::network::slug("show version"), std::fs::read_to_string(eos).unwrap());
                }
                chosen.insert(key, one);
            }
        }
    }
    chosen
}

/// The reply to `probe` read by the pass that recognises a device (a
/// generic session, which answers every pager), through `engine`.
async fn recognise<S: CollectorSession>(mut engine: S, net: &Network, probe: &str) -> (String, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let d = &net.devices[0];
    let auth = Auth { username: d.login.username.clone(), password: d.login.password.clone(), enable: d.login.enable.clone(), private_key: None };
    let opened = engine.open("fp", &d.spec.address, sim.port(), "generic", &auth, &serde_json::json!({}), 5000, 5000, None, "ssh", &[]).await.unwrap();
    assert_eq!(opened.status, "ok", "{}: {:?}", d.spec.name, opened.error);
    let reply = corelens_collect::session::guarded_run(&mut engine, "fp", probe, "none", &[], 15000).await.unwrap();
    assert_eq!(reply.status, "ok", "{}: {probe}: {:?}", d.spec.name, reply.error);
    let _ = engine.close("fp").await;
    engine.quit().await;
    (reply.raw, sim)
}

/// Each of the eight platforms with its pager on: recognised as its own
/// catalog's OS and collected whole through both engines with the same
/// outcome, rows and text, and its fingerprint probe read past a pager
/// that pages every four lines and refuses every paging command, giving
/// the text read with no pager at all. Six give rows. The EOS stand-in
/// runs the EOS catalog's steps alike in both engines but has no EOS
/// replies to give rows from, and FTD, whose prompt no catalog knows yet,
/// fails to open in both engines alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_of_the_eight_platforms_reads_alike_through_both_engines_with_its_pager_on() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let sidecar = dev_sidecar();
    let rust = RustStart::new(templates());
    let chosen = one_per_platform();
    let want = ["AristaEos", "CiscoAsa", "CiscoFtd", "CiscoIos", "CiscoNxos", "Fortios", "Junos", "Panos"];
    assert_eq!(chosen.keys().map(String::as_str).collect::<Vec<_>>(), want, "a device per platform");
    for (platform, net) in &chosen {
        let name = net.devices[0].spec.name.clone();
        let paging = net.paging_on();
        let (by_rust, rust_sim) = collect_all(rust.start().await.unwrap(), &catalogs, &paging).await;
        let run = &by_rust[&name];
        let catalog = match platform.as_str() {
            "AristaEos" => "arista_eos",
            "CiscoAsa" | "CiscoFtd" => "cisco_asa",
            "CiscoIos" => "cisco_ios",
            "CiscoNxos" => "cisco_nxos",
            "Fortios" => "fortios",
            "Junos" => "juniper_junos",
            "Panos" => "panos",
            other => panic!("{other}: no catalog named for it"),
        };
        assert_eq!(run.os.as_deref(), Some(catalog), "{platform} {name}: recognised as another OS through the Rust session: {:?}", run.log);
        if platform == "CiscoFtd" {
            // FTD's own CLI greets with a bare `>`, and the ASA catalog that
            // recognises an FTD has no privilege level whose prompt is that:
            // neither engine can open it, and each says the prompt never came.
            assert_eq!(run.failure.as_deref(), Some("timeout"), "{platform} {name}: {:?}", run.log);
            assert!(run.results.is_empty(), "{platform} {name}: steps ran on a session that never opened");
        } else {
            assert_eq!(run.failure, None, "{platform} {name}: failed through the Rust session: {:?}", run.log);
            assert!(!run.results.is_empty(), "{platform} {name}: no step ran through the Rust session: {:?}", run.log);
            // The EOS stand-in has EOS's `show version` and an IOS device's
            // other replies, none of them EOS's `| json`: its steps are
            // compared between the engines, but no rows are expected of it.
            if platform != "AristaEos" {
                assert!(run.results.iter().any(|r| r.outcome.status == "ok" && !r.outcome.rows.is_empty()), "{platform} {name}: no rows through the Rust session: {:?}", run.log);
            }
        }
        if let Some(location) = &sidecar {
            let (by_sidecar, sidecar_sim) = collect_all(Sidecar::spawn(location).await.expect("the sidecar starts"), &catalogs, &paging).await;
            let other = &by_sidecar[&name];
            let asked = |s: &Simulator| s.asked().into_iter().map(|a| a.command).collect::<Vec<_>>();
            let (got, expected) = (shape(run), shape(other));
            assert_eq!(got, expected, "{platform} {name}: the engines differ\nrust: {:?} {:?}\nsidecar: {:?} {:?}", run.log, asked(&rust_sim), other.log, asked(&sidecar_sim));
            for (r, s) in run.results.iter().zip(&other.results) {
                assert_eq!(r.outcome.raw, s.outcome.raw, "{platform} {name}: `{}`'s text differs between the engines", s.step.cmd);
            }
        }

        let probe = match net.devices[0].spec.platform {
            Platform::Fortios => "get system status",
            Platform::Panos => "show system info",
            _ => "show version",
        };
        let (plain, _) = recognise(rust.start().await.unwrap(), net, probe).await;
        let mut locked = net.clone();
        locked.devices[0].spec.page_lines = Some(4);
        locked.devices[0].spec.refuse.extend(["terminal length 0", "terminal pager 0", "set cli screen-length 0", "set cli pager off"].map(String::from));
        let (paged, sim) = recognise(rust.start().await.unwrap(), &locked, probe).await;
        if plain.lines().count() > 4 {
            assert!(!sim.paged().is_empty(), "{platform} {name}: `{probe}` never stopped at the pager");
        }
        assert_eq!(paged, plain, "{platform} {name}: the pager or its wipe was left in `{probe}`");
        if let Some(location) = &sidecar {
            let (by_sidecar, _) = recognise(Sidecar::spawn(location).await.expect("the sidecar starts"), &locked, probe).await;
            assert_eq!(paged, by_sidecar, "{platform} {name}: `{probe}` read past the pager differently");
        }
        eprintln!("{platform:10} {name:10} {} steps alike; `{probe}` read past its pager", run.results.len());
    }
}
