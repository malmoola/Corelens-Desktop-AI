//! Every simulated network collected through the real Python sidecar twice:
//! once as the network is, once with every device paging as its platform
//! does by default (`Network::paging_on`). The session turns paging off
//! where the platform lets it and answers the pager where it does not, so
//! both collections give the same steps, the same outcomes and the same
//! row counts. IOS, NX-OS and EOS take the `terminal length 0` the session
//! sends before anything else, so these collections never meet their
//! pager; the second test makes every platform's pager meet the session.
//!
//! Needs the development sidecar (`sidecar/.venv`, or
//! `CORELENS_SIDECAR_PYTHON`); without one it says so and passes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, DeviceRun, Quiet, RunOptions, Target};
use corelens_collect::sidecar::{Auth, Sidecar, SidecarLocation};
use corelens_sim::{Network, Platform, Simulator};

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
    venv.exists().then(|| SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates,
    })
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

/// What a collection must give the same way twice: whether it failed, the
/// OS, and per step its command, context, outcome and number of rows.
fn shape(run: &DeviceRun) -> (Option<String>, Option<String>, Vec<String>) {
    let steps = run
        .results
        .iter()
        .map(|r| {
            format!(
                "{} [{}] {} {} rows",
                r.step.cmd,
                r.step
                    .context
                    .as_ref()
                    .map(|(k, n)| format!("{k} {n}"))
                    .unwrap_or_default(),
                r.outcome.status,
                r.outcome.rows.len()
            )
        })
        .collect();
    (run.failure.clone(), run.os.clone(), steps)
}

async fn collect_all(
    location: &SidecarLocation,
    catalogs: &[Catalog],
    net: &Network,
) -> (BTreeMap<String, DeviceRun>, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let mut sidecar = Sidecar::spawn(location).await.expect("the sidecar starts");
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
                &mut sidecar,
                catalogs,
                &target,
                &auth,
                &RunOptions::default(),
                &Quiet,
            )
            .await,
        );
    }
    sidecar.quit().await;
    (runs, sim)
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
            assert_eq!(
                run.failure, None,
                "{}/{name} failed without paging: {:?}",
                net.spec.name, run.log
            );
            assert_eq!(
                shape(paged),
                shape(run),
                "{}/{name}: paging changed the collection: {:?}",
                net.spec.name,
                paged.log
            );
        }
        // Paging makes a reading session type nothing more, and no session
        // types a configuration line.
        assert_eq!(
            configuring(&paging_net, &sim),
            configuring(&net, &plain_sim),
            "{}: paging changed what was typed",
            net.spec.name
        );
        for s in [&plain_sim, &sim] {
            let lines: Vec<(String, Vec<String>)> = s
                .configured()
                .into_iter()
                .map(|(d, lines)| {
                    let kept = lines
                        .into_iter()
                        .filter(|l| !entering(&net, &d, l) && l != "end" && l != "next")
                        .collect();
                    (d, kept)
                })
                .filter(|(_, l): &(String, Vec<String>)| !l.is_empty())
                .collect();
            assert!(
                lines.is_empty(),
                "{}: a reading session typed configuration: {lines:?}",
                net.spec.name
            );
        }
        let stopped = sim.paged();
        pages += stopped.len();
        report.push(format!(
            "{:18} {} devices, {} replies stopped at the pager",
            net.spec.name,
            plain.len(),
            stopped.len()
        ));
    }
    eprintln!("{}", report.join("\n"));
    assert!(
        pages > 0,
        "no reply stopped at a pager: the paging collections paged nothing"
    );
}

/// What the pass that recognises a device reads from it: the reply to the
/// platform's fingerprint probe, through the real sidecar's generic session.
async fn recognise(location: &SidecarLocation, net: &Network, probe: &str) -> (String, Simulator) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let d = &net.devices[0];
    let mut sidecar = Sidecar::spawn(location).await.expect("the sidecar starts");
    let auth = Auth {
        username: d.login.username.clone(),
        password: d.login.password.clone(),
        enable: d.login.enable.clone(),
        private_key: None,
    };
    let opened = sidecar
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
    let reply = sidecar.run("fp", probe, "none", &[], 15000).await.unwrap();
    assert_eq!(
        reply.status, "ok",
        "{}: {probe}: {:?}",
        d.spec.name, reply.error
    );
    let _ = sidecar.close("fp").await;
    sidecar.quit().await;
    (reply.raw, sim)
}

/// Before the OS is known the sidecar's only paging command is `terminal
/// length 0`, which IOS, NX-OS and EOS take, so a collection never meets
/// their pager. Where it is refused (command authorization) the generic
/// pass reads past each platform's marker and takes out its wipe: one
/// device per platform, paging every four lines and refusing every paging
/// command, gives the same fingerprint text as with no pager at all. Each
/// platform's device is the first of it in the networks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pass_that_recognises_a_device_reads_past_every_platform_s_pager() {
    let Some(location) = dev_sidecar() else {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    };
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
    // The platforms of the Linux-like and RouterOS shells are read in
    // tests of their own (`the_documented_platforms_read_alike.rs`).
    chosen.retain(|k, _| want.contains(&k.as_str()));
    assert_eq!(
        chosen.keys().map(String::as_str).collect::<Vec<_>>(),
        want,
        "a device per platform with a pager"
    );
    for (platform, net) in &chosen {
        if net.devices[0].spec.os_hint.is_some() {
            // Its shell asks for the user again before any prompt: the
            // recognising pass never reaches one, and a collection is told
            // its OS.
            eprintln!("{platform:10} not recognised: collected with its OS named");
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
        let name = net.devices[0].spec.name.clone();
        let (plain, plain_sim) = recognise(&location, net, probe).await;
        assert!(
            plain_sim.paged().is_empty(),
            "{platform} {name}: paged with no pager set"
        );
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
        let (paged, sim) = recognise(&location, &locked, probe).await;
        if net.devices[0].spec.platform.has_pager() {
            assert!(
                !sim.paged().is_empty(),
                "{platform} {name}: `{probe}` never stopped at the pager"
            );
            assert!(
                plain.lines().count() > 4,
                "{platform} {name}: `{probe}` is shorter than a page"
            );
        } else {
            // A shell prints a reply whole whatever length it is given.
            assert!(
                sim.paged().is_empty(),
                "{platform} {name}: a shell paged `{probe}`"
            );
        }
        assert_eq!(
            paged, plain,
            "{platform} {name}: the pager or its wipe was left in `{probe}`"
        );
        eprintln!("{platform:10} {name:10} `{probe}` read past its pager");
    }
}

/// Each firewall of firewall-contexts lists the contexts it has, nothing
/// from a header or a total line, and a session of its catalog enters each
/// one and reads that context's own reply.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_firewall_lists_its_own_contexts_and_the_session_enters_each() {
    let Some(location) = dev_sidecar() else {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    };
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let net =
        Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/firewall-contexts"))
            .unwrap();
    let (runs, sim) = collect_all(&location, &catalogs, &net).await;
    for d in &net.devices {
        let mut want = d.spec.contexts.clone();
        want.sort();
        assert_eq!(
            runs[&d.spec.name].contexts, want,
            "{}: the contexts listed",
            d.spec.name
        );
    }
    let mut sidecar = Sidecar::spawn(&location).await.expect("the sidecar starts");
    for (name, cmd, key) in [
        ("ASA-MC", "show route", "show-route"),
        (
            "PA-MV",
            "show running security-policy",
            "show-running-security-policy",
        ),
    ] {
        let d = net.device(name).unwrap();
        let run = &runs[name];
        let catalog = catalogs
            .iter()
            .find(|c| Some(&c.os) == run.os.as_ref())
            .unwrap();
        let kind = run.context_kind.clone().unwrap();
        let auth = Auth {
            username: d.login.username.clone(),
            password: d.login.password.clone(),
            enable: d.login.enable.clone(),
            private_key: None,
        };
        let spec = serde_json::to_value(&catalog.session).unwrap();
        let opened = sidecar
            .open(
                name,
                &d.spec.address,
                sim.port(),
                &catalog.os,
                &auth,
                &spec,
                5000,
                5000,
                None,
                "ssh",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(opened.status, "ok", "{name}: {:?}", opened.error);
        for ctx in &run.contexts {
            let switched = sidecar.switch(name, &kind, Some(ctx)).await.unwrap();
            assert_eq!(switched.status, "ok", "{name} {ctx}: {:?}", switched.error);
            let reply = sidecar.run(name, cmd, "none", &[], 15000).await.unwrap();
            let own = &d.replies[&corelens_sim::network::in_context(ctx, key)];
            let lines = |t: &str| {
                t.trim()
                    .lines()
                    .map(|l| l.trim_end().to_string())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                lines(&reply.raw),
                lines(own),
                "{name} {ctx}: `{cmd}` is not the context's own reply"
            );
        }
        let _ = sidecar.close(name).await;
    }
    sidecar.quit().await;
    let refused: Vec<_> = sim
        .asked()
        .into_iter()
        .filter(|a| !a.answered)
        .map(|a| format!("{}: {}", a.device, a.command))
        .collect();
    assert!(
        !refused
            .iter()
            .any(|r| r.contains("changeto") || r.contains("target-vsys")),
        "a context switch was refused: {refused:?}"
    );
}
