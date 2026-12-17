//! Session conformance: every fixture in the repository that a session
//! engine can be run against, run through both engines — the Python
//! sidecar as the app ships it, and the Rust session engine that
//! `CORELENS_SESSION_ENGINE=rust` chooses — and compared exactly.
//!
//! What is compared, per fixture: the commands each device was sent, in
//! order, from the session's first step to its close (and that every one
//! of them passed the read-only allowlist or the session-step
//! vocabulary); each command's reply text after the pager, the echo and
//! the prompt were handled; its rows after the collector settled them as a
//! collection does; its status (a refusal is `unsupported`) and its error;
//! and how the session opened and closed. A difference fails with the
//! fixture, the device, the command and the first line that differs. One
//! difference is the engines' by design and is not one: lines inside a
//! reply shaped like the session's prompt, which the sidecar takes out (as
//! scrapli does) and the Rust engine keeps.
//!
//! The fixtures, and which are real:
//! - `captured`: replies taken from devices. ntc-templates' test captures
//!   (`resources/templates/tests`, contributed from real devices, vendored)
//!   and the operator's reduced lab captures (`crates/corelens-discover/fixtures`:
//!   FortiOS 7.6 layouts, Cumulus 5.18, an AOS-CX login). Each reply is
//!   served by a simulated device of its platform, paging on, so the
//!   session around it is simulated; the text inside is captured.
//! - `written`: replies written from documentation, never from a device
//!   (`resources/diagnose/fixtures`, the simulated networks under
//!   `crates/corelens-sim/networks`).
//!
//! The suite needs the development sidecar (`sidecar/.venv`, or
//! `CORELENS_SIDECAR_PYTHON`): without it a comparison cannot be made, and
//! the tests that compare fail rather than pass on one engine. They are
//! `#[ignore]`d for that reason and run by `scripts/session-conformance.sh`
//! (and the nightly run). `every_fixture_is_accounted_for` needs nothing
//! and always runs: it lists every fixture file, and fails on one that no
//! part of the suite runs and that is not listed with the reason it
//! cannot be run.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use corelens_catalog::textfsm::{also_from_index, Engine as Templates};
use corelens_catalog::{load_dir, verdict, Catalog, Command, Step};
use corelens_collect::reply::step_of;
use corelens_collect::run::{
    collect_device, settle, sidecar_parser, CommandOutcome, DeviceRun, Quiet, RunOptions, Target,
};
use corelens_collect::rust_session::wire::SessionStep;
use corelens_collect::rust_session::{prompt_pattern, text, Patterns, RustStart};
use corelens_collect::session::{guarded_run, CollectorSession, StartSession};
use corelens_collect::sidecar::{Auth, Reply, Sidecar, SidecarLocation};
use corelens_sim::network::{slug, Device, DeviceSpec, Login, NetworkSpec};
use corelens_sim::{Network, Platform, Scenario, Simulator};
use serde_json::Value;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates_dir() -> PathBuf {
    repo().join("resources/templates/ntc")
}

/// The development sidecar. A comparison without it is no comparison, so
/// its absence fails the test that needed it.
fn sidecar() -> SidecarLocation {
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo().join("sidecar"));
        return SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates_dir(),
        };
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    assert!(venv.exists(), "session conformance compares against the Python sidecar: create sidecar/.venv (sidecar/README.md) or set CORELENS_SIDECAR_PYTHON");
    SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates_dir(),
    }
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
        "esxi" => Platform::Esxi,
        "hosts" => Platform::Linux,
        "windows" => Platform::Windows,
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
        Platform::Esxi => "esxi",
        Platform::Linux => "linux",
        Platform::Windows => "windows",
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

// --------------------------------------------------------- comparison

/// The first line at which two texts differ, for the failure message.
fn first_line(rust: &str, sidecar: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) =
        (rust.split('\n').collect(), sidecar.split('\n').collect());
    for i in 0..a.len().max(b.len()) {
        if a.get(i) != b.get(i) {
            return format!(
                "line {}: rust {:?} | sidecar {:?}",
                i + 1,
                a.get(i),
                b.get(i)
            );
        }
    }
    "the same lines, other bytes".into()
}

fn rows_text(rows: &[Value]) -> String {
    rows.iter()
        .map(|r| r.to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every difference between two outcomes of one command, each naming the
/// first line that differs.
fn outcome_differences(rust: &CommandOutcome, sidecar: &CommandOutcome) -> Vec<String> {
    let mut out = Vec::new();
    if rust.status != sidecar.status {
        out.push(format!(
            "status: rust {:?} | sidecar {:?}",
            rust.status, sidecar.status
        ));
    }
    if rust.error != sidecar.error {
        out.push(format!(
            "error: rust {:?} | sidecar {:?}",
            rust.error, sidecar.error
        ));
    }
    if rust.raw != sidecar.raw {
        out.push(format!(
            "reply text, {}",
            first_line(&rust.raw, &sidecar.raw)
        ));
    }
    if rust.rows != sidecar.rows {
        out.push(format!(
            "rows ({} vs {}), {}",
            rust.rows.len(),
            sidecar.rows.len(),
            first_line(&rows_text(&rust.rows), &rows_text(&sidecar.rows))
        ));
    }
    out
}

/// What the Rust engine adds to an open's reply and the sidecar cannot
/// say: the SSH algorithms it negotiated, which the run's log names (the
/// older-SSH profile is shown and logged). Nothing is read from them.
const RUST_ONLY: [&str; 2] = ["ssh_algorithms", "ssh_older_algorithms"];

/// A reply as the comparison sees it: what is not timing, nor one of
/// `RUST_ONLY`.
fn reply_shape(r: &Reply) -> String {
    let extra: BTreeMap<&String, &Value> = r
        .extra
        .iter()
        .filter(|(k, _)| k.as_str() != "duration_ms" && !RUST_ONLY.contains(&k.as_str()))
        .collect();
    format!(
        "status={} error={:?} rows={} raw={:?} extra={}",
        r.status,
        r.error,
        rows_text(&r.rows),
        r.raw,
        serde_json::to_string(&extra).unwrap()
    )
}

/// A command the device was sent that neither the read-only allowlist nor
/// the session-step vocabulary passes.
fn outside_the_allowlist(command: &str) -> bool {
    !verdict(command).is_ok() && SessionStep::new(command).is_err()
}

/// What one engine did with one device: how it opened, each command's
/// outcome, how it closed, every command the device was sent.
#[derive(Default)]
struct Session {
    opened: String,
    outcomes: Vec<(String, CommandOutcome)>,
    closed: String,
    sent: Vec<String>,
}

/// One table row of the agreement table.
#[derive(Default)]
struct Tally {
    fixtures: BTreeSet<String>,
    differing: BTreeSet<String>,
    commands: usize,
}

fn report(table: &BTreeMap<String, Tally>, differences: &[String]) {
    let mut lines = vec![format!(
        "{:<44} {:>8} {:>9} {:>8} {:>8}",
        "fixture set", "fixtures", "commands", "agree", "differ"
    )];
    for (set, t) in table {
        lines.push(format!(
            "{:<44} {:>8} {:>9} {:>8} {:>8}",
            set,
            t.fixtures.len(),
            t.commands,
            t.fixtures.len() - t.differing.len(),
            t.differing.len()
        ));
    }
    eprintln!("{}", lines.join("\n"));
    assert!(
        differences.is_empty(),
        "{} differences between the Rust session engine and the sidecar:\n{}",
        differences.len(),
        differences.join("\n")
    );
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
                let parser = sidecar_parser(&case.step, catalog, &options);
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
                        settle(&mut o, &case.step, catalog, &case.also, &options);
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
            s.closed = match engine.close("c").await {
                Ok(r) => reply_shape(&r),
                Err(e) => format!("engine error: {e}"),
            };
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

/// Compares one device's two sessions; every difference is pushed.
fn compare_sessions(
    set: &str,
    fixture_of: impl Fn(usize) -> String,
    device: &str,
    rust: &Session,
    sidecar: &Session,
    differences: &mut Vec<String>,
    tally: &mut Tally,
) {
    let whole = usize::MAX;
    let mut found: Vec<(usize, String)> = Vec::new();
    if rust.opened != sidecar.opened {
        found.push((
            whole,
            format!("open: rust {} | sidecar {}", rust.opened, sidecar.opened),
        ));
    }
    if rust.outcomes.len() != sidecar.outcomes.len() {
        found.push((
            whole,
            format!(
                "rust answered {} commands, the sidecar {}",
                rust.outcomes.len(),
                sidecar.outcomes.len()
            ),
        ));
    }
    for (i, ((cmd, r), (_, s))) in rust.outcomes.iter().zip(&sidecar.outcomes).enumerate() {
        tally.commands += 1;
        for d in outcome_differences(r, s) {
            found.push((i, format!("`{cmd}`: {d}")));
        }
    }
    if rust.closed != sidecar.closed {
        found.push((
            whole,
            format!("close: rust {} | sidecar {}", rust.closed, sidecar.closed),
        ));
    }
    if rust.sent != sidecar.sent {
        found.push((
            whole,
            format!(
                "commands sent, {}",
                first_line(&rust.sent.join("\n"), &sidecar.sent.join("\n"))
            ),
        ));
    }
    for (engine, sent) in [("rust", &rust.sent), ("sidecar", &sidecar.sent)] {
        for c in sent.iter().filter(|c| outside_the_allowlist(c)) {
            found.push((whole, format!("{engine} sent {c:?}, which neither the allowlist nor the session-step vocabulary passes")));
        }
    }
    for (i, what) in found {
        let fixture = fixture_of(i);
        tally.differing.insert(fixture.clone());
        differences.push(format!("[{set}] {fixture} on {device}: {what}"));
    }
}

/// Every captured and written reply whose catalog the simulator can serve,
/// served by a simulated device of its platform with the pager on, read
/// through both engines.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "session conformance: needs the development sidecar; run scripts/session-conformance.sh"]
async fn every_served_reply_reads_alike_through_both_engines() {
    let location = sidecar();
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
    let mut table: BTreeMap<String, Tally> = BTreeMap::new();
    let mut differences = Vec::new();
    let (mut served_whole, mut not_whole, mut cases_in) = (0usize, Vec::new(), 0usize);
    for (subnet, ((set, os), cases)) in by_set_and_os.iter().enumerate() {
        let catalog = catalogs.iter().find(|c| &c.os == os).unwrap();
        let platform = platform_of(os).unwrap();
        let (net, per_device) = rig(os, platform, cases, 10 + subnet as u8);
        let by_rust = serve(rust.start().await.unwrap(), catalog, &net, &per_device).await;
        let by_sidecar = serve(
            Sidecar::spawn(&location).await.expect("the sidecar starts"),
            catalog,
            &net,
            &per_device,
        )
        .await;
        let label = format!("{set} / {os} (simulated {})", platform_name(platform));
        let tally = table.entry(label.clone()).or_default();
        for (i, d) in net.devices.iter().enumerate() {
            tally
                .fixtures
                .extend(per_device[i].iter().map(|c| rel(&c.file)));
            let fixture_of = |k: usize| {
                per_device[i]
                    .get(k)
                    .map(|c| rel(&c.file))
                    .unwrap_or_else(|| {
                        format!("{} fixtures of {}", per_device[i].len(), d.spec.name)
                    })
            };
            compare_sessions(
                &label,
                fixture_of,
                &d.spec.name,
                &by_rust[i],
                &by_sidecar[i],
                &mut differences,
                tally,
            );
            // The comparison means something only if the device served the
            // fixture: the text read is the fixture's, line for line.
            for (case, (_, outcome)) in per_device[i].iter().zip(&by_rust[i].outcomes) {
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
            // A fixture no engine was asked for (a session neither opened,
            // or one that ended early) is not served either, however alike
            // the two engines failed.
            not_whole.extend(unserved(&per_device[i], &by_rust[i], &by_sidecar[i]));
            cases_in += per_device[i].len();
        }
    }
    eprintln!("{served_whole} fixtures read back whole through the Rust session");
    assert!(not_whole.is_empty(), "fixtures the simulated device did not serve whole, so the comparison says nothing of them:\n{}", not_whole.join("\n"));
    assert_eq!(
        served_whole, cases_in,
        "fixtures served whole, of those laid over the simulated devices"
    );
    report(&table, &differences);
}

/// The fixtures laid over one device that an engine never read back:
/// each one past the outcomes it answered, with how its session opened.
fn unserved(cases: &[ReplyCase], rust: &Session, sidecar: &Session) -> Vec<String> {
    let mut out = Vec::new();
    for (engine, s) in [("rust", rust), ("sidecar", sidecar)] {
        for case in cases.iter().skip(s.outcomes.len()) {
            out.push(format!(
                "{} `{}`: never read through the {engine} engine (opened: {})",
                rel(&case.file),
                case.step.cmd,
                s.opened
            ));
        }
    }
    out
}

/// Two engines that fail to open a device alike still leave its fixtures
/// unserved: the comparison says nothing of them, and the run fails.
#[test]
fn a_device_neither_engine_opened_leaves_its_fixtures_unserved() {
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
    let mut differences = Vec::new();
    compare_sessions(
        "test",
        |_| "f".into(),
        "D",
        &failed,
        &failed,
        &mut differences,
        &mut Tally::default(),
    );
    assert!(
        differences.is_empty(),
        "alike failures are no difference between the engines"
    );
    let left = unserved(std::slice::from_ref(&case), &failed, &failed);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(
        left.iter()
            .all(|l| l.contains("never read") && l.contains("status=auth")),
        "{left:?}"
    );
    let read = Session {
        opened: "status=ok".into(),
        outcomes: vec![("show version".into(), CommandOutcome::default())],
        ..Default::default()
    };
    assert!(unserved(std::slice::from_ref(&case), &read, &read).is_empty());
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
/// session opened past it by both engines alike. The switch around the
/// banner is simulated from documentation; the banner text is captured.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "session conformance: needs the development sidecar; run scripts/session-conformance.sh"]
async fn the_aoscx_login_banner_is_read_past_alike_by_both_engines() {
    let location = sidecar();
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
        replies: [(slug("show system"), system)].into_iter().collect(),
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
        raw: String::new(),
    };
    let per_device = vec![vec![case]];
    let by_rust = serve(
        RustStart::new(templates_dir()).start().await.unwrap(),
        catalog,
        &net,
        &per_device,
    )
    .await;
    let by_sidecar = serve(
        Sidecar::spawn(&location).await.expect("the sidecar starts"),
        catalog,
        &net,
        &per_device,
    )
    .await;
    assert!(
        by_rust[0].opened.starts_with("status=ok"),
        "the Rust engine did not open past the banner: {}",
        by_rust[0].opened
    );
    let mut table: BTreeMap<String, Tally> = BTreeMap::new();
    let mut differences = Vec::new();
    let tally = table
        .entry("lab captures / aoscx login banner (simulated aoscx)".into())
        .or_default();
    tally.fixtures.insert(rel(&file));
    compare_sessions(
        "aoscx login",
        |_| rel(&file),
        "AOSCX-LOGIN",
        &by_rust[0],
        &by_sidecar[0],
        &mut differences,
        tally,
    );
    report(&table, &differences);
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
/// every step. With the commands each device was sent.
async fn collect_network<S: CollectorSession>(
    mut engine: S,
    catalogs: &[Catalog],
    net: &Network,
    scenario: Option<&Scenario>,
    only: Option<&BTreeSet<String>>,
) -> (BTreeMap<String, DeviceRun>, BTreeMap<String, Vec<String>>) {
    let sim = Simulator::start(net, scenario, 0).await.unwrap();
    let mut runs = BTreeMap::new();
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
        runs.insert(
            d.spec.name.clone(),
            collect_device(&mut engine, catalogs, &target, &auth, &options(), &Quiet).await,
        );
    }
    engine.quit().await;
    let mut sent: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for a in sim.asked() {
        sent.entry(a.device).or_default().push(a.command);
    }
    (runs, sent)
}

/// Every difference between one device's two collections.
/// The Rust engine's outcome as the comparison sees it: where its text
/// differs from the sidecar's only in lines shaped like the session's
/// prompt (which scrapli takes out of a reply wherever they are, and the
/// Rust engine, knowing the prompt it saw, only at the end), the sidecar's
/// text. Any other difference stands.
fn as_compared(
    catalogs: &[Catalog],
    run: &DeviceRun,
    rust: &CommandOutcome,
    sidecar: &CommandOutcome,
) -> CommandOutcome {
    let prompt = run.os.as_deref().and_then(|os| {
        let catalog = catalogs
            .iter()
            .find(|c| c.os == os || c.session.variants.iter().any(|v| v.os == os))?;
        let (_, spec) = catalog.session_spec_as(os);
        Patterns::default().get("mi", &prompt_pattern(&spec)).ok()
    });
    let mut out = rust.clone();
    if prompt.is_some_and(|p| text::same_but_for_prompt_lines(&rust.raw, &sidecar.raw, &p)) {
        out.raw = sidecar.raw.clone();
    }
    out
}

fn run_differences(
    catalogs: &[Catalog],
    r: &DeviceRun,
    s: &DeviceRun,
    rust_sent: &[String],
    sidecar_sent: &[String],
    tally: &mut Tally,
) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if (&r.failure, &r.os, &r.identified_by, &r.prompt)
        != (&s.failure, &s.os, &s.identified_by, &s.prompt)
    {
        found.push(format!(
            "recognised or failed differently: rust {:?} | sidecar {:?}",
            (&r.failure, &r.os, &r.identified_by, &r.prompt),
            (&s.failure, &s.os, &s.identified_by, &s.prompt)
        ));
    }
    if (&r.contexts, &r.context_kind) != (&s.contexts, &s.context_kind) {
        found.push(format!(
            "contexts: rust {:?} | sidecar {:?}",
            (&r.contexts, &r.context_kind),
            (&s.contexts, &s.context_kind)
        ));
    }
    let steps = |run: &DeviceRun| {
        run.results
            .iter()
            .map(|x| {
                format!(
                    "{} [{}]",
                    x.step.cmd,
                    x.step
                        .context
                        .as_ref()
                        .map(|(k, n)| format!("{k} {n}"))
                        .unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
    };
    if steps(r) != steps(s) {
        found.push(format!(
            "steps, {}",
            first_line(&steps(r).join("\n"), &steps(s).join("\n"))
        ));
    }
    for (x, y) in r.results.iter().zip(&s.results) {
        tally.commands += 1;
        let rust = as_compared(catalogs, r, &x.outcome, &y.outcome);
        for d in outcome_differences(&rust, &y.outcome) {
            found.push(format!("`{}`: {d}", y.step.cmd));
        }
    }
    if rust_sent != sidecar_sent {
        found.push(format!(
            "commands sent, {}",
            first_line(&rust_sent.join("\n"), &sidecar_sent.join("\n"))
        ));
    }
    for (engine, sent) in [("rust", rust_sent), ("sidecar", sidecar_sent)] {
        for c in sent.iter().filter(|c| outside_the_allowlist(c)) {
            found.push(format!("{engine} sent {c:?}, which neither the allowlist nor the session-step vocabulary passes"));
        }
    }
    found
}

/// Collects `net` (or its devices in `only`) through both engines and
/// compares each device.
#[allow(clippy::too_many_arguments)] // the network, what to lay over it, and where the findings go
async fn compare_network(
    location: &SidecarLocation,
    catalogs: &[Catalog],
    net: &Network,
    scenario: Option<&Scenario>,
    only: Option<&BTreeSet<String>>,
    set: &str,
    fixture_of: impl Fn(&Device) -> String,
    table: &mut BTreeMap<String, Tally>,
    differences: &mut Vec<String>,
) {
    let rust = RustStart::new(templates_dir());
    let (by_rust, rust_sent) =
        collect_network(rust.start().await.unwrap(), catalogs, net, scenario, only).await;
    let (by_sidecar, sidecar_sent) = collect_network(
        Sidecar::spawn(location).await.expect("the sidecar starts"),
        catalogs,
        net,
        scenario,
        only,
    )
    .await;
    let tally = table.entry(set.to_string()).or_default();
    let none = Vec::new();
    for d in net
        .devices
        .iter()
        .filter(|d| only.is_none_or(|o| o.contains(&d.spec.name)))
    {
        let name = &d.spec.name;
        let fixture = fixture_of(d);
        tally.fixtures.insert(fixture.clone());
        let found = run_differences(
            catalogs,
            &by_rust[name],
            &by_sidecar[name],
            rust_sent.get(name).unwrap_or(&none),
            sidecar_sent.get(name).unwrap_or(&none),
            tally,
        );
        if !found.is_empty() {
            tally.differing.insert(fixture.clone());
        }
        differences.extend(
            found
                .into_iter()
                .map(|what| format!("[{set}] {fixture} on {name}: {what}")),
        );
    }
}

fn device_dir(net: &Network, d: &Device) -> String {
    format!(
        "crates/corelens-sim/networks/{}/{}",
        net.root.file_name().unwrap().to_string_lossy(),
        d.spec
            .dir
            .clone()
            .unwrap_or_else(|| d.spec.name.to_lowercase())
    )
}

/// Every simulated network, every device paging as its platform does,
/// collected whole through both engines: the same recognition, the same
/// steps in the same contexts, the same commands sent (all of them passing
/// the allowlist or the session vocabulary), the same text, outcomes and
/// rows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "session conformance: needs the development sidecar; run scripts/session-conformance.sh"]
async fn every_simulated_network_collects_alike_through_both_engines() {
    let location = sidecar();
    let catalogs = catalogs();
    let mut table: BTreeMap<String, Tally> = BTreeMap::new();
    let mut differences = Vec::new();
    for path in networks() {
        let net = Network::load(&path).unwrap().paging_on();
        let set = format!("simulated network {}", net.spec.name);
        compare_network(
            &location,
            &catalogs,
            &net,
            None,
            None,
            &set,
            |d| device_dir(&net, d),
            &mut table,
            &mut differences,
        )
        .await;
    }
    report(&table, &differences);
}

/// Every fault scenario of every simulated network, laid over it with the
/// pager on: each device a scenario changes (a reply edited or removed, the
/// device down, its login refused) collected through both engines and
/// compared as the healthy networks are, failures and their words included.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "session conformance: needs the development sidecar; run scripts/session-conformance.sh"]
async fn every_fault_scenario_collects_alike_through_both_engines() {
    let location = sidecar();
    let catalogs = catalogs();
    let mut table: BTreeMap<String, Tally> = BTreeMap::new();
    let mut differences = Vec::new();
    let mut scenarios = 0;
    for path in networks() {
        let healthy = Network::load(&path).unwrap();
        let set = format!("fault scenarios of {}", healthy.spec.name);
        for scenario in healthy.scenarios().unwrap() {
            scenarios += 1;
            // The simulator lays the scenario over the healthy network itself.
            let net = healthy.paging_on();
            let only: BTreeSet<String> = scenario
                .overrides
                .iter()
                .map(|o| o.device.clone())
                .collect();
            let label = format!("{}/scenarios/{}", healthy.spec.name, scenario.name);
            compare_network(
                &location,
                &catalogs,
                &net,
                Some(&scenario),
                Some(&only),
                &set,
                |d| format!("{label} ({})", d.spec.name),
                &mut table,
                &mut differences,
            )
            .await;
        }
    }
    assert!(scenarios >= 30, "only {scenarios} scenarios");
    report(&table, &differences);
}

// ------------------------------------------------ reply-level: templates

/// Every reply fixture of every platform read by both engines' readers
/// with no session: the sidecar's `parse` and the Rust engine's, each
/// template capture under its own template (and the templates ntc's index
/// joins to it), each lab and Diagnose reply under its catalog step's
/// parser. This covers the platforms the simulator does not serve, whose
/// replies cannot be put through a session here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "session conformance: needs the development sidecar; run scripts/session-conformance.sh"]
async fn every_reply_fixture_parses_alike_in_both_engines() {
    let location = sidecar();
    let catalogs = catalogs();
    let templates = Templates::new(templates_dir());
    let index_also = also_from_index(&templates_dir()).unwrap();
    let mut python = Sidecar::spawn(&location).await.expect("the sidecar starts");
    let mut table: BTreeMap<String, Tally> = BTreeMap::new();
    let mut differences = Vec::new();

    // Every ntc capture, under its own template, whether or not a catalog reads it.
    let tests = repo().join("resources/templates/tests");
    let mut raws = Vec::new();
    files_under(&tests, &mut raws);
    for raw in raws
        .into_iter()
        .filter(|f| f.extension().is_some_and(|x| x == "raw"))
    {
        let command = raw.parent().unwrap();
        let name = format!(
            "{}_{}",
            command
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy(),
            command.file_name().unwrap().to_string_lossy()
        );
        let also: Vec<String> = index_also
            .get(&name)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|t| format!("textfsm:{t}"))
            .collect();
        let text = read_text(&raw);
        let label = "ntc-templates captures, every template".to_string();
        let tally = table.entry(label.clone()).or_default();
        tally.fixtures.insert(rel(&raw));
        tally.commands += 1;
        let r = templates
            .parse(&name, &also, &text)
            .map(|rows| rows.into_iter().map(Value::Object).collect::<Vec<_>>());
        let s = python
            .parse("", "", &format!("textfsm:{name}"), &also, &text)
            .await
            .expect("the sidecar answers");
        let rust = match r {
            Ok(rows) => CommandOutcome {
                status: "ok".into(),
                rows,
                ..Default::default()
            },
            Err(e) => CommandOutcome {
                status: "parse_error".into(),
                error: Some(e),
                ..Default::default()
            },
        };
        let side = CommandOutcome {
            status: s.status.clone(),
            rows: s.rows.clone(),
            error: s.error.clone(),
            ..Default::default()
        };
        for d in outcome_differences(&rust, &side) {
            tally.differing.insert(rel(&raw));
            differences.push(format!("[{label}] {} under {name}: {d}", rel(&raw)));
        }
    }

    // Lab and Diagnose replies under their catalog steps, every platform.
    let (cases, _) = all_reply_cases(&catalogs);
    for case in cases.iter().filter(|c| c.set != "ntc-templates captures") {
        let catalog = catalogs.iter().find(|c| c.os == case.os).unwrap();
        let label = format!("{} / {}", case.set, case.os);
        let tally = table.entry(label.clone()).or_default();
        tally.fixtures.insert(rel(&case.file));
        tally.commands += 1;
        let parser = &case.step.parser;
        if !(parser.starts_with("textfsm:") || parser == "json" || parser == "xml") {
            // Text, or a Corelens reader: the same Rust code reads it in
            // both engines, and the session-level suite holds the text alike.
            continue;
        }
        let s = python
            .parse(&case.os, &case.step.cmd, parser, &case.also, &case.raw)
            .await
            .expect("the sidecar answers");
        let side = CommandOutcome {
            status: s.status.clone(),
            rows: s.rows.clone(),
            error: s.error.clone(),
            ..Default::default()
        };
        let rust = match parser.strip_prefix("textfsm:") {
            Some(t) => match templates.parse(t, &case.also, &case.raw) {
                Ok(rows) => CommandOutcome {
                    status: "ok".into(),
                    rows: rows.into_iter().map(Value::Object).collect(),
                    ..Default::default()
                },
                Err(e) => CommandOutcome {
                    status: "parse_error".into(),
                    error: Some(e),
                    ..Default::default()
                },
            },
            None => {
                let mut step = case.step.clone();
                step.feeds.clear();
                let o = corelens_collect::reply::outcome_from_reply(
                    &step,
                    &case.raw,
                    catalog,
                    &options(),
                );
                CommandOutcome {
                    status: o.status,
                    rows: o.rows,
                    error: o.error,
                    ..Default::default()
                }
            }
        };
        for d in outcome_differences(&rust, &side) {
            tally.differing.insert(rel(&case.file));
            differences.push(format!(
                "[{label}] {} `{}`: {d}",
                rel(&case.file),
                case.step.cmd
            ));
        }
    }
    python.quit().await;
    report(&table, &differences);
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

/// JSON replies read by both engines' readers: every JSON reply the
/// simulated networks hold, each broken a few dozen ways, and nesting
/// at and around the depth where Python's scanner runs out of recursion,
/// for arrays, objects and the two mixed. The value, or the error to the
/// word and the line, is the sidecar's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "session conformance: needs the development sidecar; run scripts/session-conformance.sh"]
async fn json_replies_whole_and_broken_read_alike_in_both_engines() {
    let location = sidecar();
    let catalogs = catalogs();
    let nxos = catalogs.iter().find(|c| c.os == "cisco_nxos").unwrap();
    let step = Step {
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
    };
    let mut seeds: Vec<String> = Vec::new();
    let mut files = Vec::new();
    files_under(&repo().join("crates/corelens-sim/networks"), &mut files);
    for f in files
        .iter()
        .filter(|f| f.extension().is_some_and(|x| x == "txt"))
    {
        let text = read_text(f);
        let t = text.trim_start();
        if (t.starts_with('{') || t.starts_with('['))
            && serde_json::from_str::<Value>(&text).is_ok()
        {
            seeds.push(text);
        }
    }
    assert!(
        seeds.len() > 20,
        "only {} JSON replies in the simulated networks",
        seeds.len()
    );
    let mut rng = Lcg(0x5eed);
    let mut replies: Vec<String> = Vec::new();
    for seed in &seeds {
        replies.push(seed.clone());
        for _ in 0..40 {
            replies.push(broken(seed, &mut rng));
        }
    }
    for depth in [100, 101, 9990, 9991, 9992, 9993, 9994, 9995, 9996, 10000] {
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
        replies.extend([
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
        ]);
    }
    let mut python = Sidecar::spawn(&location).await.expect("the sidecar starts");
    let mut table: BTreeMap<String, Tally> = BTreeMap::new();
    let mut differences = Vec::new();
    let tally = table
        .entry("JSON replies, whole and broken".into())
        .or_default();
    for (i, raw) in replies.iter().enumerate() {
        if corelens_collect::reply::refused(nxos, raw) {
            continue;
        }
        tally.fixtures.insert(format!("reply {i}"));
        tally.commands += 1;
        let r = corelens_collect::reply::outcome_from_reply(&step, raw, nxos, &options());
        let s = python
            .parse("cisco_nxos", "show json", "json", &[], raw)
            .await
            .expect("the sidecar answers");
        let rust = CommandOutcome {
            status: r.status,
            rows: r.rows,
            error: r.error,
            ..Default::default()
        };
        let side = CommandOutcome {
            status: s.status.clone(),
            rows: s.rows.clone(),
            error: s.error.clone(),
            ..Default::default()
        };
        for d in outcome_differences(&rust, &side) {
            tally.differing.insert(format!("reply {i}"));
            let shown: String = raw.chars().take(160).collect();
            differences.push(format!("[JSON] reply {i} {shown:?}: {d}"));
        }
    }
    python.quit().await;
    report(&table, &differences);
}

// ------------------------------------------------------------ inventory

/// How the suite treats a fixture file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Treated {
    /// Served by a simulated device and run through both engines' sessions.
    Session(String),
    /// Read by both engines' readers with no session (no simulated platform).
    Reply(String),
    /// Cannot be run by a session engine, and why.
    NotRun(String),
}

/// Every simulated network's reply files (repository paths) a collection
/// asks for: each healthy network collected whole, pager on, through the
/// Rust session engine, and every reply its devices answered from. The
/// conformance run collects the same networks through both engines and
/// holds them to the same commands, so these are the replies both read.
async fn replies_a_collection_reads(catalogs: &[Catalog]) -> BTreeSet<String> {
    let rust = RustStart::new(templates_dir());
    let mut out = BTreeSet::new();
    for path in networks() {
        let net = Network::load(&path).unwrap().paging_on();
        let sim = Simulator::start(&net, None, 0).await.unwrap();
        let mut engine = rust.start().await.unwrap();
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
            collect_device(&mut engine, catalogs, &target, &auth, &options(), &Quiet).await;
        }
        engine.quit().await;
        let mut files: BTreeMap<String, BTreeMap<String, PathBuf>> = BTreeMap::new();
        for a in sim.asked() {
            let Some(key) = a.reply else { continue };
            let of_device = files
                .entry(a.device.clone())
                .or_insert_with(|| net.reply_files(&a.device));
            if let Some(f) = of_device.get(&key) {
                out.insert(rel(f));
            }
        }
    }
    out
}

/// Every fixture file, and how the suite treats it. `read` is every
/// simulated network reply a collection asks for
/// ([`replies_a_collection_reads`]).
fn inventory(catalogs: &[Catalog], read: &BTreeSet<String>) -> BTreeMap<String, Treated> {
    let mut out: BTreeMap<String, Treated> = BTreeMap::new();
    let (cases, not_run) = all_reply_cases(catalogs);
    // Every ntc capture is parsed by both engines; those a served catalog reads are also run in a session.
    let mut raws = Vec::new();
    files_under(&repo().join("resources/templates/tests"), &mut raws);
    for f in raws {
        let what = match f.extension().and_then(|x| x.to_str()) {
            Some("raw") => Treated::Reply("ntc-templates capture, parsed by both engines under its template".into()),
            Some("yml") => Treated::NotRun("ntc-templates' expected rows for a capture, not a reply (held by ntc_conformance.rs and test_parse_fixtures.py)".into()),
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
            Treated::Session(
                "fault scenario, each device it changes collected by both engines".into(),
            )
        } else if r.contains("/effects/") {
            Treated::NotRun(
                "what a configuration change does to the network; the engines never configure"
                    .into(),
            )
        } else if r.ends_with(".md") {
            Treated::NotRun("a README".into())
        } else if r.ends_with("/network.yaml") {
            Treated::Session(
                "a simulated network's description, each of its devices collected by both engines"
                    .into(),
            )
        } else if r.ends_with("/truth.yaml") {
            Treated::NotRun(
                "the network's true cabling, which discovery is scored against; not a reply".into(),
            )
        } else if read.contains(&r) {
            Treated::Session("simulated network reply, read by both engines' collections".into())
        } else {
            Treated::NotRun("simulated network reply no collection asks for: read by Diagnose's playbooks (through corelens_discover::ssh, not a session engine), or by a command its catalog's gates leave out on that device".into())
        };
        out.insert(r, what);
    }
    let mut others = Vec::new();
    for (dir, why) in [
        ("src-tauri/src/mcp/fixtures", "OpenWrt replies written from documentation for the AI's tools; no catalog has an OpenWrt session, so no session engine ever opens one"),
        ("crates/corelens-sim/tests/fixtures", "FortiOS REST API replies; the REST collector carries them, never a session engine"),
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
            Treated::Session(w) => (0, format!("session, both engines: {w}")),
            Treated::Reply(w) => (1, format!("reply, both readers: {w}")),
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
        "only {session} fixtures run through both engines' sessions"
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
