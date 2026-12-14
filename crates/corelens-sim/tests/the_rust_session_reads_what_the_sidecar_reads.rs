//! Every simulated network, every device paging as its platform does by
//! default (`Network::paging_on`), collected through the Rust session
//! engine and through the real Python sidecar: the same recognition, the
//! same steps in the same contexts, the same outcomes and the same rows.
//! Between them these networks carry every simulated platform (the EOS
//! switch and the FTD are in `site-ftd-eos`; those built from vendor
//! documentation for the Rust session engine in `office-mixed`), their
//! pagers, their banners and the firewalls' contexts.
//!
//! The Rust half always runs. The comparison needs the development sidecar
//! (`sidecar/.venv`, or `CORELENS_SIDECAR_PYTHON`); without one it says so
//! and checks the Rust engine alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::rust_session::{prompt_pattern, text, Patterns, RustStart};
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
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo().join("sidecar"));
        return Some(SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates(),
        });
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    venv.exists().then(|| SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates(),
    })
}

/// FortiOS's `config vdom`, `edit <a VDOM it listed>` and `config global`:
/// the session entering a context, the only configuration words a reading
/// session types.
fn entering(net: &Network, device: &str, command: &str) -> bool {
    let contexts = net
        .device(device)
        .map(|d| d.spec.contexts.clone())
        .unwrap_or_default();
    command == "config vdom"
        || command == "config global"
        || command
            .strip_prefix("edit ")
            .is_some_and(|c| contexts.iter().any(|x| x == c))
}

/// Every command that enters or changes configuration the simulator was
/// asked, per device, sorted, leaving out a context being entered.
fn configuring(net: &Network, sim: &Simulator) -> Vec<String> {
    let mut out: Vec<String> = sim
        .asked()
        .iter()
        .filter(|a| {
            a.command.starts_with("conf")
                || a.command.starts_with("edit ")
                || (a.command.starts_with("set ")
                    && !a.command.starts_with("set system setting target-vsys "))
        })
        .filter(|a| !entering(net, &a.device, &a.command))
        .map(|a| format!("{}: {}", a.device, a.command))
        .collect();
    out.sort();
    out
}

fn networks() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("network.yaml").is_file())
        .collect();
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
            let context = r
                .step
                .context
                .as_ref()
                .map(|(k, n)| format!("{k} {n}"))
                .unwrap_or_default();
            (
                r.step.cmd.clone(),
                context,
                r.outcome.status.clone(),
                r.outcome.error.clone(),
                r.outcome.rows.clone(),
            )
        })
        .collect();
    (
        run.failure.clone(),
        run.os.clone(),
        run.identified_by.clone(),
        steps,
    )
}

/// The text the Rust engine read for `run`, as the sidecar reads it.
/// scrapli takes every line the session's prompt pattern matches out of a
/// reply; the Rust engine, knowing the prompt it saw, takes out only the
/// prompt at the end, so lines of the reply's own shaped like a prompt
/// (Onyx's `##` lines in its configuration) stay in. Those lines taken
/// out too, the two engines' texts are the same.
fn as_the_sidecar_reads(catalogs: &[Catalog], run: &DeviceRun, raw: &str) -> String {
    let Some(os) = run.os.as_deref() else {
        return raw.to_string();
    };
    let Some(catalog) = catalogs
        .iter()
        .find(|c| c.os == os || c.session.variants.iter().any(|v| v.os == os))
    else {
        return raw.to_string();
    };
    let (_, spec) = catalog.session_spec_as(os);
    let prompt = Patterns::default()
        .get("mi", &prompt_pattern(&spec))
        .expect("the catalog's prompt compiles");
    text::processed(raw.as_bytes(), Some(&prompt))
}

/// The Rust engine's text for a step is the sidecar's, or holds more only
/// in lines shaped like the session's prompt, which the sidecar drops.
/// Whether it held more.
fn same_text(catalogs: &[Catalog], run: &DeviceRun, rust: &str, sidecar: &str, what: &str) -> bool {
    if rust == sidecar {
        return false;
    }
    assert_eq!(
        as_the_sidecar_reads(catalogs, run, rust),
        sidecar,
        "{what}'s text differs between the engines beyond the prompt-shaped lines the sidecar drops"
    );
    true
}

/// Whether the catalog a run recognised has no commands and no probes
/// yet, so that its session can give no rows.
fn commandless(catalogs: &[Catalog], run: &DeviceRun) -> bool {
    catalogs
        .iter()
        .find(|c| Some(&c.os) == run.os.as_ref())
        .is_some_and(|c| c.commands.is_empty() && c.live_path.is_empty() && c.caps_probe.is_empty())
}

async fn collect_all<S: CollectorSession>(
    mut engine: S,
    catalogs: &[Catalog],
    net: &Network,
) -> (BTreeMap<String, DeviceRun>, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let mut runs = BTreeMap::new();
    for d in &net.devices {
        let target = Target {
            host: d.spec.address.clone(),
            port: sim.port(),
            os_hint: d.spec.os_hint.clone(),
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        };
        let auth = Auth {
            username: d.login.username.clone(),
            password: d.login.password.clone(),
            enable: d.login.enable.clone(),
            private_key: None,
        };
        runs.insert(
            d.spec.name.clone(),
            collect_device(
                &mut engine,
                catalogs,
                &target,
                &auth,
                &RunOptions::default(),
                &Quiet,
            )
            .await,
        );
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
        // A pager is answered, never turned off by configuration: a
        // FortiGate's only way to stop paging is `config system console`.
        let configured = configuring(&net, &rust_sim);
        assert!(
            configured.is_empty(),
            "{}: the Rust session typed configuration: {configured:?}",
            net.spec.name
        );
        for (name, run) in &by_rust {
            assert_eq!(
                run.failure, None,
                "{}/{name} failed through the Rust session: {:?}",
                net.spec.name, run.log
            );
            // A catalog with no commands yet (Dell OS10's) is recognised and
            // its session opened and closed; it has no step to give rows.
            if commandless(&catalogs, run) {
                assert!(
                    run.results.is_empty(),
                    "{}/{name}: steps with no catalog command: {:?}",
                    net.spec.name,
                    run.log
                );
            } else {
                assert!(
                    run.results
                        .iter()
                        .any(|r| r.outcome.status == "ok" && !r.outcome.rows.is_empty()),
                    "{}/{name}: no rows through the Rust session: {:?}",
                    net.spec.name,
                    run.log
                );
            }
            contexts += run
                .results
                .iter()
                .filter(|r| r.step.context.is_some())
                .count();
        }
        platforms.extend(net.devices.iter().map(|d| format!("{:?}", d.spec.platform)));
        pages += rust_sim.paged().len();
        if let Some(location) = &sidecar {
            let (by_sidecar, _) = collect_all(
                Sidecar::spawn(location).await.expect("the sidecar starts"),
                &catalogs,
                &net,
            )
            .await;
            for (name, run) in &by_rust {
                let expected = shape(&by_sidecar[name]);
                let got = shape(run);
                assert_eq!(got.0, expected.0, "{}/{name}: failure", net.spec.name);
                assert_eq!(
                    (&got.1, &got.2),
                    (&expected.1, &expected.2),
                    "{}/{name}: recognised differently",
                    net.spec.name
                );
                assert_eq!(
                    got.3.len(),
                    expected.3.len(),
                    "{}/{name}: other steps\nrust:    {:?}\nsidecar: {:?}",
                    net.spec.name,
                    got.3.iter().map(|s| &s.0).collect::<Vec<_>>(),
                    expected.3.iter().map(|s| &s.0).collect::<Vec<_>>()
                );
                for (r, s) in got.3.iter().zip(&expected.3) {
                    assert_eq!(
                        r, s,
                        "{}/{name}: `{}` differs between the engines",
                        net.spec.name, s.0
                    );
                }
                // The text each step read, the same too, but for the
                // lines shaped like a prompt that the sidecar drops.
                for (r, s) in run.results.iter().zip(&by_sidecar[name].results) {
                    same_text(
                        &catalogs,
                        run,
                        &r.outcome.raw,
                        &s.outcome.raw,
                        &format!("{}/{name}: `{}`", net.spec.name, s.step.cmd),
                    );
                }
            }
        }
        report.push(format!(
            "{:18} {} devices, {} replies stopped at the pager",
            net.spec.name,
            by_rust.len(),
            rust_sim.paged().len()
        ));
    }
    eprintln!("{}", report.join("\n"));
    let all = [
        Platform::CiscoIos,
        Platform::CiscoNxos,
        Platform::CiscoAsa,
        Platform::CiscoFtd,
        Platform::Fortios,
        Platform::Panos,
        Platform::AristaEos,
        Platform::Junos,
        Platform::Aoscx,
        Platform::Aoss,
        Platform::CiscoIosxr,
        Platform::CiscoS300,
        Platform::CiscoViptela,
        Platform::CiscoWlcAireos,
        Platform::Onyx,
        Platform::DellOs10,
        Platform::Esxi,
        Platform::Linux,
        Platform::Windows,
    ];
    let missing: Vec<String> = all
        .iter()
        .map(|p| format!("{p:?}"))
        .filter(|p| !platforms.contains(p))
        .collect();
    eprintln!("platforms collected: {platforms:?}");
    assert!(missing.is_empty(), "platforms in no network: {missing:?}");
    assert!(
        pages > 0,
        "no reply stopped at a pager: the paging collections paged nothing"
    );
    assert!(contexts > 0, "no step ran inside a context");
}

/// One device of each simulated platform, each the first
/// of its platform in the networks, in a network of its own.
fn one_per_platform() -> BTreeMap<String, Network> {
    let mut chosen: BTreeMap<String, Network> = BTreeMap::new();
    for path in networks() {
        let net = Network::load(&path).unwrap();
        for d in &net.devices {
            let key = format!("{:?}", d.spec.platform);
            if chosen.contains_key(&key) {
                continue;
            }
            let mut one = net.clone();
            one.devices.retain(|x| x.spec.name == d.spec.name);
            chosen.insert(key, one);
        }
    }
    chosen
}

/// The reply to `probe` read by the pass that recognises a device (a
/// generic session, which answers every pager), through `engine`.
async fn recognise<S: CollectorSession>(
    mut engine: S,
    net: &Network,
    probe: &str,
) -> (String, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let d = &net.devices[0];
    let auth = Auth {
        username: d.login.username.clone(),
        password: d.login.password.clone(),
        enable: d.login.enable.clone(),
        private_key: None,
    };
    let opened = engine
        .open(
            "fp",
            &d.spec.address,
            sim.port(),
            "generic",
            &auth,
            &serde_json::json!({}),
            5000,
            5000,
            None,
            "ssh",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(opened.status, "ok", "{}: {:?}", d.spec.name, opened.error);
    let reply =
        corelens_collect::session::guarded_run(&mut engine, "fp", probe, "none", &[], 15000)
            .await
            .unwrap();
    assert_eq!(
        reply.status, "ok",
        "{}: {probe}: {:?}",
        d.spec.name, reply.error
    );
    let _ = engine.close("fp").await;
    engine.quit().await;
    (reply.raw, sim)
}

/// Each simulated platform with its pager on: recognised as its own
/// catalog's OS and collected whole through both engines with the same
/// outcome, rows and text, and its fingerprint probe read past a pager
/// that pages every four lines and refuses every paging command, giving
/// the text read with no pager at all. The FTD is recognised by the ASA
/// catalog and opened with its FTD session (its bare `>` prompt); the EOS
/// switch's commands are sent with `| json` and read as EOS's JSON.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_simulated_platform_reads_alike_through_both_engines_with_its_pager_on() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let sidecar = dev_sidecar();
    let rust = RustStart::new(templates());
    let mut chosen = one_per_platform();
    let want = [
        "Aoscx",
        "Aoss",
        "AristaEos",
        "ArubaOs",
        "CiscoAsa",
        "CiscoFtd",
        "CiscoIos",
        "CiscoIosxr",
        "CiscoNxos",
        "CiscoS300",
        "CiscoViptela",
        "CiscoWlcAireos",
        "DellOs10",
        "Esxi",
        "ExtremeExos",
        "Fortios",
        "Fortiswitch",
        "HpeComware",
        "HuaweiVrp",
        "Junos",
        "Linux",
        "Onyx",
        "Panos",
        "RuckusIcx",
        "Windows",
    ];
    // The platforms of the Linux-like and RouterOS shells are read alike
    // in tests of their own (`the_documented_platforms_read_alike.rs`).
    chosen.retain(|k, _| want.contains(&k.as_str()));
    assert_eq!(
        chosen.keys().map(String::as_str).collect::<Vec<_>>(),
        want,
        "a device per platform"
    );
    for (platform, net) in &chosen {
        let name = net.devices[0].spec.name.clone();
        let paging = net.paging_on();
        let (by_rust, rust_sim) =
            collect_all(rust.start().await.unwrap(), &catalogs, &paging).await;
        let run = &by_rust[&name];
        let catalog = match platform.as_str() {
            "AristaEos" => "arista_eos",
            "CiscoAsa" | "CiscoFtd" => "cisco_asa",
            "CiscoIos" => "cisco_ios",
            "CiscoNxos" => "cisco_nxos",
            "Fortios" => "fortios",
            "Junos" => "juniper_junos",
            "Panos" => "panos",
            "Aoscx" => "aoscx",
            "Aoss" => "aoss",
            "CiscoIosxr" => "cisco_iosxr",
            "CiscoS300" => "cisco_s300",
            "CiscoViptela" => "cisco_viptela",
            "CiscoWlcAireos" => "cisco_wlc_aireos",
            "HpeComware" => "hpe_comware",
            "Fortiswitch" => "fortiswitch",
            "ArubaOs" => "aruba_os",
            "ExtremeExos" => "extreme_exos",
            "RuckusIcx" => "ruckus_icx",
            "HuaweiVrp" => "huawei_vrp",
            "Onyx" => "onyx",
            "DellOs10" => "dell_os10",
            "Esxi" => "esxi",
            "Linux" => "hosts",
            "Windows" => "windows",
            other => panic!("{other}: no catalog named for it"),
        };
        assert_eq!(
            run.os.as_deref(),
            Some(catalog),
            "{platform} {name}: recognised as another OS through the Rust session: {:?}",
            run.log
        );
        assert_eq!(
            run.failure, None,
            "{platform} {name}: failed through the Rust session: {:?}",
            run.log
        );
        if commandless(&catalogs, run) {
            assert!(
                run.results.is_empty(),
                "{platform} {name}: steps with no catalog command: {:?}",
                run.log
            );
        } else {
            assert!(
                !run.results.is_empty(),
                "{platform} {name}: no step ran through the Rust session: {:?}",
                run.log
            );
            assert!(
                run.results
                    .iter()
                    .any(|r| r.outcome.status == "ok" && !r.outcome.rows.is_empty()),
                "{platform} {name}: no rows through the Rust session: {:?}",
                run.log
            );
        }
        match platform.as_str() {
            "CiscoFtd" => {
                assert_eq!(
                    run.prompt, ">",
                    "{platform} {name}: opened at another prompt"
                );
                assert!(
                    run.log.iter().any(|l| l.contains("opened as cisco_ftd")),
                    "{platform} {name}: not opened as an FTD: {:?}",
                    run.log
                );
            }
            "AristaEos" => {
                let json: Vec<&str> = run
                    .results
                    .iter()
                    .filter(|r| {
                        r.step.parser == "json"
                            && r.outcome.status == "ok"
                            && !r.outcome.rows.is_empty()
                    })
                    .map(|r| r.step.cmd.as_str())
                    .collect();
                assert!(
                    json.len() >= 10 && json.iter().all(|c| c.ends_with(" | json")),
                    "{platform} {name}: EOS's JSON was not read: {json:?}"
                );
            }
            _ => {}
        }
        if let Some(location) = &sidecar {
            let (by_sidecar, sidecar_sim) = collect_all(
                Sidecar::spawn(location).await.expect("the sidecar starts"),
                &catalogs,
                &paging,
            )
            .await;
            let other = &by_sidecar[&name];
            let asked =
                |s: &Simulator| s.asked().into_iter().map(|a| a.command).collect::<Vec<_>>();
            let (got, expected) = (shape(run), shape(other));
            assert_eq!(
                got,
                expected,
                "{platform} {name}: the engines differ\nrust: {:?} {:?}\nsidecar: {:?} {:?}",
                run.log,
                asked(&rust_sim),
                other.log,
                asked(&sidecar_sim)
            );
            for (r, s) in run.results.iter().zip(&other.results) {
                let held_more = same_text(
                    &catalogs,
                    run,
                    &r.outcome.raw,
                    &s.outcome.raw,
                    &format!("{platform} {name}: `{}`", s.step.cmd),
                );
                // Onyx's configuration frames each section in `##` lines,
                // which its prompt's pattern matches: the Rust engine keeps
                // them, the sidecar does not.
                if platform == "Onyx" && s.step.cmd == "show running-config" {
                    assert!(
                        held_more && r.outcome.raw.lines().any(|l| l == "##"),
                        "{platform} {name}: the configuration lost its own lines"
                    );
                }
            }
        }

        if net.devices[0].spec.os_hint.is_some() {
            // Its shell asks for the user again before any prompt: the
            // recognising pass never reaches one, and a collection is told
            // its OS.
            eprintln!(
                "{platform:10} {name:10} {} steps alike; collected with its OS named",
                run.results.len()
            );
            continue;
        }
        let probe = match net.devices[0].spec.platform {
            Platform::Fortios => "get system status",
            Platform::Panos => "show system info",
            Platform::Aoss => "show system",
            // Its `show version` is three lines, shorter than a page.
            Platform::CiscoS300 => "show system",
            Platform::CiscoViptela => "show system status",
            Platform::HpeComware => "display version",
            Platform::Fortiswitch => "get system status",
            Platform::HuaweiVrp => "display version",
            Platform::Esxi => "esxcli --formatter=json system version get",
            Platform::Linux => "ip -j link",
            Platform::Windows => "Get-NetAdapter | ConvertTo-Json",
            _ => "show version",
        };
        let (plain, _) = recognise(rust.start().await.unwrap(), net, probe).await;
        let mut locked = net.clone();
        locked.devices[0].spec.page_lines = Some(4);
        locked.devices[0].spec.refuse.extend(
            [
                "terminal length 0",
                "terminal pager 0",
                "set cli screen-length 0",
                "set cli pager off",
                "no page",
                "terminal datadump",
                "paginate false",
            ]
            .map(String::from),
        );
        let (paged, sim) = recognise(rust.start().await.unwrap(), &locked, probe).await;
        if plain.lines().count() > 4 && net.devices[0].spec.platform.has_pager() {
            assert!(
                !sim.paged().is_empty(),
                "{platform} {name}: `{probe}` never stopped at the pager"
            );
        }
        assert_eq!(
            paged, plain,
            "{platform} {name}: the pager or its wipe was left in `{probe}`"
        );
        if let Some(location) = &sidecar {
            let (by_sidecar, _) = recognise(
                Sidecar::spawn(location).await.expect("the sidecar starts"),
                &locked,
                probe,
            )
            .await;
            assert_eq!(
                paged, by_sidecar,
                "{platform} {name}: `{probe}` read past the pager differently"
            );
        }
        eprintln!(
            "{platform:10} {name:10} {} steps alike; `{probe}` read past its pager",
            run.results.len()
        );
    }
}

fn firewall_contexts() -> Network {
    Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/firewall-contexts"))
        .unwrap()
        .paging_on()
}

fn auth_of(d: &corelens_sim::network::Device) -> Auth {
    Auth {
        username: d.login.username.clone(),
        password: d.login.password.clone(),
        enable: d.login.enable.clone(),
        private_key: None,
    }
}

/// One switch or command, as an engine answered it: what was asked, the
/// status, the context the switch reports, and the command's text and rows.
type Answered = (String, String, Option<Value>, String, Vec<Value>);

/// Each context the device lists entered in turn through `engine`, the
/// command that differs between its contexts run inside it; then a name the
/// device does not have, the global scope where there is one, and the
/// system level, the command run there too.
async fn switch_through<S: CollectorSession>(
    mut engine: S,
    catalog: &Catalog,
    net: &Network,
    command: &str,
) -> (Vec<String>, Vec<Answered>) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let d = &net.devices[0];
    let (os, spec) = catalog.session_spec_for("");
    let opened = engine
        .open(
            "ctx",
            &d.spec.address,
            sim.port(),
            &os,
            &auth_of(d),
            &spec,
            5000,
            5000,
            None,
            "ssh",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(opened.status, "ok", "{}: {:?}", d.spec.name, opened.error);
    let contexts: Vec<String> = opened
        .extra
        .get("contexts")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let kind = opened
        .extra
        .get("context_kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let parser = catalog
        .commands
        .iter()
        .find(|c| c.cmd == command)
        .map(|c| c.ssh_parser().to_string())
        .unwrap_or_else(|| "none".into());
    let mut answered = Vec::new();
    let mut names: Vec<Option<String>> = contexts.iter().cloned().map(Some).collect();
    names.push(Some("NO-SUCH-CONTEXT".into()));
    if catalog
        .session
        .contexts
        .as_ref()
        .is_some_and(|c| !c.enter_global.is_empty())
    {
        names.push(Some("global".into()));
    }
    names.push(None);
    for name in names {
        let label = name.clone().unwrap_or_else(|| "system".into());
        let switched = engine.switch("ctx", &kind, name.as_deref()).await.unwrap();
        answered.push((
            format!("switch {label}"),
            switched.status.clone(),
            switched.extra.get("context").cloned(),
            String::new(),
            Vec::new(),
        ));
        if switched.status != "ok" {
            continue;
        }
        let r = corelens_collect::session::guarded_run(
            &mut engine,
            "ctx",
            command,
            &parser,
            &[],
            15000,
        )
        .await
        .unwrap();
        answered.push((
            format!("{command} in {label}"),
            r.status,
            None,
            r.raw,
            r.rows,
        ));
    }
    let _ = engine.close("ctx").await;
    engine.quit().await;
    (contexts, answered)
}

/// Context switching on the simulated FortiGate (VDOMs), ASA (security
/// contexts) and Palo Alto (virtual systems), with their pagers on: the
/// contexts each lists, every step a collection runs inside each of them
/// (the FortiGate's catalog has commands per VDOM), and each switch made by
/// hand (into every context, into one the device
/// does not have, into the FortiGate's global scope, back to the system
/// level) with the command whose answer differs between contexts, give the
/// sidecar's statuses, text and rows row for row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn context_switching_on_the_fortigate_the_asa_and_the_palo_alto_matches_the_sidecar_row_for_row(
) {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let sidecar = dev_sidecar();
    let rust = RustStart::new(templates());
    let net = firewall_contexts();
    let (by_rust, _) = collect_all(rust.start().await.unwrap(), &catalogs, &net).await;
    let by_sidecar = match &sidecar {
        Some(location) => Some(
            collect_all(
                Sidecar::spawn(location).await.expect("the sidecar starts"),
                &catalogs,
                &net,
            )
            .await
            .0,
        ),
        None => None,
    };
    for (name, run) in &by_rust {
        assert_eq!(run.failure, None, "{name}: {:?}", run.log);
        assert!(
            run.contexts.len() >= 2,
            "{name}: contexts {:?}",
            run.contexts
        );
        // A collection steps into the contexts where its catalog has commands
        // per context (FortiOS's per VDOM); the ASA's and the PAN-OS's are
        // switched into below.
        let catalog = catalogs
            .iter()
            .find(|c| Some(&c.os) == run.os.as_ref())
            .unwrap();
        let per_context = run.context_kind.as_ref().is_some_and(|k| {
            catalog
                .commands
                .iter()
                .any(|c| c.foreach.as_deref() == Some(k.as_str()))
        });
        for c in run.contexts.iter().filter(|_| per_context) {
            let inside: Vec<_> = run
                .results
                .iter()
                .filter(|r| r.step.context.as_ref().is_some_and(|(_, n)| n == c))
                .collect();
            assert!(
                inside
                    .iter()
                    .any(|r| r.outcome.status == "ok" && !r.outcome.rows.is_empty()),
                "{name}: no rows read inside {c}: {:?}",
                inside
                    .iter()
                    .map(|r| (
                        &r.step.cmd,
                        &r.outcome.status,
                        r.outcome.rows.len(),
                        &r.outcome.error
                    ))
                    .collect::<Vec<_>>()
            );
        }
        if let Some(by_sidecar) = &by_sidecar {
            let other = &by_sidecar[name];
            assert_eq!(
                (&run.contexts, &run.context_kind),
                (&other.contexts, &other.context_kind),
                "{name}: contexts listed differently"
            );
            for c in &run.contexts {
                let steps = |r: &DeviceRun| {
                    r.results
                        .iter()
                        .filter(|s| s.step.context.as_ref().is_some_and(|(_, n)| n == c))
                        .map(|s| {
                            (
                                s.step.cmd.clone(),
                                s.outcome.status.clone(),
                                s.outcome.rows.clone(),
                                s.outcome.raw.clone(),
                            )
                        })
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    steps(run),
                    steps(other),
                    "{name}: the steps inside {c} differ between the engines"
                );
            }
        }
    }

    for (device, os, command) in [
        ("FGT-VD", "fortios", "get router info routing-table all"),
        ("ASA-MC", "cisco_asa", "show route"),
        ("PA-MV", "panos", "show running security-policy"),
    ] {
        let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
        let mut one = net.clone();
        one.devices.retain(|d| d.spec.name == device);
        let (contexts, got) =
            switch_through(rust.start().await.unwrap(), catalog, &one, command).await;
        assert_eq!(
            contexts,
            one.devices[0]
                .spec
                .contexts
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>(),
            "{device}: listed"
        );
        let raws: BTreeSet<&str> = got
            .iter()
            .filter(|a| a.0.starts_with(command))
            .map(|a| a.3.as_str())
            .collect();
        assert!(
            raws.len() >= 2,
            "{device}: `{command}` read the same in every context"
        );
        assert!(
            got.iter()
                .any(|a| a.0 == "switch NO-SUCH-CONTEXT" && a.1 == "unsupported"),
            "{device}: {got:?}"
        );
        if let Some(location) = &sidecar {
            let (theirs, expected) = switch_through(
                Sidecar::spawn(location).await.expect("the sidecar starts"),
                catalog,
                &one,
                command,
            )
            .await;
            assert_eq!(contexts, theirs, "{device}: listed differently");
            assert_eq!(
                got.len(),
                expected.len(),
                "{device}: {:?}\n{:?}",
                got.iter().map(|a| (&a.0, &a.1)).collect::<Vec<_>>(),
                expected.iter().map(|a| (&a.0, &a.1)).collect::<Vec<_>>()
            );
            for (r, s) in got.iter().zip(&expected) {
                assert_eq!(r, s, "{device}: `{}` differs between the engines", s.0);
            }
        }
        eprintln!("{device:7} {} switches and commands alike", got.len());
    }
}

/// A FortiGate whose post-login banner must be accepted (`banner_accept`),
/// opened as FortiOS: both engines answer the question and collect it whole,
/// VDOMs included, with the same rows. Without the answer the FortiGate
/// would end the session at the first key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fortigate_banner_to_accept_is_answered_alike_by_both_engines() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut net = firewall_contexts();
    net.devices.retain(|d| d.spec.name == "FGT-VD");
    net.devices[0].spec.banner_accept = true;
    let d = net.devices[0].clone();
    let target = |port| Target {
        host: d.spec.address.clone(),
        port,
        os_hint: Some("fortios".into()),
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let rust = RustStart::new(templates());
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut engine = rust.start().await.unwrap();
    let run = collect_device(
        &mut engine,
        &catalogs,
        &target(sim.port()),
        &auth_of(&d),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    engine.quit().await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(
        run.results.iter().any(|r| r.step.context.is_some()
            && r.outcome.status == "ok"
            && !r.outcome.rows.is_empty()),
        "{:?}",
        run.log
    );
    if let Some(location) = dev_sidecar() {
        let sim = Simulator::start(&net, None, 0).await.unwrap();
        let mut engine = Sidecar::spawn(&location).await.expect("the sidecar starts");
        let other = collect_device(
            &mut engine,
            &catalogs,
            &target(sim.port()),
            &auth_of(&d),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        engine.quit().await;
        assert_eq!(other.failure, None, "through the sidecar: {:?}", other.log);
        let (got, expected) = (shape(&run).3, shape(&other).3);
        assert_eq!(
            got.len(),
            expected.len(),
            "the engines ran other steps past the banner"
        );
        for (r, s) in got.iter().zip(&expected) {
            assert_eq!(
                r, s,
                "`{}` differs between the engines past the banner",
                s.0
            );
        }
    }
}

/// A FortiSwitch whose post-login banner must be accepted, opened as
/// FortiSwitchOS: both engines answer the catalog's banner question and
/// collect it whole with the same rows, answering its pager as they go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fortiswitch_banner_to_accept_is_answered_alike_by_both_engines() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut net = Network::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/multivendor-campus"),
    )
    .unwrap()
    .paging_on();
    net.devices.retain(|d| d.spec.name == "FSW-1");
    net.devices[0].spec.banner_accept = true;
    let d = net.devices[0].clone();
    let target = |port| Target {
        host: d.spec.address.clone(),
        port,
        os_hint: Some("fortiswitch".into()),
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let rust = RustStart::new(templates());
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut engine = rust.start().await.unwrap();
    let run = collect_device(
        &mut engine,
        &catalogs,
        &target(sim.port()),
        &auth_of(&d),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    engine.quit().await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(
        run.results
            .iter()
            .any(|r| r.step.cmd == "get switch lldp neighbors-detail"
                && r.outcome.status == "ok"
                && !r.outcome.rows.is_empty()),
        "{:?}",
        run.log
    );
    if let Some(location) = dev_sidecar() {
        let sim = Simulator::start(&net, None, 0).await.unwrap();
        let mut engine = Sidecar::spawn(&location).await.expect("the sidecar starts");
        let other = collect_device(
            &mut engine,
            &catalogs,
            &target(sim.port()),
            &auth_of(&d),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        engine.quit().await;
        assert_eq!(other.failure, None, "through the sidecar: {:?}", other.log);
        let (got, expected) = (shape(&run).3, shape(&other).3);
        assert_eq!(
            got.len(),
            expected.len(),
            "the engines ran other steps past the banner"
        );
        for (r, s) in got.iter().zip(&expected) {
            assert_eq!(
                r, s,
                "`{}` differs between the engines past the banner",
                s.0
            );
        }
    }
}

fn ftd() -> Network {
    let mut net =
        Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/site-ftd-eos"))
            .unwrap()
            .paging_on();
    net.devices.retain(|d| d.spec.name == "FTD-1");
    net
}

/// An FTD collected from a known OS, the ASA catalog's (as a box a
/// collection recorded is asked again) or the FTD's own name, with no
/// fingerprint pass to say which form it is: both engines learn its form
/// and open it with the FTD session, at its bare `>` prompt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ftd_collected_from_a_known_os_is_opened_as_an_ftd_by_both_engines() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let net = ftd();
    let d = net.devices[0].clone();
    let rust = RustStart::new(templates());
    for hint in ["cisco_asa", "cisco_ftd"] {
        let target = |port| Target {
            host: d.spec.address.clone(),
            port,
            os_hint: Some(hint.into()),
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        };
        let sim = Simulator::start(&net, None, 0).await.unwrap();
        let mut engine = rust.start().await.unwrap();
        let run = collect_device(
            &mut engine,
            &catalogs,
            &target(sim.port()),
            &auth_of(&d),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        engine.quit().await;
        assert_eq!(run.failure, None, "{hint}: {:?}", run.log);
        assert_eq!(
            run.os.as_deref(),
            Some("cisco_asa"),
            "{hint}: stored under its catalog's OS"
        );
        assert_eq!(
            run.prompt, ">",
            "{hint}: opened at another prompt: {:?}",
            run.log
        );
        assert!(
            run.log.iter().any(|l| l.contains("opened as cisco_ftd")),
            "{hint}: not opened as an FTD: {:?}",
            run.log
        );
        assert!(
            run.results
                .iter()
                .any(|r| r.outcome.status == "ok" && !r.outcome.rows.is_empty()),
            "{hint}: no rows: {:?}",
            run.log
        );
        if let Some(location) = dev_sidecar() {
            let sim = Simulator::start(&net, None, 0).await.unwrap();
            let mut engine = Sidecar::spawn(&location).await.expect("the sidecar starts");
            let other = collect_device(
                &mut engine,
                &catalogs,
                &target(sim.port()),
                &auth_of(&d),
                &RunOptions::default(),
                &Quiet,
            )
            .await;
            engine.quit().await;
            assert_eq!(
                shape(&run),
                shape(&other),
                "{hint}: the engines differ\nrust: {:?}\nsidecar: {:?}",
                run.log,
                other.log
            );
        }
    }
}

/// A path's device asked again live, an FTD the collection stored under
/// the ASA catalog: both engines open it as an FTD and ask its commands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ftd_asked_live_is_opened_as_an_ftd_by_both_engines() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let asa = catalogs.iter().find(|c| c.os == "cisco_asa").unwrap();
    let net = ftd();
    let d = net.devices[0].clone();
    let vars: BTreeMap<String, String> = [
        ("dst", "10.50.10.5"),
        ("src", "192.0.2.10"),
        ("vrf", "default"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let target = |port| Target {
        host: d.spec.address.clone(),
        port,
        os_hint: Some("cisco_asa".into()),
        role_override: None,
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let rust = RustStart::new(templates());
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut engine = rust.start().await.unwrap();
    let run = corelens_collect::live::ask(
        &mut engine,
        asa,
        &target(sim.port()),
        &auth_of(&d),
        &RunOptions::default(),
        &vars,
        None,
    )
    .await;
    engine.quit().await;
    assert_eq!(run.failure, None, "through the Rust session: {:?}", run.log);
    assert!(
        run.answers.iter().any(|a| a.status != "skipped"),
        "nothing asked: {:?}",
        run.log
    );
    assert!(
        run.host_key.is_some() && run.host_key_first_seen,
        "the host key it met is reported as new"
    );
    if let Some(location) = dev_sidecar() {
        let sim = Simulator::start(&net, None, 0).await.unwrap();
        let mut engine = Sidecar::spawn(&location).await.expect("the sidecar starts");
        let other = corelens_collect::live::ask(
            &mut engine,
            asa,
            &target(sim.port()),
            &auth_of(&d),
            &RunOptions::default(),
            &vars,
            None,
        )
        .await;
        engine.quit().await;
        assert_eq!(other.failure, None, "through the sidecar: {:?}", other.log);
        let answers = |r: &corelens_collect::live::LiveRun| {
            r.answers
                .iter()
                .map(|a| (a.command.clone(), a.status.clone(), a.raw.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            answers(&run),
            answers(&other),
            "the engines asked or read differently"
        );
    }
}

/// A command the FTD does not have is refused, as the same command is on
/// an ASA: `unsupported` through both engines, never an answer. Its FTD
/// commands (`show network`, `show managers`, planned for the `ftd` role)
/// have no reply in the simulated FTD, which refuses them as an FTD does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_an_ftd_refuses_is_unsupported_through_both_engines() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let net = ftd();
    let d = net.devices[0].clone();
    let target = |port| Target {
        host: d.spec.address.clone(),
        port,
        os_hint: None,
        role_override: Some("ftd".into()),
        known_host_key: None,
        transport: Default::default(),
        via: Vec::new(),
    };
    let check = |engine: &str, run: &DeviceRun| {
        assert_eq!(run.failure, None, "{engine}: {:?}", run.log);
        for cmd in ["show network", "show managers"] {
            let r = run
                .results
                .iter()
                .find(|r| r.step.cmd == cmd)
                .unwrap_or_else(|| {
                    panic!(
                        "{engine}: `{cmd}` not asked: {:?}",
                        run.results.iter().map(|r| &r.step.cmd).collect::<Vec<_>>()
                    )
                });
            assert_eq!(
                r.outcome.status, "unsupported",
                "{engine}: `{cmd}`: {:?}",
                r.outcome.raw
            );
        }
    };
    let rust = RustStart::new(templates());
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut engine = rust.start().await.unwrap();
    let run = collect_device(
        &mut engine,
        &catalogs,
        &target(sim.port()),
        &auth_of(&d),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    engine.quit().await;
    check("rust", &run);
    if let Some(location) = dev_sidecar() {
        let sim = Simulator::start(&net, None, 0).await.unwrap();
        let mut engine = Sidecar::spawn(&location).await.expect("the sidecar starts");
        let other = collect_device(
            &mut engine,
            &catalogs,
            &target(sim.port()),
            &auth_of(&d),
            &RunOptions::default(),
            &Quiet,
        )
        .await;
        engine.quit().await;
        check("sidecar", &other);
    }
}

/// A recorded FTD reply that refuses its command reads as a refusal, as
/// it does when the device is asked.
#[test]
fn a_recorded_ftd_refusal_reads_as_unsupported() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let asa = catalogs.iter().find(|c| c.os == "cisco_asa").unwrap();
    assert!(corelens_collect::reply::refused(
        asa,
        "Invalid command: show bgp summary\n"
    ));
    assert!(corelens_collect::reply::refused(
        asa,
        "ERROR: % Invalid input detected at '^' marker.\n"
    ));
    assert!(corelens_collect::reply::refused(
        asa,
        "Syntax error: Illegal parameter\n"
    ));
}

/// An AOS-S switch with a manager user name, and an ICX whose `enable`
/// authenticates against its local users, ask `Username:` (`User Name:`)
/// before the enable password. Neither engine types the enable secret
/// there: the question echoes what is typed, and a device may log a
/// failed user name. Each engine gives up on the privilege level instead,
/// and the secret reaches no line the device asked a user name on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_enable_secret_is_never_typed_where_enable_asks_for_a_user_name() {
    const SECRET: &str = "not-a-real-enable-secret";
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let chosen = one_per_platform();
    for platform in ["Aoss", "RuckusIcx"] {
        let mut net = chosen[platform].clone();
        let d = &mut net.devices[0];
        d.spec.privileged = false;
        d.login.enable = Some(SECRET.into());
        d.login.enable_asks_user = true;
        let name = d.spec.name.clone();
        let typed_as_user = |sim: &Simulator| {
            sim.asked()
                .into_iter()
                .filter_map(|a| {
                    a.command
                        .strip_prefix(corelens_sim::console::ENABLE_USER_TYPED)
                        .map(str::to_string)
                })
                .collect::<Vec<_>>()
        };
        let (by_rust, sim) = collect_all(
            RustStart::new(templates()).start().await.unwrap(),
            &catalogs,
            &net,
        )
        .await;
        let run = &by_rust[&name];
        assert!(
            !typed_as_user(&sim).iter().any(|t| t.contains(SECRET)),
            "{platform}: the Rust engine typed the secret as a user name"
        );
        assert!(
            run.failure.is_some(),
            "{platform}: privileged without the user name it was asked: {:?}",
            run.log
        );
        assert!(
            run.log.iter().any(|l| l.contains("user name")),
            "{platform}: the log does not say why: {:?}",
            run.log
        );
        if let Some(location) = dev_sidecar() {
            let (by_sidecar, sim) = collect_all(
                Sidecar::spawn(&location).await.expect("the sidecar starts"),
                &catalogs,
                &net,
            )
            .await;
            assert!(
                !typed_as_user(&sim).iter().any(|t| t.contains(SECRET)),
                "{platform}: the sidecar typed the secret as a user name"
            );
            assert!(by_sidecar[&name].failure.is_some(), "{platform}: privileged through the sidecar without the user name it was asked: {:?}", by_sidecar[&name].log);
        }
    }
}
