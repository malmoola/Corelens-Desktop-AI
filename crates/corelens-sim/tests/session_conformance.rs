//! Session conformance: every fixture in the repository that the session
//! engine can be run against, run through it and held to what the fixture
//! says.
//!
//! What is held, per fixture: a reply served by a simulated device of its
//! platform, pager on, is read back whole through a session (the text
//! after the pager, the echo and the prompt were handled is the
//! fixture's, line for line); every command a device was sent, from the
//! session's first step to its close, passes the read-only allowlist or
//! the session-step vocabulary, on every simulated network and every fault
//! scenario; and a reply read with no session gives the status, the rows
//! and the error the Python reader gave for it.
//!
//! The Python session engine shipped until version 2.31.0 and is gone.
//! While it still ran, the suite compared the two engines on every
//! fixture, and what its reader answered was written down for the replies
//! whose expected reading was nothing but its answer
//! (`tests/frozen/replies.jsonl` for the lab and Diagnose replies,
//! `tests/frozen/json-whole-and-broken.txt` for JSON whole and broken).
//! Those answers are what the Rust readers are held to now. A reply added
//! since has no answer there: it is read, and the test says how many such
//! there were. Every answer written down must still be met by a reply, so
//! neither file can go stale in silence. The vendored template captures
//! need no such file: their expected rows are the `.yml` beside each
//! (`corelens-catalog/tests/ntc_conformance.rs`).
//!
//! The fixtures, and which are real:
//! - `captured`: replies taken from devices. ntc-templates' test captures
//!   (`resources/templates/tests`, contributed from real devices, vendored)
//!   and the reduced lab captures (`crates/corelens-discover/fixtures`:
//!   FortiOS 7.6 layouts, Cumulus 5.18, an AOS-CX login). Each reply is
//!   served by a simulated device of its platform, paging on, so the
//!   session around it is simulated; the text inside is captured.
//! - `written`: replies written from documentation, never from a device
//!   (`resources/diagnose/fixtures`, the simulated networks under
//!   `crates/corelens-sim/networks`).
//!
//! `every_fixture_is_accounted_for` lists every fixture file, and fails on
//! one that no part of the suite runs and that is not listed with the
//! reason it cannot be run.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use corelens_catalog::textfsm::Engine as Templates;
use corelens_catalog::{load_dir, verdict, Catalog, Command, Step};
use corelens_collect::reply::step_of;
use corelens_collect::run::{
    collect_device, session_parser, settle, CommandOutcome, Quiet, RunOptions, Target,
};
use corelens_collect::rust_session::wire::SessionStep;
use corelens_collect::rust_session::RustStart;
use corelens_collect::session::{guarded_run, Auth, CollectorSession, Reply, StartSession};
use corelens_sim::network::{slug, Device, DeviceSpec, Login, NetworkSpec};
use corelens_sim::{Network, Platform, Scenario, Simulator};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates_dir() -> PathBuf {
    repo().join("resources/templates/ntc")
}

fn catalogs() -> Vec<Catalog> {
    load_dir(&repo().join("resources/catalog")).unwrap()
}

fn options() -> RunOptions {
    RunOptions {
        engine: Some(Arc::new(Templates::new(templates_dir()))),
        ..Default::default()
    }
}

/// The simulated platform a catalog's sessions are served by, where the
/// simulator has one. FortiSwitchOS is served by the FortiOS console: its
/// CLI is FortiOS's (the same `NAME # ` prompt, the same `get` and
/// `diagnose` commands); the simulator has no FortiSwitch platform of its own.
fn platform_of(os: &str) -> Option<Platform> {
    Some(match os {
        "cisco_ios" => Platform::CiscoIos,
        "cisco_nxos" => Platform::CiscoNxos,
        "cisco_asa" => Platform::CiscoAsa,
        "fortios" => Platform::Fortios,
        "panos" => Platform::Panos,
        "arista_eos" => Platform::AristaEos,
        "juniper_junos" => Platform::Junos,
        "aoscx" => Platform::Aoscx,
        "aoss" => Platform::Aoss,
        "cisco_iosxr" => Platform::CiscoIosxr,
        "cisco_s300" => Platform::CiscoS300,
        "cisco_viptela" => Platform::CiscoViptela,
        "cisco_wlc_aireos" => Platform::CiscoWlcAireos,
        "hpe_comware" => Platform::HpeComware,
        "huawei_vrp" => Platform::HuaweiVrp,
        "ruckus_icx" => Platform::RuckusIcx,
        "extreme_exos" => Platform::ExtremeExos,
        "aruba_os" => Platform::ArubaOs,
        "fortiswitch" => Platform::Fortiswitch,
        "mikrotik_routeros" => Platform::MikrotikRouteros,
        "ubiquiti_edgeos" => Platform::UbiquitiEdgeos,
        "vyos" => Platform::Vyos,
        "cumulus" => Platform::Cumulus,
        "cumulus_nvue" => Platform::CumulusNvue,
        "sonic" => Platform::Sonic,
        "onyx" => Platform::Onyx,
        "dell_os10" => Platform::DellOs10,
        "hosts" => Platform::Linux,
        _ => return None,
    })
}

fn platform_name(p: Platform) -> &'static str {
    match p {
        Platform::CiscoIos => "cisco_ios",
        Platform::CiscoNxos => "cisco_nxos",
        Platform::CiscoAsa => "cisco_asa",
        Platform::CiscoFtd => "cisco_ftd",
        Platform::Fortios => "fortios",
        Platform::Panos => "panos",
        Platform::AristaEos => "arista_eos",
        Platform::Junos => "junos",
        Platform::Aoscx => "aoscx",
        Platform::Aoss => "aoss",
        Platform::CiscoIosxr => "cisco_iosxr",
        Platform::CiscoS300 => "cisco_s300",
        Platform::CiscoViptela => "cisco_viptela",
        Platform::CiscoWlcAireos => "cisco_wlc_aireos",
        Platform::HpeComware => "hpe_comware",
        Platform::Fortiswitch => "fortiswitch",
        Platform::ArubaOs => "aruba_os",
        Platform::ExtremeExos => "extreme_exos",
        Platform::RuckusIcx => "ruckus_icx",
        Platform::HuaweiVrp => "huawei_vrp",
        Platform::MikrotikRouteros => "mikrotik_routeros",
        Platform::UbiquitiEdgeos => "ubiquiti_edgeos",
        Platform::Vyos => "vyos",
        Platform::Cumulus => "cumulus",
        Platform::CumulusNvue => "cumulus_nvue",
        Platform::Sonic => "sonic",
        Platform::Onyx => "onyx",
        Platform::DellOs10 => "dell_os10",
        Platform::Linux => "linux",
    }
}

/// A command's placeholders filled with fixed, obviously invented values,
/// as a plan fills them.
fn filled(cmd: &str) -> String {
    let re = regex::Regex::new(r"\{([a-z_]+)\}").unwrap();
    re.replace_all(cmd, |c: &regex::Captures| match &c[1] {
        "dst" => "192.0.2.10".to_string(),
        "src" => "192.0.2.20".to_string(),
        "vdom" => "root".to_string(),
        "vsys" => "vsys1".to_string(),
        _ => "FIXTURE".to_string(),
    })
    .into_owned()
}

/// A catalog command as the step a collection sends for it.
fn step_for(c: &Command) -> Step {
    let mut step = step_of(c);
    step.cmd = filled(&c.cmd);
    step.parser = c.ssh_parser().to_string();
    step
}

fn read_text(path: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned()
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            files_under(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn rel(path: &Path) -> String {
    let root = repo().canonicalize().unwrap();
    let p = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    p.strip_prefix(&root)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| path.display().to_string())
}

// ---------------------------------------------------------------- fixtures

/// One reply fixture: the file, the catalog whose step reads it, the step.
#[derive(Clone)]
struct ReplyCase {
    set: &'static str,
    file: PathBuf,
    os: String,
    step: Step,
    also: Vec<String>,
    raw: String,
}

/// Every ntc-templates capture that a catalog step reads: (catalog os,
/// step, also, file). The step's template is the capture's.
fn ntc_cases(catalogs: &[Catalog]) -> Vec<ReplyCase> {
    let tests = repo().join("resources/templates/tests");
    let platforms: Vec<String> = std::fs::read_dir(&tests)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for catalog in catalogs {
        for c in catalog.commands.iter().chain(&catalog.live_path) {
            let Some(template) = c.ssh_parser().strip_prefix("textfsm:") else {
                continue;
            };
            for p in &platforms {
                let Some(command) = template
                    .strip_prefix(p.as_str())
                    .and_then(|r| r.strip_prefix('_'))
                else {
                    continue;
                };
                let dir = tests.join(p).join(command);
                let mut raws: Vec<PathBuf> = std::fs::read_dir(&dir)
                    .map(|rd| {
                        rd.flatten()
                            .map(|e| e.path())
                            .filter(|f| f.extension().is_some_and(|x| x == "raw"))
                            .collect()
                    })
                    .unwrap_or_default();
                raws.sort();
                for raw in raws {
                    if !seen.insert((catalog.os.clone(), raw.clone())) {
                        continue;
                    }
                    out.push(ReplyCase {
                        set: "ntc-templates captures",
                        file: raw.clone(),
                        os: catalog.os.clone(),
                        step: step_for(c),
                        also: c.also.clone(),
                        raw: read_text(&raw),
                    });
                }
            }
        }
    }
    out
}

/// The catalog command whose reply a lab capture file holds: the file is
/// named after the command (`get_system_status_fortigate.txt`: the command,
/// then the box it came from).
fn lab_command<'a>(catalog: &'a Catalog, stem: &str) -> Option<&'a Command> {
    catalog
        .commands
        .iter()
        .chain(&catalog.live_path)
        .find(|c| !c.cmd.starts_with('/') && slug(&c.cmd).replace('-', "_") == stem)
}

/// The operator's lab captures (`crates/corelens-discover/fixtures`): each
/// reply file with the catalog step that sends its command, or the reason
/// no step does. The AOS-CX login transcript is a session case of its own
/// (`aoscx_login`).
fn lab_cases(catalogs: &[Catalog]) -> (Vec<ReplyCase>, Vec<(PathBuf, String)>) {
    let mut cases = Vec::new();
    let mut not_run = Vec::new();
    let mut files = Vec::new();
    files_under(
        &repo().join("crates/corelens-discover/fixtures"),
        &mut files,
    );
    for f in files
        .into_iter()
        .filter(|f| f.extension().is_some_and(|x| x == "txt"))
    {
        let dir = f
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let stem = f.file_stem().unwrap().to_string_lossy().into_owned();
        let candidates: &[&str] = match dir.as_str() {
            "fortios76" if stem.ends_with("_fortigate") => &["fortios"],
            "fortios76" => &["fortiswitch"],
            "fortigate_site" => &["fortios"],
            "cumulus5" => &["cumulus_nvue", "cumulus"],
            "asav924" | "asav924_standby" => &["cisco_asa"],
            "nx9300v104_a" | "nx9300v104_b" => &["cisco_nxos"],
            "iol1718_l2_a" | "iol1718_l2_b" => &["cisco_ios"],
            "aoscx1016_a" | "aoscx1016_b" => &["aoscx"],
            "iosxrv9k722" => &["cisco_iosxr"],
            "aoscx" => continue,
            other => panic!("{other}: a lab capture folder the suite does not know"),
        };
        let bare = stem
            .trim_end_matches("_fortigate")
            .trim_end_matches("_fortiswitch");
        let found = candidates.iter().find_map(|os| {
            let catalog = catalogs.iter().find(|c| c.os == *os).unwrap();
            lab_command(catalog, bare).map(|c| (catalog, c))
        });
        match found {
            Some((catalog, c)) => cases.push(ReplyCase { set: "lab captures", file: f.clone(), os: catalog.os.clone(), step: step_for(c), also: c.also.clone(), raw: read_text(&f) }),
            None if bare.starts_with("vtysh_") || bare.starts_with("lldpcli_") => not_run.push((f, "run under sudo on the lab switch; Corelens never sends sudo, so no catalog step sends this command (read by the classic crawler's readers only)".to_string())),
            None => not_run.push((f, format!("no catalog step of {candidates:?} sends this command in this form (the catalog asks for its JSON form); read by the classic crawler's readers only"))),
        }
    }
    (cases, not_run)
}

/// Diagnose's fixture folder for a platform, and the catalog it collects with.
fn diagnose_os(dir: &str) -> &'static str {
    match dir {
        "aruba_aoscx" => "aoscx",
        "cisco_asa" => "cisco_asa",
        "cisco_ios" => "cisco_ios",
        "cisco_nxos" => "cisco_nxos",
        "fortinet" => "fortios",
        "juniper_junos" => "juniper_junos",
        "paloalto_panos" => "panos",
        other => panic!("{other}: a Diagnose fixture folder the suite does not know"),
    }
}

/// Diagnose's written replies (`resources/diagnose/fixtures`), healthy and
/// broken: each with the playbook command it answers, read with the
/// catalog's parser where the catalog has the same command, as text where
/// it does not.
fn diagnose_cases(catalogs: &[Catalog]) -> Vec<ReplyCase> {
    let root = repo().join("resources/diagnose/fixtures");
    let mut out = Vec::new();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let playbook: serde_yaml_ng::Value = serde_yaml_ng::from_str(
            &std::fs::read_to_string(repo().join(format!("resources/diagnose/{name}.yaml")))
                .unwrap(),
        )
        .unwrap();
        let commands: BTreeMap<String, String> = playbook["commands"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(|c| {
                Some((
                    c["id"].as_str()?.to_string(),
                    c["command"].as_str()?.to_string(),
                ))
            })
            .collect();
        // A playbook read over a manager's API (Meraki, FMC, ISE) has no
        // device commands for a session to answer; its replies are API
        // answers, tested where those playbooks are.
        let over_api = playbook.get("api").is_some()
            || playbook["commands"]
                .as_sequence()
                .is_some_and(|cs| cs.iter().all(|c| c.get("api").is_some()));
        // Read through another device (a FortiGate for its access points
        // and switches, a Cisco wireless controller for its access points)
        // or over SNMP: the replies are cut to one device or
        // are MIB values, not a session's answers to its own commands.
        let through_another = matches!(
            name.as_str(),
            "fortinet_fortiap"
                | "fortinet_fortiswitch"
                | "cisco_9800_ap"
                | "cisco_aireos_ap"
                | "snmp"
        );
        if over_api || through_another {
            continue;
        }
        let os = diagnose_os(&name);
        let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
        let mut files = Vec::new();
        files_under(&dir, &mut files);
        for f in files {
            let id = f.file_stem().unwrap().to_string_lossy().into_owned();
            let cmd = commands
                .get(&id)
                .unwrap_or_else(|| panic!("{}: no playbook command `{id}`", rel(&f)));
            // Diagnose asks for text. Where the catalog asks the same command
            // for its JSON or XML (with the session's structured suffix), the
            // fixture is not that reply and is read as text.
            let step = match catalog
                .commands
                .iter()
                .chain(&catalog.live_path)
                .find(|c| c.cmd == *cmd && c.ssh_parser() != "json" && c.ssh_parser() != "xml")
            {
                Some(c) => step_for(c),
                None => Step {
                    id: format!("diagnose.{id}"),
                    cmd: filled(cmd),
                    gate: "always".into(),
                    because: Vec::new(),
                    parser: "none".into(),
                    feeds: Vec::new(),
                    weight: corelens_catalog::Weight::Light,
                    timeout: 30,
                    verified: corelens_catalog::Verified::Docs,
                    context: None,
                    scope: None,
                },
            };
            let also = catalog
                .commands
                .iter()
                .find(|c| c.cmd == *cmd)
                .map(|c| c.also.clone())
                .unwrap_or_default();
            out.push(ReplyCase {
                set: "diagnose fixtures",
                file: f.clone(),
                os: os.to_string(),
                step,
                also,
                raw: read_text(&f),
            });
        }
    }
    out
}

/// Every reply fixture, session-served or not.
fn all_reply_cases(catalogs: &[Catalog]) -> (Vec<ReplyCase>, Vec<(PathBuf, String)>) {
    let mut cases = ntc_cases(catalogs);
    let (lab, not_run) = lab_cases(catalogs);
    cases.extend(lab);
    cases.extend(diagnose_cases(catalogs));
    (cases, not_run)
}

// ------------------------------------------------------- what is held

/// The first line at which what was read differs from the fixture, for the
/// failure message.
fn first_line(read: &str, fixture: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) =
        (read.split('\n').collect(), fixture.split('\n').collect());
    for i in 0..a.len().max(b.len()) {
        if a.get(i) != b.get(i) {
            return format!(
                "line {}: read {:?} | fixture {:?}",
                i + 1,
                a.get(i),
                b.get(i)
            );
        }
    }
    "the same lines, other bytes".into()
}

/// How a session opened, for a failure message: its status and its error.
fn reply_shape(r: &Reply) -> String {
    format!("status={} error={:?}", r.status, r.error)
}

/// A command the device was sent that neither the read-only allowlist nor
/// the session-step vocabulary passes.
fn outside_the_allowlist(command: &str) -> bool {
    !verdict(command).is_ok() && SessionStep::new(command).is_err()
}

/// What the session engine did with one device: how it opened, each
/// command's outcome, every command the device was sent.
#[derive(Default)]
struct Session {
    opened: String,
    outcomes: Vec<(String, CommandOutcome)>,
    sent: Vec<String>,
}

// ------------------------------------------------- session-level: replies

/// A device of `platform` that answers each of `cases` with its fixture.
fn device_spec(name: &str, address: &str, platform: Platform, extra: &str) -> DeviceSpec {
    serde_yaml_ng::from_str(&format!(
        "{{name: {name}, address: {address}, platform: {}{extra}}}",
        platform_name(platform)
    ))
    .unwrap()
}

fn login() -> Login {
    Login {
        username: "conformance".into(),
        password: "not-a-real-password".into(),
        enable: Some("not-a-real-enable".into()),
        enable_asks_user: false,
    }
}

fn auth() -> Auth {
    let l = login();
    Auth {
        username: l.username,
        password: l.password,
        enable: l.enable,
        private_key: None,
    }
}

/// The cases of one catalog laid over as few devices as hold them: each
/// device answers a command once, so a command with several captures has
/// a device per capture.
fn rig(
    os: &str,
    platform: Platform,
    cases: &[ReplyCase],
    subnet: u8,
) -> (Network, Vec<Vec<ReplyCase>>) {
    let mut per_device: Vec<Vec<ReplyCase>> = Vec::new();
    for case in cases {
        let key = slug(&case.step.cmd);
        match per_device
            .iter_mut()
            .find(|d| d.iter().all(|c| slug(&c.step.cmd) != key))
        {
            Some(d) => d.push(case.clone()),
            None => per_device.push(vec![case.clone()]),
        }
    }
    let mut devices = Vec::new();
    for (i, d) in per_device.iter().enumerate() {
        let name = format!("CONF-{}-{}", os.to_uppercase().replace('_', "-"), i + 1);
        let spec = device_spec(&name, &format!("127.78.{subnet}.{}", i + 1), platform, "");
        let replies = d
            .iter()
            .map(|c| (slug(&c.step.cmd), c.raw.clone()))
            .collect();
        devices.push(Device {
            spec,
            login: login(),
            replies,
        });
    }
    let spec = NetworkSpec {
        name: format!("conformance-{os}"),
        description: String::new(),
        source: "captured".into(),
        login: login(),
        devices: devices.iter().map(|d| d.spec.clone()).collect(),
    };
    (
        Network {
            root: PathBuf::new(),
            spec,
            devices,
        }
        .paging_on(),
        per_device,
    )
}

/// Each device of `net` opened with `catalog`'s session through `engine`,
/// asked its own commands as a collection asks them, and closed.
async fn serve<S: CollectorSession>(
    mut engine: S,
    catalog: &Catalog,
    net: &Network,
    per_device: &[Vec<ReplyCase>],
) -> Vec<Session> {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    let options = options();
    let (os, spec) = catalog.session_spec_for("");
    let mut out = Vec::new();
    for (d, cases) in net.devices.iter().zip(per_device) {
        let mut s = Session::default();
        let opened = engine
            .open(
                "c",
                &d.spec.address,
                sim.port(),
                &os,
                &auth(),
                &spec,
                5000,
                5000,
                None,
                "ssh",
                &[],
            )
            .await;
        s.opened = match &opened {
            Ok(r) => reply_shape(r),
            Err(e) => format!("engine error: {e}"),
        };
        if opened.as_ref().is_ok_and(|r| r.status == "ok") {
            for case in cases {
                let parser = session_parser(&case.step, &options);
                let outcome = match guarded_run(
                    &mut engine,
                    "c",
                    &case.step.cmd,
                    &parser,
                    &case.also,
                    u64::from(case.step.timeout) * 1000,
                )
                .await
                {
                    Ok(reply) => {
                        let mut o: CommandOutcome = reply.into();
                        settle(&mut o, &case.step, &case.also, &options);
                        o
                    }
                    Err(e) => CommandOutcome {
                        status: "engine error".into(),
                        error: Some(e.to_string()),
                        ..Default::default()
                    },
                };
                s.outcomes.push((case.step.cmd.clone(), outcome));
            }
            let _ = engine.close("c").await;
        }
        s.sent = sim
            .asked()
            .into_iter()
            .filter(|a| a.device == d.spec.name)
            .map(|a| a.command)
            .collect();
        out.push(s);
    }
    engine.quit().await;
    out
}

/// Every captured and written reply whose catalog the simulator can serve,
/// served by a simulated device of its platform with the pager on, and
/// read back whole through a session; every command the devices were sent
/// passes the allowlist or the session vocabulary.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_served_reply_is_read_back_whole_through_a_session() {
    let catalogs = catalogs();
    let rust = RustStart::new(templates_dir());
    let (cases, _) = all_reply_cases(&catalogs);
    let mut by_set_and_os: BTreeMap<(&str, String), Vec<ReplyCase>> = BTreeMap::new();
    for c in cases.iter().filter(|c| platform_of(&c.os).is_some()) {
        by_set_and_os
            .entry((c.set, c.os.clone()))
            .or_default()
            .push(c.clone());
    }
    let (mut served_whole, mut not_whole, mut cases_in) = (0usize, Vec::new(), 0usize);
    let mut outside = Vec::new();
    let mut table = vec![format!("{:<44} {:>8}", "fixture set", "fixtures")];
    for (subnet, ((set, os), cases)) in by_set_and_os.iter().enumerate() {
        let catalog = catalogs.iter().find(|c| &c.os == os).unwrap();
        let platform = platform_of(os).unwrap();
        let (net, per_device) = rig(os, platform, cases, 10 + subnet as u8);
        let sessions = serve(rust.start().await.unwrap(), catalog, &net, &per_device).await;
        let label = format!("{set} / {os} (simulated {})", platform_name(platform));
        table.push(format!("{label:<44} {:>8}", cases.len()));
        for (i, d) in net.devices.iter().enumerate() {
            // A fixture counts only if the device served it: the text read
            // is the fixture's, line for line.
            for (case, (_, outcome)) in per_device[i].iter().zip(&sessions[i].outcomes) {
                if same_lines(&outcome.raw, &case.raw) {
                    served_whole += 1;
                } else {
                    not_whole.push(format!(
                        "{} `{}`: {} ({})",
                        rel(&case.file),
                        case.step.cmd,
                        outcome.status,
                        first_line(&normalised(&outcome.raw), &normalised(&case.raw))
                    ));
                }
            }
            // A fixture the session was never asked for (a session that
            // did not open, or one that ended early) is not served either.
            not_whole.extend(unserved(&per_device[i], &sessions[i]));
            for c in sessions[i].sent.iter().filter(|c| outside_the_allowlist(c)) {
                outside.push(format!("[{label}] {} was sent {c:?}", d.spec.name));
            }
            cases_in += per_device[i].len();
        }
    }
    eprintln!("{}", table.join("\n"));
    eprintln!("{served_whole} fixtures read back whole through the session");
    assert!(
        outside.is_empty(),
        "commands sent that neither the allowlist nor the session-step vocabulary passes:\n{}",
        outside.join("\n")
    );
    assert!(
        not_whole.is_empty(),
        "fixtures the simulated device did not serve whole:\n{}",
        not_whole.join("\n")
    );
    assert_eq!(
        served_whole, cases_in,
        "fixtures served whole, of those laid over the simulated devices"
    );
}

/// The fixtures laid over one device that the session never read back:
/// each one past the outcomes it answered, with how its session opened.
fn unserved(cases: &[ReplyCase], session: &Session) -> Vec<String> {
    cases
        .iter()
        .skip(session.outcomes.len())
        .map(|case| {
            format!(
                "{} `{}`: never read through a session (opened: {})",
                rel(&case.file),
                case.step.cmd,
                session.opened
            )
        })
        .collect()
}

/// A device whose session did not open leaves its fixtures unserved, and
/// the run fails on them; one that was read leaves none.
#[test]
fn a_device_the_session_did_not_open_leaves_its_fixtures_unserved() {
    let catalogs = catalogs();
    let ios = catalogs.iter().find(|c| c.os == "cisco_ios").unwrap();
    let c = ios
        .commands
        .iter()
        .find(|c| c.cmd == "show version")
        .unwrap();
    let case = ReplyCase {
        set: "test",
        file: repo().join("crates/corelens-sim/networks/campus/core-1/show-version.txt"),
        os: "cisco_ios".into(),
        step: step_for(c),
        also: Vec::new(),
        raw: String::new(),
    };
    let failed = Session {
        opened: "status=auth".into(),
        ..Default::default()
    };
    let left = unserved(std::slice::from_ref(&case), &failed);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].contains("never read") && left[0].contains("status=auth"),
        "{left:?}"
    );
    let read = Session {
        opened: "status=ok".into(),
        outcomes: vec![("show version".into(), CommandOutcome::default())],
        ..Default::default()
    };
    assert!(unserved(std::slice::from_ref(&case), &read).is_empty());
}

/// A reply's lines with their ends as a session hands them over: no
/// carriage returns, no trailing blanks, no blank first or last lines.
fn normalised(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .to_string()
}

fn same_lines(a: &str, b: &str) -> bool {
    normalised(a) == normalised(b)
}

/// The AOS-CX login a lab switch printed (its pre-login notice, then the
/// last-login lines after the password), served by a simulated AOS-CX
/// switch as its SSH banner and its banner after login, and the AOS-CX
/// session opened past it: the first command's reply is its own, whole,
/// with nothing of the banner in it. The switch around the banner is
/// simulated from documentation; the banner text is captured.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_aoscx_login_banner_is_read_past() {
    let catalogs = catalogs();
    let catalog = catalogs.iter().find(|c| c.os == "aoscx").unwrap();
    let file = repo().join("crates/corelens-discover/fixtures/aoscx/ssh_login.txt");
    let text = read_text(&file);
    // The first five lines are OpenSSH's own, not the switch's.
    let switch: Vec<&str> = text.lines().skip(5).collect();
    let at = switch
        .iter()
        .position(|l| l.ends_with("'s password:"))
        .expect("the password prompt");
    let before = switch[..at].join("\n");
    let after = switch[at + 1..].join("\n");
    let mut spec = device_spec("AOSCX-LOGIN", "127.78.9.1", Platform::Aoscx, "");
    spec.login_banner = Some(before);
    spec.banner = Some(after);
    let system = std::fs::read_to_string(
        repo().join("crates/corelens-sim/networks/office-mixed/cx-core-1/show-system.txt"),
    )
    .unwrap();
    let device = Device {
        spec: spec.clone(),
        login: login(),
        replies: [(slug("show system"), system.clone())]
            .into_iter()
            .collect(),
    };
    let net = Network {
        root: PathBuf::new(),
        spec: NetworkSpec {
            name: "conformance-aoscx-login".into(),
            description: String::new(),
            source: "captured".into(),
            login: login(),
            devices: vec![spec],
        },
        devices: vec![device],
    }
    .paging_on();
    let c = catalog
        .commands
        .iter()
        .find(|c| c.cmd == "show system")
        .unwrap();
    let case = ReplyCase {
        set: "lab captures",
        file: file.clone(),
        os: "aoscx".into(),
        step: step_for(c),
        also: c.also.clone(),
        raw: system,
    };
    let per_device = vec![vec![case]];
    let sessions = serve(
        RustStart::new(templates_dir()).start().await.unwrap(),
        catalog,
        &net,
        &per_device,
    )
    .await;
    let session = &sessions[0];
    assert!(
        session.opened.starts_with("status=ok"),
        "the session did not open past the banner: {}",
        session.opened
    );
    assert_eq!(session.outcomes.len(), 1, "`show system` was asked");
    let (_, outcome) = &session.outcomes[0];
    assert!(
        same_lines(&outcome.raw, &per_device[0][0].raw),
        "`show system` after the banner, {}",
        first_line(
            &normalised(&outcome.raw),
            &normalised(&per_device[0][0].raw)
        )
    );
    let outside: Vec<&String> = session
        .sent
        .iter()
        .filter(|c| outside_the_allowlist(c))
        .collect();
    assert!(
        outside.is_empty(),
        "sent {outside:?}, which neither the allowlist nor the session-step vocabulary passes"
    );
}

// ------------------------------------------- session-level: the networks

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

/// One network's devices (those in `only`, or all) collected whole through
/// `engine`, as a collection collects them: recognition, plan, contexts,
/// every step. What is given back: the commands each device was sent, and
/// the reply files (repository paths) its devices answered from.
async fn collect_network<S: CollectorSession>(
    mut engine: S,
    catalogs: &[Catalog],
    net: &Network,
    scenario: Option<&Scenario>,
    only: Option<&BTreeSet<String>>,
) -> (BTreeMap<String, Vec<String>>, BTreeSet<String>) {
    let sim = Simulator::start(net, scenario, 0).await.unwrap();
    for d in net
        .devices
        .iter()
        .filter(|d| only.is_none_or(|o| o.contains(&d.spec.name)))
    {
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
        collect_device(&mut engine, catalogs, &target, &auth, &options(), &Quiet).await;
    }
    engine.quit().await;
    let mut sent: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut read = BTreeSet::new();
    let mut files: BTreeMap<String, BTreeMap<String, PathBuf>> = BTreeMap::new();
    for a in sim.asked() {
        if let Some(key) = &a.reply {
            let of_device = files
                .entry(a.device.clone())
                .or_insert_with(|| net.reply_files(&a.device));
            if let Some(f) = of_device.get(key) {
                read.insert(rel(f));
            }
        }
        sent.entry(a.device).or_default().push(a.command);
    }
    (sent, read)
}

/// The commands in `sent` that neither the allowlist nor the session-step
/// vocabulary passes, each with the device it was sent to.
fn sent_outside_the_allowlist(what: &str, sent: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    sent.iter()
        .flat_map(|(device, commands)| {
            commands
                .iter()
                .filter(|c| outside_the_allowlist(c))
                .map(move |c| format!("[{what}] {device} was sent {c:?}"))
        })
        .collect()
}

/// Every simulated network, every device paging as its platform does,
/// collected whole through the session engine: every command a device was
/// sent passes the allowlist or the session vocabulary.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_simulated_network_is_collected_with_nothing_outside_the_allowlist() {
    let catalogs = catalogs();
    let rust = RustStart::new(templates_dir());
    let mut outside = Vec::new();
    let (mut devices, mut commands) = (0usize, 0usize);
    for path in networks() {
        let net = Network::load(&path).unwrap().paging_on();
        let (sent, _) =
            collect_network(rust.start().await.unwrap(), &catalogs, &net, None, None).await;
        devices += sent.len();
        commands += sent.values().map(Vec::len).sum::<usize>();
        outside.extend(sent_outside_the_allowlist(
            &format!("simulated network {}", net.spec.name),
            &sent,
        ));
    }
    eprintln!("{commands} commands sent to {devices} simulated devices");
    assert!(
        devices >= 30 && commands > devices,
        "only {commands} commands to {devices} devices"
    );
    assert!(
        outside.is_empty(),
        "commands sent that neither the allowlist nor the session-step vocabulary passes:\n{}",
        outside.join("\n")
    );
}

/// Every fault scenario of every simulated network, laid over it with the
/// pager on: each device a scenario changes (a reply edited or removed, the
/// device down, its login refused) is collected through the session engine,
/// and whatever it was sent passes the allowlist or the session vocabulary.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_fault_scenario_is_collected_with_nothing_outside_the_allowlist() {
    let catalogs = catalogs();
    let rust = RustStart::new(templates_dir());
    let mut outside = Vec::new();
    let mut scenarios = 0;
    for path in networks() {
        let healthy = Network::load(&path).unwrap();
        for scenario in healthy.scenarios().unwrap() {
            scenarios += 1;
            // The simulator lays the scenario over the healthy network itself.
            let net = healthy.paging_on();
            let only: BTreeSet<String> = scenario
                .overrides
                .iter()
                .map(|o| o.device.clone())
                .collect();
            let (sent, _) = collect_network(
                rust.start().await.unwrap(),
                &catalogs,
                &net,
                Some(&scenario),
                Some(&only),
            )
            .await;
            outside.extend(sent_outside_the_allowlist(
                &format!("{}/scenarios/{}", healthy.spec.name, scenario.name),
                &sent,
            ));
        }
    }
    assert!(scenarios >= 30, "only {scenarios} scenarios");
    assert!(
        outside.is_empty(),
        "commands sent that neither the allowlist nor the session-step vocabulary passes:\n{}",
        outside.join("\n")
    );
}

// ------------------------------------------ reply-level: frozen answers

/// The first eight bytes of a text's SHA-256, in hex: enough to tell one
/// reply, or one set of rows, from another.
fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A value as one text, the same for any two values that compare equal:
/// an object's keys in order, and a zero written one way whatever its sign.
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        Value::Number(n) if n.is_f64() && n.as_f64() == Some(0.0) => out.push_str("0.0"),
        other => out.push_str(&other.to_string()),
    }
}

/// What a reader made of one reply, as it is written down: the status, the
/// error, how many rows, and a digest of them (none for no rows).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Answer {
    status: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    rows: usize,
    #[serde(default)]
    digest: String,
}

impl Answer {
    fn of(status: &str, error: &Option<String>, rows: &[Value]) -> Answer {
        let mut text = String::new();
        for row in rows {
            canonical(row, &mut text);
            text.push('\n');
        }
        Answer {
            status: status.to_string(),
            error: error.clone(),
            rows: rows.len(),
            digest: if rows.is_empty() {
                String::new()
            } else {
                digest(&text)
            },
        }
    }
}

fn frozen_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/frozen")
}

/// A fixture file as the frozen answers name it: its path in the
/// repository, with forward slashes.
fn named(path: &Path) -> String {
    rel(path).replace('\\', "/")
}

/// One line of `tests/frozen/replies.jsonl`: the Python reader's answer to
/// one lab or Diagnose reply under its catalog step's parser.
#[derive(Debug, Clone, Deserialize)]
struct FrozenReply {
    /// The reply's file.
    reply: String,
    parser: String,
    /// The digest of the reply's text when its answer was written down.
    raw: String,
    #[serde(flatten)]
    answer: Answer,
}

fn frozen_replies() -> BTreeMap<String, FrozenReply> {
    let text = std::fs::read_to_string(frozen_dir().join("replies.jsonl"))
        .expect("tests/frozen/replies.jsonl");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: FrozenReply = serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"));
            (f.reply.clone(), f)
        })
        .collect()
}

/// Whether a parser makes rows a reader other than Corelens's own wrote:
/// a template, or the platform's JSON or XML. Text, and a Corelens reader,
/// were always read by the same Rust code whichever engine carried them.
fn read_by_the_python_reader(parser: &str) -> bool {
    parser.starts_with("textfsm:") || parser == "json" || parser == "xml"
}

/// A lab or Diagnose reply read with no session, as a collection's reader
/// reads it under its catalog step's parser.
fn read_with_no_session(case: &ReplyCase, catalog: &Catalog, templates: &Templates) -> Answer {
    match case.step.parser.strip_prefix("textfsm:") {
        Some(t) => match templates.parse(t, &case.also, &case.raw) {
            Ok(rows) => Answer::of(
                "ok",
                &None,
                &rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
            ),
            Err(e) => Answer::of("parse_error", &Some(e), &[]),
        },
        None => {
            let mut step = case.step.clone();
            step.feeds.clear();
            let o =
                corelens_collect::reply::outcome_from_reply(&step, &case.raw, catalog, &options());
            Answer::of(&o.status, &o.error, &o.rows)
        }
    }
}

/// Every lab and Diagnose reply of every platform, read with no session
/// under its catalog step's parser: the status, the rows and the error are
/// the ones the Python reader gave for it. This covers the platforms the
/// simulator does not serve, whose replies cannot be put through a session
/// here. (The template captures are held to the `.yml` beside each by
/// `ntc_conformance.rs`.)
#[test]
fn every_lab_and_diagnose_reply_reads_as_the_python_reader_read_it() {
    let catalogs = catalogs();
    let templates = Templates::new(templates_dir());
    let frozen = frozen_replies();
    assert!(
        frozen.len() >= 100,
        "only {} answers written down",
        frozen.len()
    );
    let (cases, _) = all_reply_cases(&catalogs);
    let mut met = BTreeSet::new();
    let mut differences = Vec::new();
    let (mut compared, mut no_answer) = (0usize, 0usize);
    for case in cases.iter().filter(|c| c.set != "ntc-templates captures") {
        if !read_by_the_python_reader(&case.step.parser) {
            continue;
        }
        let catalog = catalogs.iter().find(|c| c.os == case.os).unwrap();
        let name = named(&case.file);
        let Some(f) = frozen.get(&name) else {
            no_answer += 1;
            continue;
        };
        if f.raw != digest(&case.raw) || f.parser != case.step.parser {
            // Not the reply, or not the reading, the answer was written
            // down for: it is left unmet and named below.
            continue;
        }
        met.insert(name.clone());
        compared += 1;
        let ours = read_with_no_session(case, catalog, &templates);
        if ours != f.answer {
            differences.push(format!(
                "[{} / {}] {name} `{}`: now {ours:?} / written down {:?}",
                case.set, case.os, case.step.cmd, f.answer
            ));
        }
    }
    eprintln!("{compared} lab and Diagnose replies held to the answer written down, {no_answer} with none");
    assert!(
        differences.is_empty(),
        "{} replies read differently:\n{}",
        differences.len(),
        differences.join("\n")
    );
    let unmet: Vec<&String> = frozen.keys().filter(|k| !met.contains(*k)).collect();
    assert!(
        unmet.is_empty(),
        "answers written down for replies that are gone, changed, or read by another parser now (such a reply loses its line in tests/frozen/replies.jsonl): {unmet:?}"
    );
}

// ------------------------------------------------- reply-level: JSON

/// A small deterministic generator: the same broken replies on every run.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n.max(1)
    }
}

/// `seed` broken in one to three places: a character dropped, one of
/// JSON's own characters (or a line end) put in, a stretch repeated.
fn broken(seed: &str, rng: &mut Lcg) -> String {
    const PIECES: [&str; 24] = [
        "{", "}", "[", "]", "\"", ",", ":", " ", "\n", "\\", "\\u", "\\ud800", "-", "0", "1", ".",
        "e", "E", "+", "NaN", "null", "tru", "\t", "1e999",
    ];
    let mut chars: Vec<char> = seed.chars().collect();
    for _ in 0..1 + rng.next(3) {
        let at = rng.next(chars.len() + 1);
        match rng.next(3) {
            0 if at < chars.len() => {
                chars.remove(at);
            }
            1 if at + 2 < chars.len() => {
                let len = 1 + rng.next(8).min(chars.len() - at - 1);
                let piece: Vec<char> = chars[at..at + len].to_vec();
                chars.splice(at..at, piece);
            }
            _ => {
                let piece: Vec<char> = PIECES[rng.next(PIECES.len())].chars().collect();
                chars.splice(at..at, piece);
            }
        }
    }
    chars.into_iter().collect()
}

/// How many ways each JSON reply is broken.
const BROKEN_EACH: usize = 40;

/// A JSON reply whole, then broken `BROKEN_EACH` ways. The ways depend on
/// the reply's own text and nothing else, so a reply added or changed
/// leaves every other reply's broken forms as they were.
fn whole_and_broken(seed: &str) -> Vec<String> {
    let mut rng = Lcg(u64::from_str_radix(&digest(seed), 16).unwrap());
    let mut out = vec![seed.to_string()];
    for _ in 0..BROKEN_EACH {
        out.push(broken(seed, &mut rng));
    }
    out
}

/// The depths around which nesting is read: the reader's own limit, and
/// where Python's scanner ran out of recursion.
const DEPTHS: [usize; 10] = [100, 101, 9990, 9991, 9992, 9993, 9994, 9995, 9996, 10000];

/// Replies nested `depth` deep: arrays, objects, the two mixed, each with
/// something wrong at the bottom.
fn nested_replies(depth: usize) -> Vec<String> {
    let a = format!("{}1,]{}", "[".repeat(depth), "]".repeat(depth - 1));
    let o = format!("{}1,}}{}", "{\"a\":".repeat(depth), "}".repeat(depth - 1));
    let m = format!(
        "{}1,]{}",
        "{\"a\":[".repeat(depth / 2),
        "]}".repeat(depth / 2 - 1) + "}"
    );
    let n = format!(
        "[{}1,}}{}]",
        "{\"a\":".repeat(depth - 1),
        "}".repeat(depth - 2)
    );
    let close = "]".repeat(depth);
    let open = "[".repeat(depth);
    vec![
        a,
        o,
        m,
        n,
        format!("{open}NaN{close}"),
        format!("{open}1.5{close}"),
        format!("{open}\"\\x\"{close}"),
        format!("{open}1 2{close}"),
        format!("{open}\"\\ud800\"{close}"),
        format!("{open},{close}"),
        format!("{open}\"s\" 1{close}"),
    ]
}

/// Every JSON reply the simulated networks hold, by its file.
fn json_seeds() -> Vec<(String, String)> {
    let mut files = Vec::new();
    files_under(&repo().join("crates/corelens-sim/networks"), &mut files);
    let mut seeds = Vec::new();
    for f in files
        .iter()
        .filter(|f| f.extension().is_some_and(|x| x == "txt"))
    {
        let text = read_text(f);
        let t = text.trim_start();
        if (t.starts_with('{') || t.starts_with('['))
            && serde_json::from_str::<Value>(&text).is_ok()
        {
            seeds.push((named(f), text));
        }
    }
    assert!(
        seeds.len() > 20,
        "only {} JSON replies in the simulated networks",
        seeds.len()
    );
    seeds
}

/// The step a JSON reply is read under.
fn json_step() -> Step {
    Step {
        id: "json".into(),
        cmd: "show json".into(),
        gate: "always".into(),
        because: Vec::new(),
        parser: "json".into(),
        feeds: Vec::new(),
        weight: corelens_catalog::Weight::Light,
        timeout: 30,
        verified: corelens_catalog::Verified::Docs,
        context: None,
        scope: None,
    }
}

/// `tests/frozen/json-whole-and-broken.txt`: the Python reader's answers,
/// in groups. A group opens with `seed <file> <digest of its text>` or
/// `depth <n>`; each line after it is the answer to the group's next reply.
fn frozen_json() -> BTreeMap<String, (String, Vec<Answer>)> {
    let text = std::fs::read_to_string(frozen_dir().join("json-whole-and-broken.txt"))
        .expect("tests/frozen/json-whole-and-broken.txt");
    let mut out: BTreeMap<String, (String, Vec<Answer>)> = BTreeMap::new();
    let mut group: Option<String> = None;
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        if l.starts_with("seed ") || l.starts_with("depth ") {
            let mut words = l.split(' ');
            let key = format!("{} {}", words.next().unwrap(), words.next().unwrap());
            out.insert(
                key.clone(),
                (words.next().unwrap_or("").to_string(), Vec::new()),
            );
            group = Some(key);
        } else {
            let answer: Answer = serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"));
            out.get_mut(group.as_ref().expect("an answer inside a group"))
                .unwrap()
                .1
                .push(answer);
        }
    }
    out
}

/// JSON replies read as the Python reader read them: every JSON reply the
/// simulated networks hold, each broken a few dozen ways, and nesting at
/// and around the depth where Python's scanner ran out of recursion, for
/// arrays, objects and the two mixed. The value, or the error to the word
/// and the line, is the one written down.
#[test]
fn json_replies_whole_and_broken_read_as_the_python_reader_read_them() {
    let catalogs = catalogs();
    let nxos = catalogs.iter().find(|c| c.os == "cisco_nxos").unwrap();
    let step = json_step();
    let frozen = frozen_json();
    let mut groups: Vec<(String, Option<String>, Vec<String>)> = json_seeds()
        .into_iter()
        .map(|(name, text)| {
            (
                format!("seed {name}"),
                Some(digest(&text)),
                whole_and_broken(&text),
            )
        })
        .collect();
    groups.extend(
        DEPTHS
            .iter()
            .map(|d| (format!("depth {d}"), None, nested_replies(*d))),
    );
    let mut met = BTreeSet::new();
    let mut differences = Vec::new();
    let (mut compared, mut no_answer) = (0usize, 0usize);
    for (key, text_digest, replies) in &groups {
        let answers = match frozen.get(key) {
            // The reply itself, as it was when its answers were written down.
            Some((d, answers)) if text_digest.as_ref().is_none_or(|t| t == d) => answers,
            // A reply changed since: its group is left unmet and named below.
            Some(_) => continue,
            None if key.starts_with("depth ") => {
                differences.push(format!("[JSON] {key}: no answers are written down for it"));
                continue;
            }
            None => {
                no_answer += 1;
                continue;
            }
        };
        met.insert(key.clone());
        if answers.len() != replies.len() {
            differences.push(format!(
                "[JSON] {key}: {} answers written down for {} replies",
                answers.len(),
                replies.len()
            ));
            continue;
        }
        for (i, (raw, written)) in replies.iter().zip(answers).enumerate() {
            if corelens_collect::reply::refused(nxos, raw) {
                continue;
            }
            compared += 1;
            let r = corelens_collect::reply::outcome_from_reply(&step, raw, nxos, &options());
            let ours = Answer::of(&r.status, &r.error, &r.rows);
            if ours != *written {
                let shown: String = raw.chars().take(160).collect();
                differences.push(format!(
                    "[JSON] {key}, reply {i} {shown:?}: now {ours:?} / written down {written:?}"
                ));
            }
        }
    }
    eprintln!("{compared} JSON replies held to the answer written down; {no_answer} simulated replies with none");
    assert!(
        compared > 20 * BROKEN_EACH,
        "only {compared} replies compared"
    );
    assert!(
        differences.is_empty(),
        "{} JSON replies read differently:\n{}",
        differences.len(),
        differences.join("\n")
    );
    let unmet: Vec<&String> = frozen.keys().filter(|k| !met.contains(*k)).collect();
    assert!(
        unmet.is_empty(),
        "answers written down for JSON replies that are gone or changed (such a reply loses its group in tests/frozen/json-whole-and-broken.txt): {unmet:?}"
    );
}

// ------------------------------------------------------------ inventory

/// How the suite treats a fixture file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Treated {
    /// Served by a simulated device and run through a session.
    Session(String),
    /// Read with no session (no simulated platform), or held to its own
    /// expected rows.
    Reply(String),
    /// Cannot be run by the session engine, and why.
    NotRun(String),
}

/// Every simulated network's reply files (repository paths) a collection
/// asks for: each healthy network collected whole, pager on, through the
/// session engine, and every reply its devices answered from.
async fn replies_a_collection_reads(catalogs: &[Catalog]) -> BTreeSet<String> {
    let rust = RustStart::new(templates_dir());
    let mut out = BTreeSet::new();
    for path in networks() {
        let net = Network::load(&path).unwrap().paging_on();
        let (_, read) =
            collect_network(rust.start().await.unwrap(), catalogs, &net, None, None).await;
        out.extend(read);
    }
    out
}

/// Every fixture file, and how the suite treats it. `read` is every
/// simulated network reply a collection asks for
/// ([`replies_a_collection_reads`]).
fn inventory(catalogs: &[Catalog], read: &BTreeSet<String>) -> BTreeMap<String, Treated> {
    let mut out: BTreeMap<String, Treated> = BTreeMap::new();
    let (cases, not_run) = all_reply_cases(catalogs);
    // Every ntc capture is held to its expected rows; those a served catalog reads are also run in a session.
    let mut raws = Vec::new();
    files_under(&repo().join("resources/templates/tests"), &mut raws);
    for f in raws {
        let what = match f.extension().and_then(|x| x.to_str()) {
            Some("raw") => Treated::Reply("ntc-templates capture, held to the rows in the .yml beside it (ntc_conformance.rs)".into()),
            Some("yml") => Treated::NotRun("ntc-templates' expected rows for a capture, not a reply (held by ntc_conformance.rs)".into()),
            _ => Treated::NotRun("not a reply".into()),
        };
        out.insert(rel(&f), what);
    }
    for c in &cases {
        let what = match platform_of(&c.os) {
            Some(p) => Treated::Session(format!(
                "{} under {} on a simulated {}",
                c.set,
                c.os,
                platform_name(p)
            )),
            None => Treated::Reply(format!(
                "{} under {}: no simulated platform for it",
                c.set, c.os
            )),
        };
        let key = rel(&c.file);
        if !matches!(out.get(&key), Some(Treated::Session(_))) {
            out.insert(key, what);
        }
    }
    for (f, why) in not_run {
        out.insert(rel(&f), Treated::NotRun(why));
    }
    out.insert(
        "crates/corelens-discover/fixtures/aoscx/ssh_login.txt".into(),
        Treated::Session("lab capture: the AOS-CX login banner on a simulated aoscx".into()),
    );
    let mut lab = Vec::new();
    files_under(&repo().join("crates/corelens-discover/fixtures"), &mut lab);
    files_under(&repo().join("resources/diagnose/fixtures"), &mut lab);
    for f in lab
        .into_iter()
        .filter(|f| f.extension().is_some_and(|x| x == "md"))
    {
        out.insert(rel(&f), Treated::NotRun("a README".into()));
    }
    let mut nets = Vec::new();
    files_under(&repo().join("crates/corelens-sim/networks"), &mut nets);
    for f in nets {
        let r = rel(&f);
        let what = if r.contains("/scenarios/") {
            Treated::Session("fault scenario, each device it changes collected".into())
        } else if r.contains("/effects/") {
            Treated::NotRun(
                "what a configuration change does to the network; a collection never configures"
                    .into(),
            )
        } else if r.ends_with(".md") {
            Treated::NotRun("a README".into())
        } else if r.ends_with("/network.yaml") {
            Treated::Session(
                "a simulated network's description, each of its devices collected".into(),
            )
        } else if r.ends_with("/truth.yaml") {
            Treated::NotRun(
                "the network's true cabling, which discovery is scored against; not a reply".into(),
            )
        } else if read.contains(&r) {
            Treated::Session("simulated network reply, read by a collection".into())
        } else {
            Treated::NotRun("simulated network reply no collection asks for: read by Diagnose's playbooks (through corelens_discover::ssh, not the session engine), or by a command its catalog's gates leave out on that device".into())
        };
        out.insert(r, what);
    }
    let mut others = Vec::new();
    for (dir, why) in [
        ("src-tauri/src/mcp/fixtures", "OpenWrt replies written from documentation for the AI's tools; no catalog has an OpenWrt session, so the session engine never opens one"),
        ("crates/corelens-sim/tests/fixtures", "FortiOS REST API replies; the REST collector carries them, never the session engine"),
        ("crates/corelens-probe/fixtures", "network probe packets and certificates; no session"),
        ("crates/corelens-path/fixtures", "path outcomes, not device replies"),
        ("crates/corelens-diagnose/fixtures", "Diagnose complaints, not device replies"),
        ("src-tauri/fixtures", "IPC, workbook, drawing and AI-agreement inputs; not device replies"),
        ("src/lib/fixtures", "the page's copy of a collection's view as the topology builder gives it; not device replies"),
        ("resources/diagnose/fixtures/meraki", "the Meraki Dashboard API's answers for its Diagnose playbook; not device replies, tested by the playbook tests"),
        ("resources/diagnose/fixtures/cisco_fmc", "a Firewall Management Center's API answers for its Diagnose playbook; not device replies, tested by the playbook tests"),
        ("resources/diagnose/fixtures/fortinet_fortiap", "a FortiGate's controller replies cut to one access point for its Diagnose playbook; tested by the playbook tests"),
        ("resources/diagnose/fixtures/fortinet_fortiswitch", "a FortiGate's switch-controller replies cut to one switch for its Diagnose playbook; tested by the playbook tests"),
        ("resources/diagnose/fixtures/cisco_9800_ap", "a Catalyst 9800 controller's replies about one access point, cut to that access point for its Diagnose playbook; tested by the playbook tests"),
        ("resources/diagnose/fixtures/cisco_aireos_ap", "an AireOS controller's replies about one access point, cut to that access point for its Diagnose playbook; tested by the playbook tests"),
        ("resources/diagnose/fixtures/snmp", "SNMP values for the SNMP Diagnose playbook, not CLI replies; tested by the playbook tests"),
        ("resources/diagnose/fixtures/cisco_ise", "ISE's API answers for its Diagnose playbook; not device replies, tested by the playbook tests"),
    ] {
        files_under(&repo().join(dir), &mut others);
        for f in others.drain(..) {
            out.insert(rel(&f), Treated::NotRun(why.into()));
        }
    }
    out
}

/// Every fixture file the repository holds for devices is run by the
/// suite, or listed with why it cannot be: none is passed over in silence.
/// Prints the inventory.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_fixture_is_accounted_for() {
    let catalogs = catalogs();
    let read = replies_a_collection_reads(&catalogs).await;
    let inv = inventory(&catalogs, &read);
    let mut counts: BTreeMap<(u8, String), usize> = BTreeMap::new();
    for t in inv.values() {
        let key = match t {
            Treated::Session(w) => (0, format!("session: {w}")),
            Treated::Reply(w) => (1, format!("reply: {w}")),
            Treated::NotRun(w) => (2, format!("not run: {w}")),
        };
        *counts.entry(key).or_default() += 1;
    }
    eprintln!(
        "{}",
        counts
            .iter()
            .map(|((_, k), n)| format!("{n:>5}  {k}"))
            .collect::<Vec<_>>()
            .join("\n")
    );

    // The places fixtures live: every file under them is in the inventory.
    let mut every = Vec::new();
    for dir in [
        "resources/templates/tests",
        "crates/corelens-discover/fixtures",
        "resources/diagnose/fixtures",
        "crates/corelens-sim/networks",
        "src-tauri/src/mcp/fixtures",
        "crates/corelens-sim/tests/fixtures",
        "crates/corelens-probe/fixtures",
        "crates/corelens-path/fixtures",
        "crates/corelens-diagnose/fixtures",
        "src-tauri/fixtures",
        "src/lib/fixtures",
    ] {
        files_under(&repo().join(dir), &mut every);
    }
    let missing: Vec<String> = every
        .iter()
        .map(|f| rel(f))
        .filter(|f| !inv.contains_key(f))
        .collect();
    assert!(
        missing.is_empty(),
        "fixtures the suite neither runs nor lists with a reason: {missing:?}"
    );

    // And no other fixture folder has appeared that the suite does not know.
    let known: BTreeSet<&str> = [
        "crates/corelens-discover/fixtures",
        "resources/diagnose/fixtures",
        "src-tauri/src/mcp/fixtures",
        "crates/corelens-sim/tests/fixtures",
        "crates/corelens-probe/fixtures",
        "crates/corelens-path/fixtures",
        "crates/corelens-diagnose/fixtures",
        "src-tauri/fixtures",
        "src/lib/fixtures",
    ]
    .into_iter()
    .collect();
    let mut found = Vec::new();
    fixture_dirs(&repo(), &mut found);
    let unknown: Vec<String> = found
        .iter()
        .map(|d| rel(d))
        .filter(|d| !known.contains(d.as_str()))
        .collect();
    assert!(
        unknown.is_empty(),
        "a fixture folder the session conformance inventory does not know: {unknown:?}"
    );

    // A simulated network's reply counts as run in a session only where a
    // collection was answered from it.
    for (f, t) in &inv {
        if f.starts_with("crates/corelens-sim/networks/")
            && !f.contains("/scenarios/")
            && !f.ends_with("/network.yaml")
            && matches!(t, Treated::Session(_))
        {
            assert!(
                read.contains(f),
                "{f} is counted as read in a session, and no collection asked for it"
            );
        }
    }
    // Every served catalog's reply fixtures are run in a session.
    let session = inv
        .values()
        .filter(|t| matches!(t, Treated::Session(_)))
        .count();
    assert!(
        session > 300,
        "only {session} fixtures run through a session"
    );
}

/// Folders named `fixtures` (outside vendored code, the build and the
/// packages), where device replies might be kept.
fn fixture_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if !p.is_dir()
            || name.starts_with('.')
            || [
                "node_modules",
                "dist",
                "target",
                "vendor",
                "templates",
                "licenses",
            ]
            .contains(&name.as_str())
            || p.is_symlink()
        {
            continue;
        }
        if name == "fixtures" {
            out.push(p.clone());
        }
        fixture_dirs(&p, out);
    }
}

// ------------------------------------------------------------ freezing
